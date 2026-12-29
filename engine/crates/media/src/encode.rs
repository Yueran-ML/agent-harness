//! Pictures and sound encoded and written into a file: the picture by an encoder of the graphics
//! card, or as `ProRes` where it has none, the sound as AAC or PCM, in MP4 or `QuickTime`
//! ([`Writer`]); or sound alone, as PCM in WAV, AAC in MPEG-4 audio (`.m4a`), FLAC, MP3 or
//! Opus, with [`SoundWriter`].

use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use clavilux_model::Rate;
use ff::format::Pixel;
use ffmpeg_next as ff;

use crate::ffi::{self, Scaler};
use crate::subtitle::{self, TextCue, TextTrack};
// HDR Vivid (studio5-vivid): the SEI of each frame, and its metadata.
use crate::{hevc_sei, vivid};
use crate::{probe, Alpha, MediaError, NativePicture, Picture, PictureFormat};

/// What the picture is coded as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    /// H.264, of 8 bits.
    H264,
    /// HEVC (H.265), of 8 or 10 bits.
    Hevc,
    /// `ProRes`, of 10 bits, in `QuickTime` only: 422 in one of its four profiles, or 4444 or
    /// 4444 XQ ([`ProResProfile`]).
    ProRes,
    /// AV1, of 8 or 10 bits, in MP4 only (libav's `QuickTime` takes none).
    Av1,
    /// `DNxHR`, in `QuickTime` or MXF, in the bits of its profile whatever is said of them: 4:2:2
    /// of 8 bits (LB, SQ, HQ) or of 10 (HQX), or 4:4:4 of 10 ([`DnxProfile`]).
    DnxHr,
}

impl Codec {
    /// Its name, as libav names it (`h264`, `hevc`, `prores`, `av1`, and `dnxhd` for `DNxHR`), and
    /// as [`crate::probe`] gives it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::Hevc => "hevc",
            Self::ProRes => "prores",
            Self::Av1 => "av1",
            Self::DnxHr => "dnxhd",
        }
    }
}

/// What encodes the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EncoderPath {
    /// The graphics card of NVIDIA.
    Nvenc,
    /// The graphics of Intel (Quick Sync Video).
    Qsv,
    /// The graphics card of AMD.
    Amf,
    /// The graphics of a Mac.
    VideoToolbox,
    /// The processor, in `ProRes` (`prores_ks` of libav, which its frames name as their maker:
    /// `Lavc`, not Apple's `apl0`).
    ProResKs,
    /// The processor, in AV1 (SVT-AV1, `libsvtav1` of libav).
    SvtAv1,
    /// Media Foundation, the encoders that Windows has of its own, in H.264 and HEVC of 8 bits:
    /// what writes them where no encoder of the graphics card opens ([`EncoderPath::is_fallback`]).
    MediaFoundation,
    /// `VideoToolbox` allowed the processor (`allow_sw`): Apple's encoders of H.264 and HEVC
    /// that macOS has on the processor, where the graphics of the Mac does not open for the
    /// picture (H.264 wider than its encoder takes, a Mac without one, as a virtual machine
    /// may be). What writes them there, as Media Foundation does on Windows
    /// ([`EncoderPath::is_fallback`]).
    VideoToolboxSoftware,
    /// The processor, in `DNxHR` (`dnxhd` of libav).
    Dnx,
}

impl EncoderPath {
    /// Its name, for a log: `nvenc`, `qsv`, `amf`, `videotoolbox`, `prores_ks`, `svt_av1`, `mf`,
    /// `videotoolbox_sw` or `dnxhd`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Nvenc => "nvenc",
            Self::Qsv => "qsv",
            Self::Amf => "amf",
            Self::VideoToolbox => "videotoolbox",
            Self::ProResKs => "prores_ks",
            Self::SvtAv1 => "svt_av1",
            Self::MediaFoundation => "mf",
            Self::VideoToolboxSoftware => "videotoolbox_sw",
            Self::Dnx => "dnxhd",
        }
    }

    /// Every encoder, on whatever system. `VideoToolbox` comes before the processor that it is
    /// allowed, which has the same name in libav: a name is that of the graphics.
    pub const ALL: [EncoderPath; 9] = [
        Self::Nvenc,
        Self::Qsv,
        Self::Amf,
        Self::VideoToolbox,
        Self::ProResKs,
        Self::SvtAv1,
        Self::MediaFoundation,
        Self::VideoToolboxSoftware,
        Self::Dnx,
    ];

    /// Whether it is what writes a codec of the graphics card where no card encodes it: Media
    /// Foundation, for H.264 and HEVC, on Windows; `VideoToolbox` allowed the processor on
    /// macOS. A file that it wrote is told to be a fallback.
    #[must_use]
    pub fn is_fallback(self) -> bool {
        matches!(self, Self::MediaFoundation | Self::VideoToolboxSoftware)
    }

    /// Whether it is `VideoToolbox`, on the graphics or allowed the processor: the one encoder
    /// of libav (`videotoolboxenc`) either way, which writes what it writes alike.
    fn is_videotoolbox(self) -> bool {
        matches!(self, Self::VideoToolbox | Self::VideoToolboxSoftware)
    }

    /// The encoder whose encoder of `codec` libav names `name` (`hevc_nvenc`), if there is one.
    #[must_use]
    pub fn named(name: &str, codec: Codec) -> Option<EncoderPath> {
        Self::ALL
            .into_iter()
            .find(|encoder| encoder.encoder_name(codec) == Some(name))
    }

    /// The encoders that may encode `codec`, in the order that they are tried.
    #[must_use]
    pub fn of(codec: Codec) -> &'static [EncoderPath] {
        candidates(codec)
    }

    /// Whether its encoder of `codec` has B-frames at all, on some card at least: AMF has none
    /// of HEVC or AV1, SVT-AV1 orders its frames by itself, and `ProRes` codes every frame by
    /// itself. One that has them here may still lack
    /// them on the card of this machine, which only opening it tells ([`lacks_b_frames`]).
    #[must_use]
    pub fn has_b_frames(self, codec: Codec) -> bool {
        matches!(
            (self, codec),
            (
                Self::Nvenc | Self::Qsv | Self::VideoToolbox | Self::VideoToolboxSoftware,
                Codec::H264 | Codec::Hevc
            ) | (Self::Amf, Codec::H264)
                | (Self::Nvenc | Self::Qsv, Codec::Av1)
        )
    }

    /// The name of its encoder of `codec` in libav (`hevc_nvenc`), if it encodes `codec`.
    #[must_use]
    pub fn encoder_name(self, codec: Codec) -> Option<&'static str> {
        Some(match (self, codec) {
            (Self::Nvenc, Codec::H264) => "h264_nvenc",
            (Self::Nvenc, Codec::Hevc) => "hevc_nvenc",
            (Self::Qsv, Codec::H264) => "h264_qsv",
            (Self::Qsv, Codec::Hevc) => "hevc_qsv",
            (Self::Amf, Codec::H264) => "h264_amf",
            (Self::Amf, Codec::Hevc) => "hevc_amf",
            (Self::VideoToolbox | Self::VideoToolboxSoftware, Codec::H264) => "h264_videotoolbox",
            (Self::VideoToolbox | Self::VideoToolboxSoftware, Codec::Hevc) => "hevc_videotoolbox",
            (Self::ProResKs, Codec::ProRes) => "prores_ks",
            (Self::Nvenc, Codec::Av1) => "av1_nvenc",
            (Self::Qsv, Codec::Av1) => "av1_qsv",
            (Self::Amf, Codec::Av1) => "av1_amf",
            (Self::SvtAv1, Codec::Av1) => "libsvtav1",
            (Self::MediaFoundation, Codec::H264) => "h264_mf",
            (Self::MediaFoundation, Codec::Hevc) => "hevc_mf",
            (Self::Dnx, Codec::DnxHr) => "dnxhd",
            _ => return None,
        })
    }
}

impl fmt::Display for EncoderPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// How much of the picture is kept, against how large the file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quality {
    /// Near what was given: NVENC at a constant quality of 18, `ProRes` 422.
    High,
    /// NVENC at 23, `ProRes` 422 LT.
    Medium,
    /// NVENC at 28, `ProRes` 422 Proxy.
    Small,
}

impl Quality {
    /// The quantizer that the encoders of the graphics card aim at: 18, 23 or 28.
    fn quantizer(self) -> u32 {
        match self {
            Self::High => 18,
            Self::Medium => 23,
            Self::Small => 28,
        }
    }

    /// The quantizer that the encoders of AV1 aim at, whose scale goes further than that of
    /// H.264 and HEVC (to 63): 23, 29 or 35, for about what those keep at 18, 23 and 28.
    fn av1_quantizer(self) -> u32 {
        match self {
            Self::High => 23,
            Self::Medium => 29,
            Self::Small => 35,
        }
    }
}

/// A profile of `ProRes`: how much of the picture it keeps, and how its chroma is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProResProfile {
    /// `ProRes` 422 Proxy (`apco`): 4:2:2.
    Proxy,
    /// `ProRes` 422 LT (`apcs`): 4:2:2.
    Lt,
    /// `ProRes` 422 (`apcn`): 4:2:2.
    Standard,
    /// `ProRes` 422 HQ (`apch`): 4:2:2.
    Hq,
    /// `ProRes` 4444 (`ap4h`): 4:4:4, with alpha where it is asked for.
    P4444,
    /// `ProRes` 4444 XQ (`ap4x`): 4:4:4, with alpha where it is asked for.
    P4444Xq,
}

impl ProResProfile {
    /// All six, from the least kept to the most.
    pub const ALL: [ProResProfile; 6] = [
        Self::Proxy,
        Self::Lt,
        Self::Standard,
        Self::Hq,
        Self::P4444,
        Self::P4444Xq,
    ];

    /// The profile that a quality is written in where none is asked for: 422 for high, 422 LT
    /// for medium, 422 Proxy for small, as every export of `ProRes` was written.
    #[must_use]
    pub fn of(quality: Quality) -> Self {
        match quality {
            Quality::High => Self::Standard,
            Quality::Medium => Self::Lt,
            Quality::Small => Self::Proxy,
        }
    }

    /// Whether its chroma is 4:4:4 (4444 and 4444 XQ), which may have alpha; else 4:2:2.
    #[must_use]
    pub fn is_4444(self) -> bool {
        matches!(self, Self::P4444 | Self::P4444Xq)
    }

    /// The four letters that a file names it by (the format of its sample description).
    #[must_use]
    pub fn tag(self) -> [u8; 4] {
        *match self {
            Self::Proxy => b"apco",
            Self::Lt => b"apcs",
            Self::Standard => b"apcn",
            Self::Hq => b"apch",
            Self::P4444 => b"ap4h",
            Self::P4444Xq => b"ap4x",
        }
    }

    /// Its name, as `prores_ks` of libav names it.
    fn option(self) -> &'static str {
        match self {
            Self::Proxy => "proxy",
            Self::Lt => "lt",
            Self::Standard => "standard",
            Self::Hq => "hq",
            Self::P4444 => "4444",
            Self::P4444Xq => "4444xq",
        }
    }
}

/// A profile of `DNxHR`: how much of the picture it keeps, in how many bits, and how its chroma
/// is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DnxProfile {
    /// `DNxHR` LB (low bandwidth): 4:2:2 in 8 bits.
    Lb,
    /// `DNxHR` SQ (standard quality): 4:2:2 in 8 bits.
    Sq,
    /// `DNxHR` HQ (high quality): 4:2:2 in 8 bits.
    Hq,
    /// `DNxHR` HQX: 4:2:2 in 10 bits.
    Hqx,
    /// `DNxHR` 444: 4:4:4 in 10 bits.
    P444,
}

impl DnxProfile {
    /// All five, from the least kept to the most.
    pub const ALL: [DnxProfile; 5] = [Self::Lb, Self::Sq, Self::Hq, Self::Hqx, Self::P444];

    /// The profile that a quality is written in where none is asked for: HQ for high, SQ for
    /// medium, LB for small.
    #[must_use]
    pub fn of(quality: Quality) -> Self {
        match quality {
            Quality::High => Self::Hq,
            Quality::Medium => Self::Sq,
            Quality::Small => Self::Lb,
        }
    }

    /// Whether its chroma is 4:4:4 (444); else 4:2:2.
    #[must_use]
    pub fn is_444(self) -> bool {
        self == Self::P444
    }

    /// The bits of its samples: 8 of LB, SQ and HQ, 10 of HQX and 444.
    #[must_use]
    pub fn bits(self) -> u8 {
        if matches!(self, Self::Hqx | Self::P444) {
            10
        } else {
            8
        }
    }

    /// Its name, as `dnxhd` of libav names it (`dnxhr_hq`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Lb => "dnxhr_lb",
            Self::Sq => "dnxhr_sq",
            Self::Hq => "dnxhr_hq",
            Self::Hqx => "dnxhr_hqx",
            Self::P444 => "dnxhr_444",
        }
    }

    /// The compression id that each of its frames names it by, in its header.
    #[must_use]
    pub fn cid(self) -> u32 {
        match self {
            Self::P444 => 1270,
            Self::Hqx => 1271,
            Self::Hq => 1272,
            Self::Sq => 1273,
            Self::Lb => 1274,
        }
    }
}

/// The least width and height of a picture of `DNxHR`: `dnxhd` of libav encodes none smaller.
pub const DNXHR_LEAST: (u32, u32) = (256, 120);

/// Whether MXF is written at `rate` frames a second: at one of the rates that a content
/// package has (SMPTE ST 326), which libav's MXF takes no other than: 24, 25, 30, 48, 50, 60,
/// 72, 75, 90, 96, 100 or 120, or 1000/1001 of one of those but 25, 50, 75 and 100.
#[must_use]
pub fn mxf_takes(rate: Rate) -> bool {
    const WHOLE: [u64; 12] = [24, 25, 30, 48, 50, 60, 72, 75, 90, 96, 100, 120];
    const NTSC: [u64; 8] = [24, 30, 48, 60, 72, 90, 96, 120];
    let (num, den) = (u64::from(rate.num), u64::from(rate.den));
    den > 0
        && (WHOLE.iter().any(|&whole| num == whole * den)
            || NTSC.iter().any(|&whole| num * 1001 == whole * 1000 * den))
}

/// The bits a second that a picture is encoded at, where its rate is not set by its quality:
/// the mean that the encoder aims at, and the most that it may reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BitRate {
    /// The mean, bits a second.
    pub mean: u64,
    /// The most, bits a second: at least the mean.
    pub most: u64,
}

/// A profile of H.264 or of HEVC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Profile {
    /// H.264 Baseline (Constrained Baseline, of the encoders that have no other).
    Baseline,
    /// H.264 Main, or HEVC Main (8 bits).
    Main,
    /// H.264 High.
    High,
    /// HEVC Main 10 (10 bits).
    Main10,
}

impl Profile {
    /// Its name, as `encoder` of libav names it.
    fn option(self, encoder: EncoderPath) -> &'static str {
        match self {
            Self::Baseline if encoder == EncoderPath::Amf => "constrained_baseline",
            Self::Baseline => "baseline",
            Self::Main => "main",
            Self::High => "high",
            Self::Main10 => "main10",
        }
    }

    /// Whether it is a profile of a picture of `codec` in `bits` bits.
    fn fits(self, codec: Codec, bits: u8) -> bool {
        matches!(
            (codec, self, bits),
            (Codec::H264, Self::Baseline | Self::Main | Self::High, 8)
                | (Codec::Hevc, Self::Main, 8)
                | (Codec::Hevc, Self::Main10, 10)
        )
    }
}

/// The timecode of the first frame of a file: hours, minutes, seconds and frames, counted
/// without dropping any, or dropping the first frames of a minute as NTSC does (at 29.97 and
/// 59.94 frames a second alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timecode {
    pub hours: u8,
    pub minutes: u8,
    pub seconds: u8,
    pub frames: u8,
    pub drop_frame: bool,
}

impl Timecode {
    /// Whether it is a timecode of a picture of `rate` frames a second: hours to 23, minutes
    /// and seconds to 59, a frame of the second; and, where frames are dropped, at 29.97 or
    /// 59.94 frames a second alone, and not one of the numbers that are dropped: the first two
    /// of each minute (the first four at 59.94) but of every tenth minute.
    #[must_use]
    pub fn is_of(self, rate: Rate) -> bool {
        let a_second = u64::from(rate.num).div_ceil(u64::from(rate.den).max(1));
        if self.hours > 23
            || self.minutes > 59
            || self.seconds > 59
            || u64::from(self.frames) >= a_second
        {
            return false;
        }
        if !self.drop_frame {
            return true;
        }
        let dropped = match (rate.num, rate.den) {
            (30000, 1001) => 2,
            (60000, 1001) => 4,
            _ => return false,
        };
        // The first numbers of a minute that is not a tenth are not counted.
        self.seconds != 0 || self.minutes.is_multiple_of(10) || self.frames >= dropped
    }
}

impl Timecode {
    /// The timecode `frames` frames after this one, of a picture of `rate` frames a second:
    /// counted on as a clock of timecode counts, a second of as many frames as the rate has
    /// to the whole number above, and past midnight from 00:00:00:00 again. Where frames are
    /// dropped (at 29.97 and 59.94 frames a second), the numbers that are dropped are passed
    /// over: the first two of each minute (four at 59.94) but of every tenth.
    #[must_use]
    pub fn after(self, frames: u64, rate: Rate) -> Timecode {
        let a_second = u64::from(rate.num)
            .div_ceil(u64::from(rate.den).max(1))
            .max(1);
        let dropped = match (self.drop_frame, a_second) {
            (true, 30) => 2,
            (true, 60) => 4,
            _ => 0,
        };
        // The frame that it is, counted from 00:00:00:00 without the numbers dropped.
        let minutes = 60 * u64::from(self.hours) + u64::from(self.minutes);
        let numbered = (60 * minutes + u64::from(self.seconds)) * a_second + u64::from(self.frames);
        let count = numbered.saturating_sub(dropped * (minutes - minutes / 10));
        let a_day = 24 * 60 * 60 * a_second - dropped * (24 * 60 - 24 * 6);
        let count = (count % a_day + frames % a_day) % a_day;
        // And its number again: ten minutes have nine that drop, each after the first.
        let numbered = if dropped == 0 {
            count
        } else {
            let ten = 10 * 60 * a_second - 9 * dropped;
            let (tens, within) = (count / ten, count % ten);
            let passed = if within < 60 * a_second {
                0
            } else {
                1 + (within - 60 * a_second) / (60 * a_second - dropped)
            };
            count + dropped * (9 * tens + passed)
        };
        let part = |value: u64| u8::try_from(value).unwrap_or(0);
        Timecode {
            hours: part(numbered / (60 * 60 * a_second) % 24),
            minutes: part(numbered / (60 * a_second) % 60),
            seconds: part(numbered / a_second % 60),
            frames: part(numbered % a_second),
            drop_frame: self.drop_frame,
        }
    }
}

impl fmt::Display for Timecode {
    /// `01:00:00:00`, or `01:00:00;00` where frames are dropped.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            hours,
            minutes,
            seconds,
            frames,
            drop_frame,
        } = *self;
        let mark = if drop_frame { ';' } else { ':' };
        write!(
            formatter,
            "{hours:02}:{minutes:02}:{seconds:02}{mark}{frames:02}"
        )
    }
}

/// What else a picture is encoded by, beside its [`VideoSettings`]: nothing by default, and
/// then it is encoded as it always was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoOptions {
    /// The profile of `ProRes`; where there is none, that of the quality
    /// ([`ProResProfile::of`]).
    pub prores: Option<ProResProfile>,
    /// The profile of `DNxHR`; where there is none, that of the quality ([`DnxProfile::of`]).
    pub dnx: Option<DnxProfile>,
    /// Whether the picture has alpha: of `ProRes` 4444 and 4444 XQ alone, whose frames are then
    /// given with a plane of alpha ([`Writer::video_native`]), written in 16 bits.
    pub alpha: bool,
    /// The bits a second of H.264 and HEVC, a mean with a most; where there is none, the rate
    /// is set by the quality (a constant quality), as it always was.
    pub bit_rate: Option<BitRate>,
    /// The most frames from a key frame to the next, of H.264 and HEVC; where there is none,
    /// about 2 s of them.
    pub key_interval: Option<u32>,
    /// The most B-frames between two frames that are not, of H.264 and HEVC; where there is
    /// none, as the encoder has it.
    pub b_frames: Option<u8>,
    /// The profile of H.264 or HEVC; where there is none, High of H.264 and Main or Main 10 of
    /// HEVC, as its bits say. AV1 has the one profile (Main), and takes none.
    pub profile: Option<Profile>,
    /// The timecode of the first frame, which the file says (in `QuickTime` and MP4, by a
    /// timecode track); where there is none, the file says no timecode.
    pub timecode: Option<Timecode>,
}

impl VideoOptions {
    /// The profile of `ProRes` that a picture of `settings` is written in.
    fn prores_of(&self, settings: &VideoSettings) -> ProResProfile {
        self.prores
            .unwrap_or_else(|| ProResProfile::of(settings.quality))
    }

    /// The profile of `DNxHR` that a picture of `settings` is written in.
    fn dnx_of(&self, settings: &VideoSettings) -> DnxProfile {
        self.dnx.unwrap_or_else(|| DnxProfile::of(settings.quality))
    }
}

/// The picture of a file to be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoSettings {
    /// What it is coded as.
    pub codec: Codec,
    /// Its width in pixels: even.
    pub width: u32,
    /// Its height in pixels: even.
    pub height: u32,
    /// Its rate of frames.
    pub rate: Rate,
    /// The bits of each sample: 8, or 10 for HEVC. `ProRes` is written in 10 bits whatever this
    /// says.
    pub bits: u8,
    /// How much of the picture is kept.
    pub quality: Quality,
}

/// What a file says of the colours of its picture: H.273's numbers of its primaries, transfer and
/// matrix (as `ColorFacts` reads them), its range, and of HDR the display it was mastered on
/// (SMPTE ST 2086). By default BT.709 of limited range, as every file was written before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorTags {
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    pub full_range: bool,
    pub mastering: Option<Mastering>,
    /// HDR (studio5-vivid): the light of the content, where it is known before the first frame
    /// is written (given, or measured in a pass of its own): the encoder and every frame are
    /// given it, so that an encoder that writes it into the stream does. None, as it always
    /// was: the file alone says it, once it is finished ([`Writer::set_content_light`]).
    pub light: Option<ContentLight>,
}

impl Default for ColorTags {
    fn default() -> Self {
        ColorTags {
            primaries: 1,
            transfer: 1,
            matrix: 1,
            full_range: false,
            mastering: None,
            light: None,
        }
    }
}

/// The display that a picture of HDR was mastered on: the chromaticities (x, y) of its red,
/// green and blue and of its white, and its least and most luminance in nits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mastering {
    pub primaries: [[f64; 2]; 3],
    pub white: [f64; 2],
    pub min_nits: f64,
    pub max_nits: f64,
}

/// The light of the content of a picture of HDR (CTA-861.3): the brightest pixel of any frame
/// (`MaxCLL`) and the brightest mean of a frame (`MaxFALL`), in nits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContentLight {
    pub max_cll: u32,
    pub max_fall: u32,
}

/// An `AVMasteringDisplayMetadata`: the primaries and white as fractions of 50000ths, the least
/// and most luminance as fractions of 10000ths of a nit, both said to be there (22 `int`s, as the
/// reader of `color.rs` reads them).
pub(crate) fn mastering_bytes_of(mastering: &Mastering) -> Vec<u8> {
    let mut words: Vec<i32> = Vec::with_capacity(22);
    #[allow(
        clippy::cast_possible_truncation,
        reason = "chromaticities and nits in their units"
    )]
    let mut fraction = |value: f64, unit: i32| {
        words.push((value * f64::from(unit)).round() as i32);
        words.push(unit);
    };
    for point in mastering.primaries.iter().chain([&mastering.white]) {
        fraction(point[0], 50_000);
        fraction(point[1], 50_000);
    }
    fraction(mastering.min_nits, 10_000);
    fraction(mastering.max_nits, 10_000);
    words.push(1);
    words.push(1);
    words.iter().flat_map(|word| word.to_ne_bytes()).collect()
}

/// The payload of a `mastering_display_colour_volume` SEI of HEVC (D.2.28 of H.265): the
/// primaries in the order green, blue, red, then the white, in steps of 0.00002; then the most
/// and the least luminance, in steps of 0.0001 nit; big-endian.
fn mastering_sei_of(mastering: &Mastering) -> Vec<u8> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the range of the field"
    )]
    let steps = |value: f64, unit: f64, most: u32| {
        (value * unit).round().clamp(0.0, f64::from(most)) as u32
    };
    let [red, green, blue] = mastering.primaries;
    let mut payload = Vec::with_capacity(24);
    for coordinate in [green, blue, red, mastering.white].into_iter().flatten() {
        let step = steps(coordinate, 50_000.0, 50_000);
        payload.extend_from_slice(&u16::try_from(step).unwrap_or(u16::MAX).to_be_bytes());
    }
    for nits in [mastering.max_nits, mastering.min_nits] {
        payload.extend_from_slice(&steps(nits, 10_000.0, u32::MAX).to_be_bytes());
    }
    payload
}

/// The payload of a `content_light_level_info` SEI of HEVC (D.2.35 of H.265): `MaxCLL` and
/// `MaxFALL` in nits, big-endian.
fn light_sei_of(light: ContentLight) -> Vec<u8> {
    let nits = |value: u32| u16::try_from(value).unwrap_or(u16::MAX).to_be_bytes();
    [nits(light.max_cll), nits(light.max_fall)].concat()
}

/// The SEI messages of HDR10 put into each packet of a key frame once it is encoded
/// ([`hevc_sei::Marks`]): of HEVC by `VideoToolbox`, on the graphics or the processor, whose
/// encoder of libav (`videotoolboxenc`) writes neither the mastering display nor the light of
/// the content into the stream, as the other encoders of HEVC do of the frames they are given.
/// None of another encoder or codec, or of a picture that has neither.
fn hdr10_messages(encoder: EncoderPath, codec: Codec, tags: &ColorTags) -> Vec<(u32, Vec<u8>)> {
    if !encoder.is_videotoolbox() || codec != Codec::Hevc {
        return Vec::new();
    }
    let mut messages = Vec::new();
    if let Some(mastering) = &tags.mastering {
        messages.push((hevc_sei::MASTERING_DISPLAY, mastering_sei_of(mastering)));
    }
    if let Some(light) = tags.light {
        messages.push((hevc_sei::CONTENT_LIGHT, light_sei_of(light)));
    }
    messages
}

/// An error of writing the file at `path`.
fn write_error(path: &Path) -> impl Fn(String) -> MediaError + '_ {
    move |why| MediaError::Write(format!("{} cannot be written: {why}", path.display()))
}

/// What the sound is coded as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AudioCodec {
    /// AAC, by libav's own encoder, at `bitrate` bits a second; in MP4, `QuickTime` or `.m4a`.
    Aac {
        /// Bits a second, of all the channels.
        bitrate: u32,
    },
    /// PCM of 24-bit integers, little-endian: each sample clipped to −1…1 and rounded to the
    /// nearest step of 2⁻²³; in `QuickTime` or WAV.
    PcmS24,
    /// PCM of 32-bit floats, little-endian, as they are given (nothing clipped); in `QuickTime`
    /// or WAV.
    PcmF32,
    /// FLAC, without loss, of 24 bits: each sample clipped and rounded as [`AudioCodec::PcmS24`]
    /// is; in MP4 or a `.flac`.
    Flac,
    /// MP3, by LAME (`libmp3lame` of libav), at `bitrate` bits a second, of one or two channels
    /// at 32, 44.1 or 48 kHz; in MP4, `QuickTime` or an `.mp3`.
    Mp3 {
        /// Bits a second, of all the channels.
        bitrate: u32,
    },
    /// Opus, by `libopus` of libav, at `bitrate` bits a second, of one or two channels at 8,
    /// 12, 16, 24 or 48 kHz; in MP4 or an `.opus` (Ogg).
    Opus {
        /// Bits a second, of all the channels.
        bitrate: u32,
    },
}

impl AudioCodec {
    /// Its name, as libav names the codec (`aac`, `pcm_s24le`, `pcm_f32le`, `flac`, `mp3`,
    /// `opus`), and as [`crate::probe`] gives it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Aac { .. } => "aac",
            Self::PcmS24 => "pcm_s24le",
            Self::PcmF32 => "pcm_f32le",
            Self::Flac => "flac",
            Self::Mp3 { .. } => "mp3",
            Self::Opus { .. } => "opus",
        }
    }

    /// The name of its encoder in libav: that of the codec, but `libmp3lame` of MP3 and
    /// `libopus` of Opus.
    #[must_use]
    pub fn encoder_name(self) -> &'static str {
        match self {
            Self::Mp3 { .. } => "libmp3lame",
            Self::Opus { .. } => "libopus",
            other => other.name(),
        }
    }

    /// Whether it is PCM.
    #[must_use]
    pub fn is_pcm(self) -> bool {
        matches!(self, Self::PcmS24 | Self::PcmF32)
    }

    /// The bits a second that it is written at, where it is written at a rate of bits: AAC,
    /// MP3 and Opus.
    #[must_use]
    pub fn bit_rate(self) -> Option<u32> {
        match self {
            Self::Aac { bitrate } | Self::Mp3 { bitrate } | Self::Opus { bitrate } => Some(bitrate),
            Self::PcmS24 | Self::PcmF32 | Self::Flac => None,
        }
    }

    /// The most channels that it is written with: 8 of AAC and FLAC, 24 of PCM, 2 of MP3 and
    /// of Opus (whose encoder takes more only in the layouts of Vorbis).
    #[must_use]
    pub fn most_channels(self) -> u16 {
        match self {
            Self::PcmS24 | Self::PcmF32 => 24,
            Self::Aac { .. } | Self::Flac => 8,
            Self::Mp3 { .. } | Self::Opus { .. } => 2,
        }
    }

    /// The rates that it is written at, samples a second, where it takes only some: MP3 (those
    /// of MPEG-1, which take every rate of bits that it is asked) and Opus. None where it
    /// takes any that its encoder opens for.
    #[must_use]
    pub fn rates(self) -> Option<&'static [u32]> {
        match self {
            Self::Mp3 { .. } => Some(&[32_000, 44_100, 48_000]),
            Self::Opus { .. } => Some(&[8_000, 12_000, 16_000, 24_000, 48_000]),
            _ => None,
        }
    }
}

/// The sound of a file to be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioSettings {
    /// Samples a second, of each channel.
    pub rate: u32,
    /// How many channels.
    pub channels: u16,
    /// The speakers of the channels, as a mask of libav's (`AV_CH_*`): one bit for each channel,
    /// the channels given in the order of their bits (as WAV and libav keep them); or 0 for the
    /// default layout of libav for that many channels (2 is left, right).
    pub mask: u64,
    /// What it is coded as.
    pub codec: AudioCodec,
}

impl Default for AudioSettings {
    /// 48 kHz in stereo, AAC at 192 kb/s.
    fn default() -> Self {
        Self {
            rate: 48000,
            channels: 2,
            mask: 0,
            codec: AudioCodec::Aac {
                bitrate: AUDIO_BIT_RATE,
            },
        }
    }
}

/// The bits a second of the sound of AAC, where none are asked for.
pub const AUDIO_BIT_RATE: u32 = 192_000;

/// A track of sound of a film: how it is written, and the name that the file says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundTrack {
    /// How it is written.
    pub settings: AudioSettings,
    /// Its name, which MP4 and `QuickTime` say as the name of the track and of its handler;
    /// none, and the file says none, as it always did.
    pub title: Option<String>,
}

/// The tracks that a film holds beside its picture: its tracks of sound, and after them its
/// tracks of subtitles, each in their order in the file. None by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tracks {
    /// The tracks of sound, each given its samples by [`Writer::audio_of`] by its place here.
    pub sounds: Vec<SoundTrack>,
    /// The tracks of subtitles, which MP4 and `QuickTime` hold (as 3GPP Timed Text): each cue
    /// is written as the film comes to the frame that it starts at.
    pub subtitles: Vec<TextTrack>,
}

impl Tracks {
    /// One track of sound without a name, or none: what a film always held.
    #[must_use]
    pub fn of(audio: Option<AudioSettings>) -> Self {
        Self {
            sounds: audio
                .map(|settings| SoundTrack {
                    settings,
                    title: None,
                })
                .into_iter()
                .collect(),
            subtitles: Vec::new(),
        }
    }
}

/// A track of subtitles of a film being written: its stream, whose times are frames of the
/// picture, and its cues that are not written yet, in the order of their start.
struct Text {
    track: Track,
    cues: VecDeque<TextCue>,
}

/// The encoders of H.264 and HEVC that are tried, in order: those of the graphics card, and
/// after them, Media Foundation on Windows, and `VideoToolbox` allowed the processor on macOS.
const TRIED: &[EncoderPath] = if cfg!(target_os = "macos") {
    &[EncoderPath::VideoToolbox, EncoderPath::VideoToolboxSoftware]
} else if cfg!(windows) {
    &[
        EncoderPath::Nvenc,
        EncoderPath::Qsv,
        EncoderPath::Amf,
        EncoderPath::MediaFoundation,
    ]
} else {
    &[EncoderPath::Nvenc, EncoderPath::Qsv, EncoderPath::Amf]
};

/// The encoders of `codec` that open on this machine for a picture of 720p in 8 bits (`ProRes`
/// in its 10), in the order that they are tried: NVENC, then QSV, then AMF (VideoToolbox on
/// macOS) for H.264 and HEVC, each system's fallback after them, and `prores_ks` for `ProRes`:
/// what the machine has, roughly. One that opens so may still refuse another size, 10 bits or
/// what else is asked of it, so a file is written by those of [`encoders_for_picture`]. Empty
/// for H.264 and HEVC where neither the graphics card nor the fallback has an encoder: then the
/// picture is written as `ProRes`.
#[must_use]
pub fn encoders_for(codec: Codec) -> Vec<EncoderPath> {
    let tried = VideoSettings {
        codec,
        width: 1280,
        height: 720,
        rate: Rate { num: 30, den: 1 },
        bits: if codec == Codec::ProRes { 10 } else { 8 },
        quality: Quality::Medium,
    };
    encoders_for_picture(&tried, &VideoOptions::default())
}

/// The encoders that open on this machine for the picture `video` itself, with what `options`
/// ask of it (its size, its bits, its profile, its B-frames, a rate of bits), in the order that
/// they are tried. Each is opened once for a picture and what is asked of it, the first time
/// that it is asked for, and that it opened is kept ([`opens`]).
#[must_use]
pub fn encoders_for_picture(video: &VideoSettings, options: &VideoOptions) -> Vec<EncoderPath> {
    candidates(video.codec)
        .iter()
        .copied()
        .filter(|&encoder| opens(encoder, video, options))
        .collect()
}

/// What a probe of an encoder is kept by: the encoder, the picture, and what is asked of it
/// that an encoder may refuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Probed {
    encoder: EncoderPath,
    codec: Codec,
    size: (u32, u32),
    rate: (u32, u32),
    bits: u8,
    prores: Option<ProResProfile>,
    dnx: Option<DnxProfile>,
    alpha: bool,
    profile: Option<Profile>,
    b_frames: Option<u8>,
    key_interval: Option<u32>,
    by_bits: bool,
}

impl Probed {
    fn of(encoder: EncoderPath, video: &VideoSettings, options: &VideoOptions) -> Self {
        Self {
            encoder,
            codec: video.codec,
            size: (video.width, video.height),
            rate: (video.rate.num, video.rate.den),
            bits: video.bits,
            prores: options.prores,
            dnx: options.dnx,
            alpha: options.alpha,
            profile: options.profile,
            b_frames: options.b_frames,
            key_interval: options.key_interval,
            by_bits: options.bit_rate.is_some(),
        }
    }
}

/// The probes that opened.
static OPENED: Mutex<Option<HashSet<Probed>>> = Mutex::new(None);

/// Whether `encoder` opens on this machine for the picture `video` with what `options` ask of
/// it. It is opened to see, once: that it opened is kept, for that picture and what is asked.
/// That it did not is not kept: it is tried again the next time (a driver may have been
/// installed, or the card was busy).
#[must_use]
pub fn opens(encoder: EncoderPath, video: &VideoSettings, options: &VideoOptions) -> bool {
    probe_encoder(encoder, video, options).is_ok()
}

fn probe_encoder(
    encoder: EncoderPath,
    video: &VideoSettings,
    options: &VideoOptions,
) -> Result<(), String> {
    let probed = Probed::of(encoder, video, options);
    let known = |probed: &Probed| {
        OPENED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|opened| opened.contains(probed))
    };
    if known(&probed) {
        return Ok(());
    }
    crate::init();
    // Not while the probes are held: an encoder of the card may take a while to open. Media
    // Foundation may open for a picture that it then takes no frame of (a size that its
    // transform does not encode), so it is given a frame to see.
    let opened = match open_video(encoder, video, &ColorTags::default(), options) {
        Ok(opened) if encoder.is_fallback() => {
            encodes_a_frame(opened, input_format(encoder, video, options), video)
        }
        Ok(_) => true,
        Err(why) => return Err(why),
    };
    if opened {
        OPENED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(HashSet::new)
            .insert(probed);
    }
    if opened {
        Ok(())
    } else {
        Err("encoder opened but did not produce a frame".into())
    }
}

/// Whether an encoder that opened for the picture `video` encodes a frame of it: a grey frame
/// is given to it, and then the end, and a packet must come out.
fn encodes_a_frame(mut opened: ff::encoder::Video, format: Pixel, video: &VideoSettings) -> bool {
    let mut frame = ff::frame::Video::new(format, video.width, video.height);
    for plane in 0..frame.planes() {
        frame.data_mut(plane).fill(128);
    }
    frame.set_pts(Some(0));
    if opened.send_frame(&frame).is_err() || opened.send_eof().is_err() {
        return false;
    }
    let mut packet = ff::Packet::empty();
    // The transform may answer that it has nothing yet a few times before its packet.
    for _ in 0..1000 {
        match opened.receive_packet(&mut packet) {
            Ok(()) => return true,
            Err(ff::Error::Other { errno }) if errno == ff::util::error::EAGAIN => {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            Err(_) => return false,
        }
    }
    false
}

/// Forget that the encoders of the picture `video` opened with what `options` ask: none of
/// them could write a file.
fn forget_encoders(video: &VideoSettings, options: &VideoOptions) {
    if let Some(opened) = OPENED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
    {
        for &encoder in candidates(video.codec) {
            opened.remove(&Probed::of(encoder, video, options));
        }
    }
}

/// The encoder that would write the picture `video` without the B-frames that `options` ask
/// for, where none of `tried` has them: one that has none at all ([`EncoderPath::has_b_frames`]),
/// or one that opens on this machine without them and not with them (a card that lacks them).
/// None where B-frames are not asked for, where one of `tried` opens with them, or where none
/// of them opens at all (and the export fails or falls back for that, as it does without).
#[must_use]
pub fn lacks_b_frames(
    tried: &[EncoderPath],
    video: &VideoSettings,
    options: &VideoOptions,
) -> Option<EncoderPath> {
    if options.b_frames.is_none_or(|most| most == 0) {
        return None;
    }
    let without = VideoOptions {
        b_frames: None,
        ..*options
    };
    let mut lacking = None;
    for &encoder in tried {
        if encoder.encoder_name(video.codec).is_none() {
            continue;
        }
        // One that has them and opens with them writes the picture as it is asked.
        if encoder.has_b_frames(video.codec) && opens(encoder, video, options) {
            return None;
        }
        if opens(encoder, video, &without) {
            lacking = lacking.or(Some(encoder));
        }
    }
    lacking
}

/// The encoders of AV1 that are tried, in order: those of the graphics card, and then SVT-AV1
/// on the processor, which every machine has.
const TRIED_AV1: &[EncoderPath] = if cfg!(target_os = "macos") {
    &[EncoderPath::SvtAv1]
} else {
    &[
        EncoderPath::Nvenc,
        EncoderPath::Qsv,
        EncoderPath::Amf,
        EncoderPath::SvtAv1,
    ]
};

/// The encoders that may encode `codec`, in the order that they are tried.
fn candidates(codec: Codec) -> &'static [EncoderPath] {
    match codec {
        Codec::ProRes => &[EncoderPath::ProResKs],
        Codec::H264 | Codec::Hevc => TRIED,
        Codec::Av1 => TRIED_AV1,
        Codec::DnxHr => &[EncoderPath::Dnx],
    }
}

/// What a file is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Container {
    Mp4,
    Mov,
    /// MXF (`OP1a`), of `DNxHR` and PCM of 24 bits.
    Mxf,
    /// WAV (RF64 where it outgrows 4 GiB), of sound alone.
    Wav,
    /// MPEG-4 audio, of sound alone.
    M4a,
    /// FLAC, of sound alone.
    Flac,
    /// MP3, of sound alone.
    Mp3,
    /// Ogg with Opus in it (`.opus`), of sound alone.
    Opus,
}

impl Container {
    /// The container that a path names by its extension, `.mp4`, `.mov`, `.mxf`, `.wav`,
    /// `.m4a`, `.flac`, `.mp3` or `.opus`, passing over a last `.part`: `cut.mp4.part` is
    /// written as MP4.
    fn of(path: &Path) -> Result<Self, MediaError> {
        let mut named = path.extension();
        if named.is_some_and(|extension| extension.eq_ignore_ascii_case("part")) {
            named = path.file_stem().map(Path::new).and_then(Path::extension);
        }
        match named.and_then(|extension| extension.to_str()) {
            Some(extension) if extension.eq_ignore_ascii_case("mp4") => Ok(Self::Mp4),
            Some(extension) if extension.eq_ignore_ascii_case("mov") => Ok(Self::Mov),
            Some(extension) if extension.eq_ignore_ascii_case("mxf") => Ok(Self::Mxf),
            Some(extension) if extension.eq_ignore_ascii_case("wav") => Ok(Self::Wav),
            Some(extension) if extension.eq_ignore_ascii_case("m4a") => Ok(Self::M4a),
            Some(extension) if extension.eq_ignore_ascii_case("flac") => Ok(Self::Flac),
            Some(extension) if extension.eq_ignore_ascii_case("mp3") => Ok(Self::Mp3),
            Some(extension) if extension.eq_ignore_ascii_case("opus") => Ok(Self::Opus),
            _ => Err(MediaError::Unsupported(
                "a file is written as .mp4, .mov, .mxf, .wav, .m4a, .flac, .mp3 or .opus".into(),
            )),
        }
    }

    /// The name of its muxer in libav.
    fn muxer(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mxf => "mxf",
            Self::Wav => "wav",
            Self::M4a => "ipod",
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::Opus => "opus",
        }
    }

    /// Whether it holds sound of `codec`: AAC in MP4, `QuickTime` and `.m4a`; PCM in
    /// `QuickTime` and WAV, and of 24 bits in MXF; FLAC in MP4 and `.flac`; MP3 in MP4,
    /// `QuickTime` and `.mp3`; Opus in MP4 and `.opus`.
    fn holds(self, codec: AudioCodec) -> bool {
        match codec {
            AudioCodec::Aac { .. } => matches!(self, Self::Mp4 | Self::Mov | Self::M4a),
            AudioCodec::PcmS24 => matches!(self, Self::Mov | Self::Mxf | Self::Wav),
            AudioCodec::PcmF32 => matches!(self, Self::Mov | Self::Wav),
            AudioCodec::Flac => matches!(self, Self::Mp4 | Self::Flac),
            AudioCodec::Mp3 { .. } => matches!(self, Self::Mp4 | Self::Mov | Self::Mp3),
            AudioCodec::Opus { .. } => matches!(self, Self::Mp4 | Self::Opus),
        }
    }

    /// Whether it holds a picture.
    fn pictured(self) -> bool {
        matches!(self, Self::Mp4 | Self::Mov | Self::Mxf)
    }
}

/// Refuse sound that cannot be written so into `container`, before anything is opened: a
/// codec that the container does not hold ([`Container::holds`]), anything in MXF but PCM of
/// 24 bits at 48 kHz, a rate of 0 or one that the codec has not, too many channels for the
/// codec, or a mask that does not name as many speakers as there are channels.
fn check_audio(settings: &AudioSettings, container: Container) -> Result<(), MediaError> {
    let refuse = |why: String| Err(MediaError::Unsupported(why));
    let codec = settings.codec;
    if container == Container::Mxf && (codec != AudioCodec::PcmS24 || settings.rate != 48_000) {
        return refuse("an .mxf holds PCM of 24 bits at 48000 samples a second".into());
    }
    if !container.holds(codec) {
        let held = match codec {
            AudioCodec::Aac { .. } => "AAC is written in .mp4, .mov or .m4a",
            AudioCodec::PcmS24 | AudioCodec::PcmF32 => {
                "PCM is written in .mov or .wav, and of 24 bits in .mxf"
            }
            AudioCodec::Flac => "FLAC is written in .mp4 or .flac",
            AudioCodec::Mp3 { .. } => "MP3 is written in .mp4, .mov or .mp3",
            AudioCodec::Opus { .. } => "Opus is written in .mp4 or .opus",
        };
        return refuse(held.into());
    }
    if settings.rate == 0 || i32::try_from(settings.rate).is_err() {
        return refuse("a rate of sound too high or 0".into());
    }
    if let Some(rates) = codec.rates() {
        if !rates.contains(&settings.rate) {
            let rates: Vec<String> = rates.iter().map(u32::to_string).collect();
            return refuse(format!(
                "{} is written at {} samples a second",
                codec.name(),
                rates.join(", ")
            ));
        }
    }
    if settings.channels == 0 || settings.channels > codec.most_channels() {
        return refuse(format!(
            "{} is written with 1 to {} channels",
            codec.name(),
            codec.most_channels()
        ));
    }
    if settings.mask != 0 && settings.mask.count_ones() != u32::from(settings.channels) {
        return refuse(format!(
            "a mask of {} speakers for {} channels",
            settings.mask.count_ones(),
            settings.channels
        ));
    }
    Ok(())
}

/// Refuse a picture that cannot be written so, before anything is opened.
#[allow(clippy::too_many_lines, reason = "each thing that cannot be, in turn")]
fn check(
    settings: &VideoSettings,
    container: Container,
    options: &VideoOptions,
) -> Result<(), MediaError> {
    let refuse = |why: &str| Err(MediaError::Unsupported(why.to_owned()));
    if options.prores.is_some() && settings.codec != Codec::ProRes {
        return refuse("a profile of ProRes is of a picture of ProRes");
    }
    if options.dnx.is_some() && settings.codec != Codec::DnxHr {
        return refuse("a profile of DNxHR is of a picture of DNxHR");
    }
    if settings.codec == Codec::DnxHr
        && (options.bit_rate.is_some()
            || options.key_interval.is_some()
            || options.b_frames.is_some())
    {
        return refuse(
            "DNxHR is written at the rate of its profile, every frame a key frame: it takes no \
             rate of bits, interval of key frames or B-frames",
        );
    }
    if options.alpha && !(settings.codec == Codec::ProRes && options.prores_of(settings).is_4444())
    {
        return refuse("alpha is written in ProRes 4444 or 4444 XQ");
    }
    if settings.codec == Codec::ProRes
        && (options.bit_rate.is_some()
            || options.key_interval.is_some()
            || options.b_frames.is_some())
    {
        return refuse(
            "ProRes is written at the rate of its profile, every frame a key frame: it takes \
             no rate of bits, interval of key frames or B-frames",
        );
    }
    if options
        .bit_rate
        .is_some_and(|rate| rate.mean == 0 || rate.most < rate.mean)
    {
        return refuse("a rate of bits is a mean above 0 and a most that is no less");
    }
    let whole = |rate: u64| usize::try_from(rate).is_ok() && i64::try_from(rate).is_ok();
    if options
        .bit_rate
        .is_some_and(|rate| !whole(rate.mean) || !whole(rate.most))
    {
        return refuse("a rate of bits too high");
    }
    if options
        .key_interval
        .zip(options.b_frames)
        .is_some_and(|(gop, b)| u32::from(b) > gop.saturating_sub(2))
    {
        return refuse("B-frames do not fit the key frame interval");
    }
    if options.key_interval == Some(0) {
        return refuse("a key frame is written every frame or more");
    }
    if options
        .profile
        .is_some_and(|profile| !profile.fits(settings.codec, settings.bits))
    {
        return refuse(
            "a profile is baseline, main or high of H.264, main of HEVC of 8 bits or main10 \
             of HEVC of 10",
        );
    }
    if options
        .timecode
        .is_some_and(|timecode| !timecode.is_of(settings.rate))
    {
        return refuse(
            "a timecode is hours to 23, minutes and seconds to 59 and a frame of the second, \
             dropping frames at 29.97 or 59.94 frames a second alone, where the first numbers \
             of a minute that is not a tenth are not counted",
        );
    }
    if settings.width == 0
        || settings.height == 0
        || !settings.width.is_multiple_of(2)
        || !settings.height.is_multiple_of(2)
    {
        return refuse("a picture is written with an even width and height");
    }
    if settings.width > 16384 || settings.height > 16384 {
        return refuse("a picture is written at most 16384 pixels wide and high");
    }
    let Rate { num, den } = settings.rate;
    if num == 0 || den == 0 || i32::try_from(num).is_err() || i32::try_from(den).is_err() {
        return refuse("a rate of frames is written with numbers from 1 to 2147483647");
    }
    match (settings.codec, settings.bits) {
        (Codec::H264, 8) | (Codec::Hevc | Codec::ProRes | Codec::Av1 | Codec::DnxHr, 8 | 10) => {}
        (Codec::H264, _) => return refuse("H.264 is written in 8 bits"),
        _ => return refuse("a picture is written in 8 or 10 bits"),
    }
    if settings.codec == Codec::ProRes && container == Container::Mp4 {
        return refuse("ProRes is written in .mov");
    }
    if settings.codec == Codec::Av1 && container == Container::Mov {
        return refuse("AV1 is written in .mp4");
    }
    if settings.codec == Codec::DnxHr {
        if container == Container::Mp4 {
            return refuse("DNxHR is written in .mov or .mxf");
        }
        if settings.width < DNXHR_LEAST.0 || settings.height < DNXHR_LEAST.1 {
            return refuse("DNxHR is written at least 256 pixels wide and 120 high");
        }
    } else if container == Container::Mxf {
        return refuse("an .mxf is written of DNxHR");
    }
    if container == Container::Mxf && !mxf_takes(settings.rate) {
        return refuse(
            "an .mxf is written at 24, 25, 30, 48, 50, 60, 72, 75, 90, 96, 100 or 120 frames a \
             second, or at 1000/1001 of one of those but 25, 50, 75 and 100",
        );
    }
    if !container.pictured() {
        return refuse("a picture is written in .mp4, .mov or .mxf");
    }
    Ok(())
}

/// The format that `encoder` is given the frames of a picture in: of `ProRes`, 4:2:2 in 10
/// bits, or 4:4:4 for 4444 and 4444 XQ, with a plane of alpha where the picture has alpha; of
/// `DNxHR`, 4:2:2 in the 8 or 10 bits of its profile, or 4:4:4 in 10; of the encoders of the
/// graphics card, NV12 or P010; of SVT-AV1, 4:2:0 with its planes apart.
fn input_format(encoder: EncoderPath, settings: &VideoSettings, options: &VideoOptions) -> Pixel {
    match (settings.codec, settings.bits) {
        (Codec::ProRes, _) => match (options.prores_of(settings).is_4444(), options.alpha) {
            (false, _) => Pixel::YUV422P10LE,
            (true, false) => Pixel::YUV444P10LE,
            (true, true) => Pixel::YUVA444P10LE,
        },
        (Codec::DnxHr, _) => match options.dnx_of(settings) {
            DnxProfile::Lb | DnxProfile::Sq | DnxProfile::Hq => Pixel::YUV422P,
            DnxProfile::Hqx => Pixel::YUV422P10LE,
            DnxProfile::P444 => Pixel::YUV444P10LE,
        },
        (_, 10) if encoder == EncoderPath::SvtAv1 => Pixel::YUV420P10LE,
        _ if encoder == EncoderPath::SvtAv1 => Pixel::YUV420P,
        (_, 10) => Pixel::P010LE,
        _ => Pixel::NV12,
    }
}

/// What an encoder of a picture is opened with, beside the size, the rate and the colours of
/// the picture: worked out of the settings before anything is opened ([`recipe`]), so that it
/// can be held to what it always was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Recipe {
    /// A key frame at least every so many frames.
    gop: u32,
    /// The mean bits a second that are aimed at; 0 where the rate is set by quality.
    bit_rate: usize,
    /// The most bits a second, where the rate is set by bits.
    max_bit_rate: Option<usize>,
    /// The most B-frames between two frames that are not, where it is said.
    b_frames: Option<usize>,
    /// The quality of the whole picture, of the encoders that take it so (the ICQ of Quick
    /// Sync, the lambda of `VideoToolbox`).
    global_quality: Option<i32>,
    /// Whether that quality is a fixed scale (`VideoToolbox`).
    fixed_quality: bool,
    /// Whether it is coded on the processor, a frame on each thread (`ProRes`).
    frame_threads: bool,
    /// The options of the encoder's own, by their names, in the order they are given.
    options: Vec<(&'static str, String)>,
}

/// A mean of bits a second that fits the picture of `settings` at its quality: 15, 10 or 6
/// hundredths of a bit a pixel, for `High`, `Medium` and `Small`.
fn fitting_bit_rate(settings: &VideoSettings) -> u64 {
    let hundredths = match settings.quality {
        Quality::High => 15,
        Quality::Medium => 10,
        Quality::Small => 6,
    };
    let pixels = u64::from(settings.width) * u64::from(settings.height);
    let a_second = pixels * u64::from(settings.rate.num) / u64::from(settings.rate.den).max(1);
    a_second * hundredths / 100
}

/// What `encoder` is opened with for a picture of `settings`, and what else `given` asks of
/// it. With nothing more asked, it is what every file was written with.
#[allow(clippy::too_many_lines, reason = "each encoder in turn")]
fn recipe(encoder: EncoderPath, settings: &VideoSettings, given: &VideoOptions) -> Recipe {
    let codec = settings.codec;
    let mut options: Vec<(&'static str, String)> = Vec::new();
    // An option said twice is the last that was said, where the first stood.
    let mut set = |name: &'static str, value: &str| match options
        .iter_mut()
        .find(|(said, _)| *said == name)
    {
        Some((_, was)) => value.clone_into(was),
        None => options.push((name, value.to_owned())),
    };
    // A key frame every 2 s or so, so that the file is sought in quickly; or as often as asked.
    let every = (2 * u64::from(settings.rate.num)).div_ceil(u64::from(settings.rate.den).max(1));
    let gop = given
        .key_interval
        .unwrap_or_else(|| u32::try_from(every).unwrap_or(u32::MAX))
        .max(1);
    let quantizer = if codec == Codec::Av1 {
        settings.quality.av1_quantizer()
    } else {
        settings.quality.quantizer()
    };
    let (mut global_quality, mut fixed_quality, mut frame_threads) = (None, false, false);
    // The mean bits a second that are said where the rate is set by quality: none, but of
    // Media Foundation, and of `VideoToolbox` allowed the processor in H.264.
    let mut nominal = 0_u64;
    // H.264 in its High profile, which some encoders do not choose by themselves; HEVC in Main
    // or Main 10, as the bits of its frames say.
    let foundation = encoder == EncoderPath::MediaFoundation;
    if codec == Codec::H264 && !encoder.is_videotoolbox() && !foundation {
        set("profile", "high");
    }
    // HEVC of 10 bits is Main 10, as HDR10 and HLG are written, asked for by name of the
    // encoders of the cards (which chose it by themselves of frames of 10 bits, and are told
    // so outright).
    if codec == Codec::Hevc
        && settings.bits > 8
        && matches!(
            encoder,
            EncoderPath::Nvenc | EncoderPath::Qsv | EncoderPath::Amf
        )
    {
        set("profile", "main10");
    }
    // The profile asked for, by the name that the encoder has for it. Media Foundation has no
    // names for them: it is told High of H.264 by its number, where it would write Baseline,
    // and writes Main of HEVC by itself.
    if foundation {
        if codec == Codec::H264 {
            set(
                "profile",
                match given.profile {
                    Some(Profile::Baseline) => "66",
                    Some(Profile::Main) => "77",
                    _ => "100",
                },
            );
        }
    } else if let Some(profile) = given.profile {
        set("profile", profile.option(encoder));
    }
    // The rate is set by quality, the bits a second left at 0 (their default is 200 kb/s); or
    // by a mean of bits a second with a most, each encoder in its mode of a varying rate.
    let by_quality = given.bit_rate.is_none();
    match encoder {
        EncoderPath::Nvenc => {
            set("preset", "p5");
            set("tune", "hq");
            set("rc", "vbr");
            if by_quality {
                set("cq", &quantizer.to_string());
            }
        }
        EncoderPath::Qsv => {
            // A global quality without a highest rate is ICQ, its constant quality; a rate
            // with a most above it, its VBR.
            if by_quality {
                global_quality = Some(i32::try_from(quantizer).unwrap_or(23));
            }
        }
        EncoderPath::Amf if codec == Codec::Av1 => {
            // The quantizers of AV1 of AMF go from 0 to 255, four to one of the scale to 63,
            // and it has none of B-frames.
            if by_quality {
                set("rc", "cqp");
                set("quality", "quality");
                for frame in ["qp_i", "qp_p"] {
                    set(frame, &(4 * quantizer).to_string());
                }
            } else {
                set("rc", "vbr_peak");
                set("quality", "quality");
            }
        }
        EncoderPath::Amf => {
            if by_quality {
                set("rc", "cqp");
                set("quality", "quality");
                for frame in ["qp_i", "qp_p", "qp_b"] {
                    set(frame, &quantizer.to_string());
                }
            } else {
                set("rc", "vbr_peak");
                set("quality", "quality");
            }
        }
        EncoderPath::VideoToolbox | EncoderPath::VideoToolboxSoftware => {
            // Allowed the processor, it is Apple's encoder there where the graphics does not
            // open, whose H.264 has no constant quality: it goes by a mean of bits that fits
            // the picture, as Media Foundation is told one. Its HEVC has one, as the graphics.
            let software = encoder == EncoderPath::VideoToolboxSoftware;
            if software {
                set("allow_sw", "1");
            }
            if by_quality && software && codec == Codec::H264 {
                nominal = fitting_bit_rate(settings);
            } else if by_quality {
                // A constant quality of 0 to 100, in units of lambda.
                let quality = match settings.quality {
                    Quality::High => 75,
                    Quality::Medium => 60,
                    Quality::Small => 45,
                };
                fixed_quality = true;
                global_quality = Some(quality * ff::ffi::FF_QP2LAMBDA);
            }
        }
        EncoderPath::ProResKs => {
            // Its frames say who made them as libav has it, `Lavc`: not as Apple's encoder.
            set("profile", given.prores_of(settings).option());
            // Alpha in 16 bits, as the frames give it; a picture without alpha has none.
            if given.alpha {
                set("alpha_bits", "16");
            }
            // ProRes is coded on the processor, a frame on each thread.
            frame_threads = true;
        }
        EncoderPath::Dnx => {
            // The profile sets its rate of bits by the size of the picture; it is coded on the
            // processor, a frame on each thread.
            set("profile", given.dnx_of(settings).name());
            frame_threads = true;
        }
        EncoderPath::MediaFoundation => {
            // A quality of 0 to 100, or a mean of bits with a most (its peak-constrained VBR).
            // HEVC is encoded by a transform of the hardware, the only ones that Windows has
            // of it.
            if by_quality {
                let quality = match settings.quality {
                    Quality::High => 80,
                    Quality::Medium => 65,
                    Quality::Small => 50,
                };
                set("rate_control", "quality");
                set("quality", &quality.to_string());
                // Beside the quality, a mean of bits that fits the picture: a transform must be
                // told one, and one that sets no rate by quality goes by it.
                nominal = fitting_bit_rate(settings);
            } else {
                set("rate_control", "pc_vbr");
            }
            if codec == Codec::Hevc {
                set("hw_encoding", "1");
            }
        }
        EncoderPath::SvtAv1 => {
            // Its preset 8 of 13, fast enough for an export on the processor; a constant rate
            // factor, or a mean of bits with a most (its VBR).
            set("preset", "8");
            if by_quality {
                set("crf", &quantizer.to_string());
            }
        }
    }
    let bits = |rate: u64| usize::try_from(rate).unwrap_or(usize::MAX);
    Recipe {
        gop,
        bit_rate: bits(given.bit_rate.map_or(nominal, |rate| rate.mean)),
        // SVT-AV1 takes a most with a constant rate factor alone: of a rate of bits, its mean.
        max_bit_rate: given
            .bit_rate
            .filter(|_| encoder != EncoderPath::SvtAv1)
            .map(|rate| bits(rate.most)),
        b_frames: given.b_frames.map(usize::from).or_else(|| {
            // Leave ordinary GOPs on the encoder's automatic setting.
            given
                .key_interval
                .filter(|&n| n < 9 && encoder.has_b_frames(codec))
                .map(|n| n.saturating_sub(2) as usize)
        }),
        global_quality,
        fixed_quality,
        frame_threads,
        options,
    }
}

/// Open the encoder of a picture, for a file whose header holds what the decoder needs (as MP4
/// and `QuickTime` have it); the reason it cannot be opened, if it cannot.
fn open_video(
    encoder: EncoderPath,
    settings: &VideoSettings,
    tags: &ColorTags,
    given: &VideoOptions,
) -> Result<ff::encoder::Video, String> {
    let codec = settings.codec;
    let name = encoder
        .encoder_name(codec)
        .ok_or_else(|| format!("{encoder} does not encode {}", codec.name()))?;
    let found = ff::encoder::find_by_name(name)
        .ok_or_else(|| format!("this build of libav has no {name}"))?;
    let mut context = ff::codec::Context::new_with_codec(found)
        .encoder()
        .video()
        .map_err(|error| format!("{name} cannot be set up: {error}"))?;
    let Rate { num, den } = settings.rate;
    let (num, den) = (
        i32::try_from(num).map_err(|_| "a rate too high")?,
        i32::try_from(den).map_err(|_| "a rate too high")?,
    );
    let recipe = recipe(encoder, settings, given);
    context.set_width(settings.width);
    context.set_height(settings.height);
    context.set_format(input_format(encoder, settings, given));
    context.set_time_base((den, num));
    context.set_frame_rate(Some((num, den)));
    context.set_gop(recipe.gop);
    context.set_bit_rate(recipe.bit_rate);
    if let Some(most) = recipe.max_bit_rate {
        context.set_max_bit_rate(most);
    }
    if let Some(most) = recipe.b_frames {
        context.set_max_b_frames(most);
    }
    ffi::tag(&mut context, tags);
    // HDR (studio5-vivid): the light of the content, for an encoder that reads it of its context.
    if let Some(light) = tags.light {
        ffi::light_context(&mut context, light);
    }
    let mut flags = ff::codec::Flags::GLOBAL_HEADER;
    if recipe.fixed_quality {
        flags |= ff::codec::Flags::QSCALE;
    }
    // SVT-AV1 begins each of its groups of pictures with a key frame, at which the file is
    // sought, only where the groups are closed; else with a frame that is no key frame.
    if encoder == EncoderPath::SvtAv1 {
        flags |= ff::codec::Flags::CLOSED_GOP;
    }
    if let Some(quality) = recipe.global_quality {
        context.set_global_quality(quality);
    }
    if recipe.frame_threads {
        ffi::set_threads(&mut context, 0, true);
    }
    let mut options = ff::Dictionary::new();
    for (word, value) in &recipe.options {
        options.set(word, value);
    }
    context.set_flags(flags);
    context
        .open_as_with(found, options)
        .map_err(|error| format!("{name} cannot be opened: {error}"))
}

/// The layout of the channels of `settings`: its mask, in libav's order of the bits, or libav's
/// default for that many channels.
fn channel_layout(settings: &AudioSettings) -> ff::ChannelLayout {
    if settings.mask == 0 {
        return ff::ChannelLayout::default(i32::from(settings.channels));
    }
    ff::ChannelLayout(ff::ffi::AVChannelLayout {
        order: ff::ffi::AVChannelOrder::AV_CHANNEL_ORDER_NATIVE,
        nb_channels: i32::from(settings.channels),
        u: ff::ffi::AVChannelLayout__bindgen_ty_1 {
            mask: settings.mask,
        },
        opaque: std::ptr::null_mut(),
    })
}

/// Open the encoder of the sound: libav's AAC or LAME's MP3, of 32-bit floats a channel at a
/// time; libav's PCM or FLAC, of 32-bit integers (of which 24 bits are written), or its PCM or
/// libopus, of 32-bit floats, the channels interleaved.
fn open_audio(settings: AudioSettings) -> Result<ff::encoder::Audio, MediaError> {
    use ff::format::sample::Type;
    let name = settings.codec.encoder_name();
    let failed = |error: ff::Error| MediaError::Encode(format!("{name} cannot be opened: {error}"));
    let found = ff::encoder::find_by_name(name)
        .ok_or_else(|| MediaError::Encode(format!("this build of libav has no {name}")))?;
    let rate = i32::try_from(settings.rate)
        .ok()
        .filter(|&rate| rate > 0)
        .ok_or_else(|| MediaError::Unsupported("a rate of sound too high or 0".into()))?;
    let most = settings.codec.most_channels();
    if settings.channels == 0 || settings.channels > most {
        return Err(MediaError::Unsupported(format!(
            "{name} is written with 1 to {most} channels"
        )));
    }
    let mut context = ff::codec::Context::new_with_codec(found)
        .encoder()
        .audio()
        .map_err(failed)?;
    context.set_rate(rate);
    context.set_format(match settings.codec {
        AudioCodec::Aac { .. } | AudioCodec::Mp3 { .. } => ff::format::Sample::F32(Type::Planar),
        AudioCodec::PcmS24 | AudioCodec::Flac => ff::format::Sample::I32(Type::Packed),
        AudioCodec::PcmF32 | AudioCodec::Opus { .. } => ff::format::Sample::F32(Type::Packed),
    });
    context.set_channel_layout(channel_layout(&settings));
    if let Some(bitrate) = settings.codec.bit_rate() {
        context.set_bit_rate(usize::try_from(bitrate).unwrap_or(usize::MAX));
    }
    context.set_time_base((1, rate));
    context.set_flags(ff::codec::Flags::GLOBAL_HEADER);
    context.open_as(found).map_err(failed)
}

/// A stream of the file: its index, the time bases of its encoder and of the file, and how much
/// earlier than its encoder says each packet is decoded ([`decode_lead`]).
#[derive(Clone, Copy)]
struct Track {
    index: usize,
    encoder: ff::Rational,
    file: ff::Rational,
    /// In the time base of the encoder.
    earlier: i64,
}

/// How many frames earlier than libav says each packet of a picture of `codec` by `encoder` is
/// decoded. `VideoToolbox` of macOS reorders the B-frames of H.264 as a pyramid, two frames deep,
/// as it does those of HEVC; libav (`videotoolboxenc`) allows HEVC two frames of delay and H.264
/// one, so that a B-frame of H.264 would be decoded after it is shown, which no file takes. A
/// frame more holds every B-frame, and the same for every packet keeps the decode times in their
/// order; allowed the processor, it may still encode on the graphics, and is given the frame
/// too. The time base of the encoder of a picture is its frame.
fn decode_lead(encoder: EncoderPath, codec: Codec, options: &VideoOptions) -> i64 {
    i64::from(
        encoder.is_videotoolbox()
            && codec == Codec::H264
            && options.b_frames.is_some_and(|most| most > 0),
    )
}

/// The sound of a file being written: what was given and not yet encoded, and the next sample.
struct Sound {
    encoder: ff::encoder::Audio,
    track: Track,
    frame: ff::frame::Audio,
    codec: AudioCodec,
    channels: usize,
    /// Samples in each frame of the encoder (1024 of AAC), of each channel.
    frame_size: usize,
    /// The samples given and not yet encoded, interleaved, from `taken` on.
    pending: Vec<f32>,
    taken: usize,
    /// The number of the next sample to be encoded.
    next: i64,
}

impl Sound {
    /// Encode a frame of `count` samples from the pending ones, and write what comes out.
    fn encode(
        &mut self,
        count: usize,
        output: &mut ff::format::context::Output,
    ) -> Result<(), MediaError> {
        // Made writable at its full size, so that its memory holds a whole frame.
        self.frame.set_samples(self.frame_size);
        ffi::writable(&mut self.frame).map_err(MediaError::Encode)?;
        self.frame.set_samples(count);
        let from = &self.pending[self.taken..self.taken + count * self.channels];
        match self.codec {
            AudioCodec::Aac { .. } | AudioCodec::Mp3 { .. } => {
                for channel in 0..self.channels {
                    let plane = self.frame.plane_mut::<f32>(channel);
                    for (into, sample) in plane
                        .iter_mut()
                        .zip(from.iter().skip(channel).step_by(self.channels))
                    {
                        *into = *sample;
                    }
                }
            }
            AudioCodec::PcmF32 | AudioCodec::Opus { .. } => {
                let bytes = self.frame.data_mut(0);
                for (into, sample) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(from) {
                    *into = sample.to_ne_bytes();
                }
            }
            AudioCodec::PcmS24 | AudioCodec::Flac => {
                let bytes = self.frame.data_mut(0);
                for (into, sample) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(from) {
                    *into = s24(*sample).to_ne_bytes();
                }
            }
        }
        self.taken += count * self.channels;
        self.frame.set_pts(Some(self.next));
        self.next += i64::try_from(count).unwrap_or(i64::MAX);
        send(&mut self.encoder, Some(&self.frame), output, self.track)
    }

    /// Take the next samples, interleaved, and encode the whole frames that they make.
    fn give(
        &mut self,
        samples: &[f32],
        output: &mut ff::format::context::Output,
    ) -> Result<(), MediaError> {
        if !samples.len().is_multiple_of(self.channels) {
            return Err(MediaError::Encode(format!(
                "{} samples are not whole instants of {} channels",
                samples.len(),
                self.channels
            )));
        }
        self.pending.extend_from_slice(samples);
        let whole = self.frame_size * self.channels;
        while self.pending.len() - self.taken >= whole {
            self.encode(self.frame_size, output)?;
        }
        self.pending.drain(..self.taken);
        self.taken = 0;
        Ok(())
    }

    /// Encode what is left, in a shorter frame, and the end.
    fn end(&mut self, output: &mut ff::format::context::Output) -> Result<(), MediaError> {
        let left = (self.pending.len() - self.taken) / self.channels;
        if left > 0 {
            self.encode(left, output)?;
        }
        send(&mut self.encoder, None, output, self.track)
    }
}

/// A file of sound alone being written: PCM in WAV (RF64 once it outgrows the 4 GiB of WAV),
/// AAC in MPEG-4 audio (`.m4a`, its index moved before its data), FLAC in a `.flac`, MP3 in an
/// `.mp3` or Opus in an `.opus` (Ogg), as its path names (any of them with `.part` after it).
/// Sound is given in runs of any length by
/// [`SoundWriter::audio`], each after the last, from time 0. A writer that is dropped without
/// [`SoundWriter::finish`] leaves a file that cannot be played.
pub struct SoundWriter {
    output: ff::format::context::Output,
    sound: Sound,
}

impl SoundWriter {
    /// Make a file of sound at `path` and write its header.
    ///
    /// # Errors
    /// The path is not UTF-8 ([`MediaError::NotUtf8`]); it names no container of sound alone
    /// (`.wav`, `.m4a`, `.flac`, `.mp3`, `.opus`), or the sound cannot be written into it
    /// ([`MediaError::Unsupported`]: PCM in `.m4a`, AAC in WAV, too many channels, a rate
    /// that the codec has not); the encoder does not open
    /// ([`MediaError::Encode`]); or the file cannot be made ([`MediaError::Write`]).
    pub fn create(path: &Path, settings: AudioSettings) -> Result<Self, MediaError> {
        crate::init();
        let container = Container::of(path)?;
        if container.pictured() {
            return Err(MediaError::Unsupported(
                "sound alone is written as .wav, .m4a, .flac, .mp3 or .opus".into(),
            ));
        }
        check_audio(&settings, container)?;
        probe::checked(path)?;
        let encoder = open_audio(settings)?;
        let full = std::path::absolute(path)?;
        let url = format!("file:{}", probe::checked(&full)?);
        let write = |error: ff::Error| {
            MediaError::Write(format!("{} cannot be written: {error}", path.display()))
        };
        let mut output = ff::format::output_as(&url, container.muxer()).map_err(write)?;
        let index = {
            let mut stream = output.add_stream_with(&encoder).map_err(write)?;
            stream.set_time_base(encoder.time_base());
            stream.index()
        };
        let mut options = ff::Dictionary::new();
        match container {
            Container::Wav => options.set("rf64", "auto"),
            Container::M4a => options.set("movflags", "+faststart"),
            _ => {}
        }
        output.write_header_with(options).map_err(write)?;
        let sound = sound_of(encoder, settings, index, &output);
        Ok(Self { output, sound })
    }

    /// The name of its encoder in libav: `pcm_s24le`, `pcm_f32le`, `aac`, `flac`,
    /// `libmp3lame` or `libopus`.
    #[must_use]
    pub fn encoder(&self) -> &'static str {
        self.sound.codec.encoder_name()
    }

    /// Encode the next samples: 32-bit floats, interleaved, as many channels an instant as the
    /// file has (in the order of the bits of its mask). Those that do not fill a frame of the
    /// encoder are kept for the next run, or for [`SoundWriter::finish`].
    ///
    /// # Errors
    /// The samples are not whole instants ([`MediaError::Encode`]); or they cannot be encoded,
    /// or the file cannot be written.
    pub fn audio(&mut self, samples: &[f32]) -> Result<(), MediaError> {
        self.sound.give(samples, &mut self.output)
    }

    /// Encode what is left and write the end of the file.
    ///
    /// # Errors
    /// What is left cannot be encoded, or the file cannot be written.
    pub fn finish(mut self) -> Result<(), MediaError> {
        self.sound.end(&mut self.output)?;
        self.output.write_trailer().map_err(|error| {
            MediaError::Write(format!("the end of the file cannot be written: {error}"))
        })
    }
}

/// A sample as PCM of 24 bits, in the top 24 bits of an `i32`, as libav's `pcm_s24le` takes it:
/// clipped to −1…1 and rounded to the nearest of the steps of 2⁻²³, 1 written as the largest,
/// 1 − 2⁻²³ (and what is not a number as 0).
#[allow(
    clippy::cast_possible_truncation,
    reason = "rounded and clamped to the range of 24 bits"
)]
fn s24(sample: f32) -> i32 {
    let scaled = (f64::from(sample).clamp(-1.0, 1.0) * 8_388_608.0).round();
    let code = scaled.clamp(-8_388_608.0, 8_388_607.0) as i32;
    code << 8
}

/// The sound of a file of `settings` written into `output` as stream `index`: its encoder, and
/// a frame to give it.
fn sound_of(
    encoder: ff::encoder::Audio,
    settings: AudioSettings,
    index: usize,
    output: &ff::format::context::Output,
) -> Sound {
    let track = Track {
        index,
        encoder: encoder.time_base(),
        file: output
            .stream(index)
            .map_or(encoder.time_base(), |stream| stream.time_base()),
        earlier: 0,
    };
    let frame_size = usize::try_from(encoder.frame_size())
        .ok()
        .filter(|&size| size > 0)
        .unwrap_or(1024);
    let mut frame = ff::frame::Audio::new(encoder.format(), frame_size, encoder.channel_layout());
    frame.set_rate(settings.rate);
    Sound {
        encoder,
        track,
        frame,
        codec: settings.codec,
        channels: usize::from(settings.channels),
        frame_size,
        pending: Vec::new(),
        taken: 0,
        next: 0,
    }
}

/// A file being written: one picture, encoded on the graphics card or as `ProRes`, and sound in
/// AAC or PCM if it was asked for, in MP4 or `QuickTime` as its path names (`.mp4`, `.mov`, either with
/// `.part` after it). Its index is moved before its data when it is finished, so that it plays
/// while it is downloaded (`faststart`). A film may hold several tracks of sound
/// ([`Writer::create_with_tracks`]), each of a codec that its container holds.
///
/// Frames are given one after another by [`Writer::video`], each the frame after the last, so
/// that the first is at time 0 and frame `n` at `n` frames of the rate. Sound is given in runs
/// of any length by [`Writer::audio`], each after the last, from time 0. A writer that is
/// dropped without [`Writer::finish`] leaves a file that cannot be played.
pub struct Writer {
    output: ff::format::context::Output,
    used: EncoderPath,
    fallbacks: Vec<(EncoderPath, String)>,
    width: u32,
    height: u32,
    encoder: ff::encoder::Video,
    track: Track,
    /// The frame that a picture is copied or converted into, to be encoded.
    frame: ff::frame::Video,
    /// What converts pictures that are not in the format of the encoder.
    scaler: Option<Scaler>,
    /// How many frames were given.
    frames: i64,
    /// Its tracks of sound, in their order in the file.
    sounds: Vec<Sound>,
    /// Its tracks of subtitles, in their order in the file.
    texts: Vec<Text>,
    /// HDR Vivid (studio5-vivid): the metadata of the frames given and not yet come out of the
    /// encoder; and the SEIs of HDR10 that the encoder does not write ([`hdr10_messages`]).
    /// None of a film without either.
    marks: Option<hevc_sei::Marks>,
}

impl Writer {
    /// Make a file at `path` and write the header of its picture and sound, with the first
    /// encoder of [`encoders_for_picture`] that opens for these settings; those tried before
    /// it, and why they did not open, are in [`Writer::fallbacks`].
    ///
    /// # Errors
    /// The path is not UTF-8 ([`MediaError::NotUtf8`]); it names no container of `.mp4` or
    /// `.mov`, or the settings cannot be written ([`MediaError::Unsupported`]: an odd size, H.264
    /// of 10 bits, `ProRes` in MP4); no encoder of the codec opens
    /// ([`MediaError::NoEncoder`]); the sound cannot be encoded ([`MediaError::Encode`]); or
    /// the file cannot be made ([`MediaError::Write`]).
    pub fn create(
        path: &Path,
        video: VideoSettings,
        audio: Option<AudioSettings>,
    ) -> Result<Self, MediaError> {
        Self::create_tagged(path, video, audio, &ColorTags::default())
    }

    /// As [`Writer::create_tagged`], the picture encoded by `options` too: nothing more by
    /// default.
    ///
    /// # Errors
    /// As [`Writer::create`]; or the options cannot be ([`MediaError::Unsupported`]: a profile
    /// of `ProRes` for another codec, alpha for a picture that is not `ProRes` 4444).
    pub fn create_with(
        path: &Path,
        video: VideoSettings,
        audio: Option<AudioSettings>,
        tags: &ColorTags,
        options: &VideoOptions,
    ) -> Result<Self, MediaError> {
        Self::create_with_tracks(path, video, &Tracks::of(audio), tags, options)
    }

    /// As [`Writer::create_with`], the film holding the tracks of sound of `tracks`: none, one
    /// or several, each after the last in the file and named as it says, and each given its
    /// samples by [`Writer::audio_of`].
    ///
    /// # Errors
    /// As [`Writer::create_with`], for each track of sound.
    pub fn create_with_tracks(
        path: &Path,
        video: VideoSettings,
        tracks: &Tracks,
        tags: &ColorTags,
        options: &VideoOptions,
    ) -> Result<Self, MediaError> {
        let container = Container::of(path)?;
        check(&video, container, options)?;
        // The sound first: an encoder of sound that does not open is not one of the picture
        // that fails, to be passed for the next.
        for track in &tracks.sounds {
            check_audio(&track.settings, container)?;
            drop(open_audio(track.settings)?);
        }
        let mut fallbacks = Vec::new();
        // Each encoder in its turn, opened to see only once those before it did not write the
        // file: one that the file never comes to (Media Foundation, SVT-AV1 on a machine whose
        // card encodes) is never opened.
        for encoder in candidates(video.codec).iter().copied() {
            if let Err(why) = probe_encoder(encoder, &video, options) {
                fallbacks.push((encoder, why));
                continue;
            }
            match Self::create_on_with_tracks(path, encoder, video, tracks, tags, options) {
                Ok(mut writer) => {
                    writer.fallbacks = fallbacks;
                    return Ok(writer);
                }
                Err(MediaError::Encode(why)) => fallbacks.push((encoder, why)),
                Err(error) => return Err(error),
            }
        }
        // Found to open, and none writes: they are looked for again the next time.
        forget_encoders(&video, options);
        let why = if fallbacks.is_empty() {
            format!("{} opens on this machine", video.codec.name())
        } else {
            let tried: Vec<String> = fallbacks
                .iter()
                .map(|(encoder, why)| format!("{encoder}: {why}"))
                .collect();
            format!("{} opens: {}", video.codec.name(), tried.join("; "))
        };
        Err(MediaError::NoEncoder(why))
    }

    /// As [`Writer::create`], the file saying that its picture's colours are `tags`: in the
    /// parameters of its encoder and stream (and so in the `colr` of MP4 and `QuickTime`) and
    /// on every frame given to the encoder (so in the header of each frame of `ProRes`); and of
    /// HDR, its mastering display in the stream's side data (`mdcv`), and in the encoder's and
    /// on every frame, of which an encoder that writes it into the stream reads it (the SEI of
    /// HEVC: NVENC of its context or the frame, AMF and Quick Sync of the frame alone; of
    /// `VideoToolbox`, which writes none, it is put into each key frame once it is encoded). Its
    /// light ([`Writer::set_content_light`]) is said when it is finished.
    ///
    /// # Errors
    /// As [`Writer::create`].
    pub fn create_tagged(
        path: &Path,
        video: VideoSettings,
        audio: Option<AudioSettings>,
        tags: &ColorTags,
    ) -> Result<Self, MediaError> {
        Self::create_with(path, video, audio, tags, &VideoOptions::default())
    }

    /// As [`Writer::create`], with `encoder` only.
    ///
    /// # Errors
    /// As [`Writer::create`]; where the encoder does not open, [`MediaError::Encode`].
    pub fn create_on(
        path: &Path,
        encoder: EncoderPath,
        video: VideoSettings,
        audio: Option<AudioSettings>,
    ) -> Result<Self, MediaError> {
        Self::create_tagged_on(path, encoder, video, audio, &ColorTags::default())
    }

    /// As [`Writer::create_on`], tagged as [`Writer::create_tagged`] says.
    ///
    /// # Errors
    /// As [`Writer::create_on`].
    pub fn create_tagged_on(
        path: &Path,
        encoder: EncoderPath,
        video: VideoSettings,
        audio: Option<AudioSettings>,
        tags: &ColorTags,
    ) -> Result<Self, MediaError> {
        Self::create_on_with(path, encoder, video, audio, tags, &VideoOptions::default())
    }

    /// As [`Writer::create_with`], with `encoder` only.
    ///
    /// # Errors
    /// As [`Writer::create_with`]; where the encoder does not open, [`MediaError::Encode`].
    pub fn create_on_with(
        path: &Path,
        encoder: EncoderPath,
        video: VideoSettings,
        audio: Option<AudioSettings>,
        tags: &ColorTags,
        options: &VideoOptions,
    ) -> Result<Self, MediaError> {
        Self::create_on_with_tracks(path, encoder, video, &Tracks::of(audio), tags, options)
    }

    /// As [`Writer::create_with_tracks`], with `encoder` only.
    ///
    /// # Errors
    /// As [`Writer::create_with_tracks`]; where the encoder does not open,
    /// [`MediaError::Encode`].
    #[allow(
        clippy::too_many_lines,
        reason = "the encoders, then each stream of the file, then its header"
    )]
    pub fn create_on_with_tracks(
        path: &Path,
        encoder: EncoderPath,
        video: VideoSettings,
        tracks: &Tracks,
        tags: &ColorTags,
        options: &VideoOptions,
    ) -> Result<Self, MediaError> {
        crate::init();
        let container = Container::of(path)?;
        check(&video, container, options)?;
        for track in &tracks.sounds {
            check_audio(&track.settings, container)?;
        }
        if !tracks.subtitles.is_empty() && !matches!(container, Container::Mp4 | Container::Mov) {
            return Err(MediaError::Unsupported(
                "tracks of subtitles are held by .mp4 and .mov".into(),
            ));
        }
        if encoder.encoder_name(video.codec).is_none() {
            return Err(MediaError::Unsupported(format!(
                "{encoder} does not encode {}",
                video.codec.name()
            )));
        }
        probe::checked(path)?;
        let opened = open_video(encoder, &video, tags, options).map_err(MediaError::Encode)?;
        let format = input_format(encoder, &video, options);
        let earlier = decode_lead(encoder, video.codec, options);
        let sound_encoders = tracks
            .sounds
            .iter()
            .map(|named| open_audio(named.settings))
            .collect::<Result<Vec<_>, _>>()?;

        // The path is given as a URL of the file protocol, as a file is read (`crate::probe`).
        let full = std::path::absolute(path)?;
        let url = format!("file:{}", probe::checked(&full)?);
        let write = |error: ff::Error| {
            MediaError::Write(format!("{} cannot be written: {error}", path.display()))
        };
        let mut output = ff::format::output_as(&url, container.muxer()).map_err(write)?;
        let rate = (video.rate.num, video.rate.den);
        #[allow(clippy::cast_possible_wrap)]
        let rate = ff::Rational::new(rate.0 as i32, rate.1 as i32);
        let video_index = {
            let mut stream = output.add_stream_with(&opened).map_err(write)?;
            stream.set_time_base(opened.time_base());
            stream.set_rate(rate);
            stream.set_avg_frame_rate(rate);
            // The timecode of the first frame, which MP4 and QuickTime keep in a track of
            // timecode beside the picture.
            if let Some(timecode) = &options.timecode {
                let mut said = ff::Dictionary::new();
                said.set("timecode", &timecode.to_string());
                stream.set_metadata(said);
            }
            stream.index()
        };
        if video.codec == Codec::Hevc {
            ffi::set_codec_tag(&mut output, video_index, *b"hvc1");
        }
        if let Some(mastering) = &tags.mastering {
            ffi::add_stream_side_data(
                &mut output,
                video_index,
                ffi::SideData::Mastering(mastering_bytes_of(mastering)),
            )
            .map_err(write_error(path))?;
        }
        let mut sound_indices = Vec::with_capacity(sound_encoders.len());
        for (sound, named) in sound_encoders.iter().zip(&tracks.sounds) {
            let mut stream = output.add_stream_with(sound).map_err(write)?;
            stream.set_time_base(sound.time_base());
            // The name of the track, which MP4 and QuickTime say as the name of the track and
            // of its handler.
            if let Some(title) = &named.title {
                let mut said = ff::Dictionary::new();
                said.set("title", title);
                said.set("handler_name", title);
                stream.set_metadata(said);
            }
            sound_indices.push(stream.index());
        }
        // The tracks of subtitles, their times the frames of the picture; each says its
        // language by the code that the file has for it, and its name.
        let mut text_indices = Vec::with_capacity(tracks.subtitles.len());
        for text in &tracks.subtitles {
            let index =
                ffi::add_text_stream(&mut output, &subtitle::ENTRY).map_err(write_error(path))?;
            if let Some(mut stream) = output.stream_mut(index) {
                stream.set_time_base(opened.time_base());
                let mut said = ff::Dictionary::new();
                let mp4 = container == Container::Mp4;
                let code = text
                    .language
                    .as_deref()
                    .and_then(|tag| subtitle::language_code(tag, mp4));
                if let Some(code) = code {
                    said.set("language", &code);
                }
                if let Some(title) = &text.title {
                    said.set("title", title);
                    said.set("handler_name", title);
                }
                stream.set_metadata(said);
            }
            text_indices.push(index);
        }
        let mut options = ff::Dictionary::new();
        // The index of MP4 and QuickTime is moved before their data; MXF has none to move.
        if container != Container::Mxf {
            options.set("movflags", "+faststart");
        }
        // FLAC and Opus in MP4, which libav long held to be experimental: said to be meant.
        let newer = |named: &SoundTrack| {
            matches!(
                named.settings.codec,
                AudioCodec::Flac | AudioCodec::Opus { .. }
            )
        };
        if container == Container::Mp4 && tracks.sounds.iter().any(newer) {
            options.set("strict", "experimental");
        }
        output.write_header_with(options).map_err(write)?;
        let track = |index: usize, encoder: ff::Rational| Track {
            index,
            encoder,
            file: output
                .stream(index)
                .map_or(encoder, |stream| stream.time_base()),
            earlier: 0,
        };
        let video_track = Track {
            earlier,
            ..track(video_index, opened.time_base())
        };
        let sounds = sound_encoders
            .into_iter()
            .zip(sound_indices)
            .zip(&tracks.sounds)
            .map(|((sound, index), named)| sound_of(sound, named.settings, index, &output))
            .collect();
        let texts = text_indices
            .into_iter()
            .zip(&tracks.subtitles)
            .map(|(index, text)| Text {
                track: track(index, opened.time_base()),
                cues: subtitle::laid(&text.cues),
            })
            .collect();
        let mut frame = ff::frame::Video::new(format, video.width, video.height);
        ffi::tag_frame(&mut frame, tags).map_err(MediaError::Encode)?;
        // HDR (studio5-vivid): the light of the content on every frame, where it is known.
        if let Some(light) = tags.light {
            ffi::light_frame(&mut frame, light).map_err(MediaError::Encode)?;
        }
        Ok(Self {
            output,
            used: encoder,
            fallbacks: Vec::new(),
            width: video.width,
            height: video.height,
            encoder: opened,
            track: video_track,
            frame,
            scaler: None,
            frames: 0,
            sounds,
            texts,
            marks: Some(hdr10_messages(encoder, video.codec, tags))
                .filter(|messages| !messages.is_empty())
                .map(hevc_sei::Marks::with_keys),
        })
    }

    /// The encoder that encodes the picture.
    #[must_use]
    pub fn encoder(&self) -> EncoderPath {
        self.used
    }

    /// Each encoder that was tried before the one that is used, and why it did not open.
    #[must_use]
    pub fn fallbacks(&self) -> &[(EncoderPath, String)] {
        &self.fallbacks
    }

    /// An error of the encoder of the picture, with its name.
    fn named(&self, error: MediaError) -> MediaError {
        match error {
            MediaError::Encode(why) => MediaError::Encode(format!("{}: {why}", self.used)),
            other => other,
        }
    }

    /// How many frames were given.
    #[must_use]
    pub fn frames(&self) -> i64 {
        self.frames
    }

    /// Write the cues of the tracks of subtitles that start at frame `until` or before it and
    /// are not written yet, each as a sample of its track, from its frame for its frames. The
    /// file itself shows nothing between two cues that do not meet.
    fn texts_until(&mut self, until: i64) -> Result<(), MediaError> {
        for text in &mut self.texts {
            while text.cues.front().is_some_and(|cue| cue.start <= until) {
                let Some(cue) = text.cues.pop_front() else {
                    break;
                };
                let mut packet = ff::Packet::copy(&subtitle::sample(&cue.text));
                packet.set_stream(text.track.index);
                packet.set_pts(Some(cue.start));
                packet.set_dts(Some(cue.start));
                packet.set_duration(cue.length);
                packet.rescale_ts(text.track.encoder, text.track.file);
                packet
                    .write_interleaved(&mut self.output)
                    .map_err(|error| {
                        MediaError::Write(format!("the file cannot be written: {error}"))
                    })?;
            }
        }
        Ok(())
    }

    /// Encode the next frame: a picture of the size of the file, in NV12 or P010, whatever the
    /// bits of the file (a picture of other bits is converted). Its number is not looked at:
    /// it is the frame after the last one given.
    ///
    /// # Errors
    /// The picture is of another size than the file's, of other bits than 8 or 10, or its
    /// planes are shorter than its size; or it cannot be encoded ([`MediaError::Encode`]); or
    /// the file cannot be written ([`MediaError::Write`]).
    pub fn video(&mut self, picture: &Picture) -> Result<(), MediaError> {
        if (picture.width, picture.height) != (self.width, self.height) {
            return Err(MediaError::Encode(format!(
                "a picture of {}×{} is given to a file of {}×{}",
                picture.width, picture.height, self.width, self.height
            )));
        }
        if !matches!(picture.bits, 8 | 10) {
            return Err(MediaError::Encode(format!(
                "a picture of {} bits is given",
                picture.bits
            )));
        }
        self.texts_until(self.frames)?;
        ffi::writable(&mut self.frame).map_err(MediaError::Encode)?;
        let format = ffi::format_of(picture);
        if format == self.frame.format() {
            copy_into(picture, &mut self.frame)?;
        } else {
            let (width, height) = (self.width, self.height);
            let target = self.frame.format();
            let scaler = match &mut self.scaler {
                Some(scaler) if scaler.0.input().format == format => scaler,
                slot => {
                    let made = ff::software::scaling::Context::get(
                        format,
                        width,
                        height,
                        target,
                        width,
                        height,
                        ff::software::scaling::Flags::BILINEAR,
                    )
                    .map_err(|error| {
                        MediaError::Encode(format!("pictures cannot be converted: {error}"))
                    })?;
                    slot.insert(Scaler(made))
                }
            };
            ffi::scale_from(scaler, picture, &mut self.frame).map_err(MediaError::Encode)?;
        }
        self.frame.set_pts(Some(self.frames));
        send_marked(
            &mut self.encoder,
            Some(&self.frame),
            &mut self.output,
            self.track,
            self.marks.as_mut(),
        )
        .map_err(|error| self.named(error))?;
        self.frames += 1;
        Ok(())
    }

    /// Encode the next frame from a picture that keeps its chroma: of 4:2:2 or 4:4:4 in 10 bits
    /// ([`PictureFormat::P216`], [`PictureFormat::P416`]), with alpha or without, as the encoder
    /// of the file takes its frames (`ProRes` 422 takes 4:2:2). Every sample is given to the
    /// encoder as it is, none of its chroma made of others: nothing is converted, but for the
    /// profiles of `DNxHR` of 8 bits (LB, SQ, HQ), whose codes are those of 10 bits rounded to 8.
    /// Its number is not looked at: it is the frame after the last one given.
    ///
    /// # Errors
    /// The picture is of another size than the file's, of another sampling than the encoder
    /// takes, with alpha where it takes none or without where it takes it, not of 10 bits, or
    /// its planes are shorter than its size; or it cannot be encoded ([`MediaError::Encode`]);
    /// or the file cannot be written ([`MediaError::Write`]).
    pub fn video_native(&mut self, picture: &NativePicture) -> Result<(), MediaError> {
        if (picture.width, picture.height) != (self.width, self.height) {
            return Err(MediaError::Encode(format!(
                "a picture of {}×{} is given to a file of {}×{}",
                picture.width, picture.height, self.width, self.height
            )));
        }
        let given = match (picture.format, picture.alpha) {
            (PictureFormat::P216, Alpha::Opaque) => Some(Pixel::YUV422P10LE),
            (PictureFormat::P416, Alpha::Opaque) => Some(Pixel::YUV444P10LE),
            (PictureFormat::P416, Alpha::Straight) => Some(Pixel::YUVA444P10LE),
            _ => None,
        };
        let takes = self.frame.format();
        // DNxHR of 8 bits takes the 4:2:2 of 10 that is read back from the card, made 8.
        let narrowed = given == Some(Pixel::YUV422P10LE) && takes == Pixel::YUV422P;
        let fits = given == Some(takes) || narrowed;
        if picture.bits != 10 || !fits {
            return Err(MediaError::Encode(format!(
                "a picture of {:?} in {} bits, its alpha {:?}, is given to an encoder of {:?}",
                picture.format,
                picture.bits,
                picture.alpha,
                self.frame.format()
            )));
        }
        self.texts_until(self.frames)?;
        ffi::writable(&mut self.frame).map_err(MediaError::Encode)?;
        if narrowed {
            planes_into_8(picture, &mut self.frame)?;
        } else {
            planes_into(picture, &mut self.frame)?;
        }
        self.frame.set_pts(Some(self.frames));
        send_marked(
            &mut self.encoder,
            Some(&self.frame),
            &mut self.output,
            self.track,
            self.marks.as_mut(),
        )
        .map_err(|error| self.named(error))?;
        self.frames += 1;
        Ok(())
    }

    /// Encode the next samples of the sound: 32-bit floats from -1 to 1, interleaved, as many
    /// channels an instant as the file has. Those that do not fill a frame of AAC are kept for
    /// the next run, or for [`Writer::finish`]. Of a film of several tracks of sound, they are
    /// those of the first.
    ///
    /// # Errors
    /// The file has no sound, or the samples are not whole instants ([`MediaError::Encode`]);
    /// or they cannot be encoded, or the file cannot be written.
    pub fn audio(&mut self, samples: &[f32]) -> Result<(), MediaError> {
        self.audio_of(0, samples)
    }

    /// As [`Writer::audio`], for the track of sound `track` of the file, counted from 0 in the
    /// order of its [`Tracks`]: as many channels an instant as that track has. Each track is
    /// given the samples of the same time, in whatever order.
    ///
    /// # Errors
    /// As [`Writer::audio`]; or the file has no such track ([`MediaError::Encode`]).
    pub fn audio_of(&mut self, track: usize, samples: &[f32]) -> Result<(), MediaError> {
        let count = self.sounds.len();
        let Some(sound) = self.sounds.get_mut(track) else {
            return Err(MediaError::Encode(if count == 0 {
                "sound is given to a file without sound".into()
            } else {
                format!("sound is given to track {track} of a file of {count} tracks of sound")
            }));
        };
        sound.give(samples, &mut self.output)
    }

    /// How many tracks of sound the file has.
    #[must_use]
    pub fn sound_tracks(&self) -> usize {
        self.sounds.len()
    }

    /// Say the light of the content of the picture (`MaxCLL` and `MaxFALL`), measured of its
    /// frames, in the stream's side data (`clli` of MP4 and `QuickTime`): given before
    /// [`Writer::finish`], which writes the index of the file and its description of the stream
    /// in it.
    ///
    /// # Errors
    /// libav cannot keep it.
    pub fn set_content_light(&mut self, light: ContentLight) -> Result<(), MediaError> {
        let mut bytes = Vec::with_capacity(8);
        bytes.extend_from_slice(&light.max_cll.to_ne_bytes());
        bytes.extend_from_slice(&light.max_fall.to_ne_bytes());
        ffi::add_stream_side_data(
            &mut self.output,
            self.track.index,
            ffi::SideData::ContentLight(bytes),
        )
        .map_err(MediaError::Write)
    }

    /// HDR Vivid (studio5-vivid). Give the dynamic metadata of HDR Vivid of the frame that is
    /// given next ([`Writer::video`], [`Writer::video_native`]): it is written into the stream
    /// as an SEI of that frame ([`crate::hevc_sei`]), put into its packet as the encoder gives
    /// it, whatever order the encoder gives its packets in. Once it is given of a frame it is
    /// to be given of every frame after: a frame that comes out without it is not written, and
    /// fails. The `cuvv` box of the file is put into it once it is finished
    /// ([`crate::cuvv::patch_file`]).
    ///
    /// # Errors
    /// The picture is not HEVC of 10 bits ([`MediaError::Unsupported`]); or the metadata holds
    /// what cannot be written ([`MediaError::Encode`]).
    pub fn set_vivid(&mut self, metadata: &vivid::Metadata) -> Result<(), MediaError> {
        let hevc = self.encoder.id() == ff::codec::Id::HEVC;
        if !hevc || ffi::depth(self.frame.format()) != Some(10) {
            return Err(MediaError::Unsupported(
                "HDR Vivid metadata is carried by HEVC of 10 bits".into(),
            ));
        }
        self.marks
            .get_or_insert_with(hevc_sei::Marks::default)
            .add(self.frames, metadata)
            .map_err(|error| MediaError::Encode(error.to_string()))
    }

    /// HDR Vivid (studio5-vivid). How many frames were written with their metadata of HDR
    /// Vivid so far.
    #[must_use]
    pub fn vivid_frames(&self) -> u64 {
        self.marks.as_ref().map_or(0, hevc_sei::Marks::marked)
    }

    /// Encode what is left, the last samples of sound in a shorter frame, and write the end
    /// of the file, with its index moved before its data.
    ///
    /// # Errors
    /// What is left cannot be encoded, or the file cannot be written.
    pub fn finish(mut self) -> Result<(), MediaError> {
        // The cues that start after the last frame given, if any, are written all the same.
        self.texts_until(i64::MAX)?;
        for sound in &mut self.sounds {
            sound.end(&mut self.output)?;
        }
        let marks = self.marks.as_mut();
        send_marked(&mut self.encoder, None, &mut self.output, self.track, marks)
            .map_err(|error| self.named(error))?;
        // HDR Vivid (studio5-vivid): every frame given its metadata came out with it.
        let left = self.marks.as_ref().map_or(0, hevc_sei::Marks::waiting);
        if left > 0 {
            return Err(MediaError::Encode(format!(
                "{left} frames given HDR Vivid metadata never came out of {}",
                self.used
            )));
        }
        self.output.write_trailer().map_err(|error| {
            MediaError::Write(format!("the end of the file cannot be written: {error}"))
        })
    }
}

/// Copy a picture into a frame of its format and size, a row at a time.
fn copy_into(picture: &Picture, frame: &mut ff::frame::Video) -> Result<(), MediaError> {
    let bytes = if picture.bits > 8 { 2 } else { 1 };
    let row = (picture.width as usize).div_ceil(2) * 2 * bytes;
    let rows = picture.height as usize;
    for (plane, from, stride, count) in [
        (0, &picture.luma, picture.luma_stride, rows),
        (1, &picture.chroma, picture.chroma_stride, rows.div_ceil(2)),
    ] {
        if stride < row || from.len() < stride * count {
            return Err(MediaError::Encode(
                "the planes of the picture are shorter than its size".into(),
            ));
        }
        let into_stride = frame.stride(plane);
        let into = frame.data_mut(plane);
        for y in 0..count {
            into[y * into_stride..y * into_stride + row]
                .copy_from_slice(&from[y * stride..y * stride + row]);
        }
    }
    Ok(())
}

/// Copy a picture of 4:2:2 or 4:4:4 in 10 bits into a frame of its size whose planes lie apart
/// (`yuv422p10le`, `yuv444p10le`, `yuva444p10le`): each code, the top 10 bits of a word of the
/// picture, as a word of the frame; Cb and Cr, which the picture keeps one after the other,
/// each into its plane; and alpha, which the picture keeps at the full scale of 16 bits, made a
/// code of 10 bits, rounded.
fn planes_into(picture: &NativePicture, frame: &mut ff::frame::Video) -> Result<(), MediaError> {
    let short = || MediaError::Encode("the planes of the picture are shorter than its size".into());
    let (width, height) = (picture.width as usize, picture.height as usize);
    let (chroma_width, chroma_height) = picture.chroma_size();
    let (chroma_width, chroma_height) = (chroma_width as usize, chroma_height as usize);
    if picture.luma_stride < 2 * width || picture.luma.len() < picture.luma_stride * height {
        return Err(short());
    }
    if picture.chroma_stride < 4 * chroma_width
        || picture.chroma.len() < picture.chroma_stride * chroma_height
    {
        return Err(short());
    }
    let stride = frame.stride(0);
    let into = frame.data_mut(0);
    for y in 0..height {
        let from = &picture.luma[y * picture.luma_stride..][..2 * width];
        let row = &mut into[y * stride..][..2 * width];
        for (code, sample) in row
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(from.as_chunks::<2>().0)
        {
            *code = (u16::from_le_bytes(*sample) >> 6).to_le_bytes();
        }
    }
    for (plane, first) in [(1, 0), (2, 2)] {
        let stride = frame.stride(plane);
        let into = frame.data_mut(plane);
        for y in 0..chroma_height {
            let from = &picture.chroma[y * picture.chroma_stride..][..4 * chroma_width];
            let row = &mut into[y * stride..][..2 * chroma_width];
            for (code, sample) in row
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(from.as_chunks::<4>().0)
            {
                let word = u16::from_le_bytes([sample[first], sample[first + 1]]);
                *code = (word >> 6).to_le_bytes();
            }
        }
    }
    if picture.alpha != Alpha::Opaque {
        if picture.alpha_plane.len() < picture.luma_stride * height {
            return Err(short());
        }
        let stride = frame.stride(3);
        let into = frame.data_mut(3);
        for y in 0..height {
            let from = &picture.alpha_plane[y * picture.luma_stride..][..2 * width];
            let row = &mut into[y * stride..][..2 * width];
            for (code, sample) in row
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(from.as_chunks::<2>().0)
            {
                let alpha = (u32::from(u16::from_le_bytes(*sample)) * 1023 + 32767) / 65535;
                *code = u16::try_from(alpha).unwrap_or(1023).to_le_bytes();
            }
        }
    }
    Ok(())
}

/// Copy a picture of 4:2:2 in 10 bits into a frame of 4:2:2 in 8 of its size whose planes lie
/// apart (`yuv422p`), as `DNxHR` LB, SQ and HQ take it: each code of 10 bits, the top 10 bits of
/// a word of the picture, made the code of 8 bits nearest to it (a code of 8 bits is four of
/// 10, in the limited range as in the full), a byte of the frame.
fn planes_into_8(picture: &NativePicture, frame: &mut ff::frame::Video) -> Result<(), MediaError> {
    let short = || MediaError::Encode("the planes of the picture are shorter than its size".into());
    let (width, height) = (picture.width as usize, picture.height as usize);
    let (chroma_width, chroma_height) = picture.chroma_size();
    let (chroma_width, chroma_height) = (chroma_width as usize, chroma_height as usize);
    if picture.luma_stride < 2 * width || picture.luma.len() < picture.luma_stride * height {
        return Err(short());
    }
    if picture.chroma_stride < 4 * chroma_width
        || picture.chroma.len() < picture.chroma_stride * chroma_height
    {
        return Err(short());
    }
    let narrow = |low: u8, high: u8| -> u8 {
        let code = u16::from_le_bytes([low, high]) >> 6;
        u8::try_from((code + 2) >> 2).unwrap_or(u8::MAX)
    };
    let stride = frame.stride(0);
    let into = frame.data_mut(0);
    for y in 0..height {
        let from = &picture.luma[y * picture.luma_stride..][..2 * width];
        let row = &mut into[y * stride..][..width];
        for (code, sample) in row.iter_mut().zip(from.as_chunks::<2>().0) {
            *code = narrow(sample[0], sample[1]);
        }
    }
    for (plane, first) in [(1, 0), (2, 2)] {
        let stride = frame.stride(plane);
        let into = frame.data_mut(plane);
        for y in 0..chroma_height {
            let from = &picture.chroma[y * picture.chroma_stride..][..4 * chroma_width];
            let row = &mut into[y * stride..][..chroma_width];
            for (code, sample) in row.iter_mut().zip(from.as_chunks::<4>().0) {
                *code = narrow(sample[first], sample[first + 1]);
            }
        }
    }
    Ok(())
}

/// Send an encoder a frame, or the end where there is none, and write the packets that come out
/// into the file.
fn send(
    encoder: &mut ff::codec::encoder::Encoder,
    frame: Option<&ff::Frame>,
    output: &mut ff::format::context::Output,
    track: Track,
) -> Result<(), MediaError> {
    send_marked(encoder, frame, output, track, None)
}

/// HDR Vivid (studio5-vivid). As [`send`], each packet given the SEI of its frame before it is
/// written, where `marks` holds the metadata of the frames.
fn send_marked(
    encoder: &mut ff::codec::encoder::Encoder,
    frame: Option<&ff::Frame>,
    output: &mut ff::format::context::Output,
    track: Track,
    mut marks: Option<&mut hevc_sei::Marks>,
) -> Result<(), MediaError> {
    let sent = match frame {
        Some(frame) => encoder.send_frame(frame),
        None => encoder.send_eof(),
    };
    match sent {
        Ok(()) => {}
        // The encoder has packets to be taken first; then it takes the frame.
        Err(ff::Error::Other { errno }) if errno == ff::util::error::EAGAIN => {
            drain(encoder, output, track, marks.as_deref_mut())?;
            match frame {
                Some(frame) => encoder.send_frame(frame),
                None => encoder.send_eof(),
            }
            .map_err(|error| {
                MediaError::Encode(format!("a frame cannot be encoded: {}", described(error)))
            })?;
        }
        Err(ff::Error::Eof) if frame.is_none() => {}
        Err(error) => {
            return Err(MediaError::Encode(format!(
                "a frame cannot be encoded: {}",
                described(error)
            )))
        }
    }
    drain(encoder, output, track, marks)
}

/// Write the packets that an encoder has ready into the file.
fn drain(
    encoder: &mut ff::codec::encoder::Encoder,
    output: &mut ff::format::context::Output,
    track: Track,
    mut marks: Option<&mut hevc_sei::Marks>,
) -> Result<(), MediaError> {
    let mut packet = ff::Packet::empty();
    loop {
        match encoder.receive_packet(&mut packet) {
            Ok(()) => {
                // HDR Vivid (studio5-vivid): the SEI of the frame of this packet, found by the
                // time that the packet has of the encoder, before it is given that of the file.
                if let Some(marks) = marks.as_deref_mut() {
                    hevc_sei::mark_packet(marks, &mut packet)
                        .map_err(|error| MediaError::Encode(error.to_string()))?;
                }
                packet.set_stream(track.index);
                if track.earlier != 0 {
                    packet.set_dts(packet.dts().map(|dts| dts - track.earlier));
                }
                packet.rescale_ts(track.encoder, track.file);
                // A packet without data is written too: FLAC ends with one (see
                // `ffi::write_interleaved`).
                ffi::write_interleaved(output, &mut packet).map_err(|error| {
                    MediaError::Write(format!("the file cannot be written: {}", described(error)))
                })?;
            }
            Err(ff::Error::Other { errno }) if errno == ff::util::error::EAGAIN => return Ok(()),
            Err(ff::Error::Eof) => return Ok(()),
            Err(error) => {
                return Err(MediaError::Encode(format!(
                    "a frame cannot be encoded: {}",
                    described(error)
                )))
            }
        }
    }
}

/// The text of an error of libav, or its code where libav has no text for it.
fn described(error: ff::Error) -> String {
    let text = error.to_string();
    if text.is_empty() {
        format!("{error:?}")
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of 1080p at 29.97 frames a second.
    fn picture(codec: Codec, bits: u8, quality: Quality) -> VideoSettings {
        VideoSettings {
            codec,
            width: 1920,
            height: 1080,
            rate: Rate {
                num: 30000,
                den: 1001,
            },
            bits,
            quality,
        }
    }

    /// The options of a recipe, as a command line would say them.
    fn said(recipe: &Recipe) -> String {
        let options: Vec<String> = recipe
            .options
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        options.join(" ")
    }

    /// Every encoder is opened, where nothing more is asked of it, with what it was opened with
    /// before anything more could be asked: its options by their names and values, a key frame
    /// every 2 s, the rate set by quality, and nothing said of B-frames. This is written out,
    /// encoder by encoder, as the files of every version before were written.
    #[test]
    fn an_encoder_is_opened_as_it_always_was_where_nothing_more_is_asked() {
        use EncoderPath::{Amf, Nvenc, ProResKs, Qsv, VideoToolbox};
        let plain = VideoOptions::default();
        let lambda = ff::ffi::FF_QP2LAMBDA;
        #[rustfmt::skip]
        let always = [
            (Nvenc, Codec::H264, 8, Quality::High, "profile=high preset=p5 tune=hq rc=vbr cq=18", None),
            (Nvenc, Codec::H264, 8, Quality::Medium, "profile=high preset=p5 tune=hq rc=vbr cq=23", None),
            (Nvenc, Codec::H264, 8, Quality::Small, "profile=high preset=p5 tune=hq rc=vbr cq=28", None),
            (Nvenc, Codec::Hevc, 8, Quality::High, "preset=p5 tune=hq rc=vbr cq=18", None),
            (Nvenc, Codec::Hevc, 10, Quality::Medium, "profile=main10 preset=p5 tune=hq rc=vbr cq=23", None),
            (Nvenc, Codec::Hevc, 10, Quality::Small, "profile=main10 preset=p5 tune=hq rc=vbr cq=28", None),
            (Qsv, Codec::H264, 8, Quality::High, "profile=high", Some(18)),
            (Qsv, Codec::H264, 8, Quality::Small, "profile=high", Some(28)),
            (Qsv, Codec::Hevc, 8, Quality::Medium, "", Some(23)),
            (Qsv, Codec::Hevc, 10, Quality::High, "profile=main10", Some(18)),
            (Amf, Codec::H264, 8, Quality::Medium, "profile=high rc=cqp quality=quality qp_i=23 qp_p=23 qp_b=23", None),
            (Amf, Codec::Hevc, 8, Quality::High, "rc=cqp quality=quality qp_i=18 qp_p=18 qp_b=18", None),
            (Amf, Codec::Hevc, 10, Quality::Small, "profile=main10 rc=cqp quality=quality qp_i=28 qp_p=28 qp_b=28", None),
            (VideoToolbox, Codec::H264, 8, Quality::High, "", Some(75 * lambda)),
            (VideoToolbox, Codec::H264, 8, Quality::Medium, "", Some(60 * lambda)),
            (VideoToolbox, Codec::Hevc, 10, Quality::Small, "", Some(45 * lambda)),
            (ProResKs, Codec::ProRes, 10, Quality::High, "profile=standard", None),
            (ProResKs, Codec::ProRes, 10, Quality::Medium, "profile=lt", None),
            (ProResKs, Codec::ProRes, 10, Quality::Small, "profile=proxy", None),
            (ProResKs, Codec::ProRes, 8, Quality::High, "profile=standard", None),
            (Nvenc, Codec::Hevc, 8, Quality::Small, "preset=p5 tune=hq rc=vbr cq=28", None),
        ];
        for (encoder, codec, bits, quality, options, global_quality) in always {
            let what = format!("{encoder} of {} in {bits} bits, {quality:?}", codec.name());
            let recipe = recipe(encoder, &picture(codec, bits, quality), &plain);
            assert_eq!(said(&recipe), options, "{what}");
            assert_eq!(recipe.global_quality, global_quality, "{what}");
            // 2 s of 29.97 frames a second, to the frame above; no rate of bits; no B-frames said.
            assert_eq!(
                (
                    recipe.gop,
                    recipe.bit_rate,
                    recipe.max_bit_rate,
                    recipe.b_frames
                ),
                (60, 0, None, None),
                "{what}"
            );
            assert_eq!(recipe.fixed_quality, encoder == VideoToolbox, "{what}");
            assert_eq!(recipe.frame_threads, encoder == ProResKs, "{what}");
            // And the frames are given in the format they always were.
            let format = match (codec, bits) {
                (Codec::ProRes, _) => Pixel::YUV422P10LE,
                (_, 10) => Pixel::P010LE,
                _ => Pixel::NV12,
            };
            assert_eq!(
                input_format(encoder, &picture(codec, bits, quality), &plain),
                format,
                "{what}"
            );
        }
        // A key frame every 2 s at other rates: 50 at 25, 48 at 23.976, 120 at 59.94.
        for (num, den, gop) in [
            (25, 1, 50),
            (24000, 1001, 48),
            (60000, 1001, 120),
            (1, 2, 1),
        ] {
            let settings = VideoSettings {
                rate: Rate { num, den },
                ..picture(Codec::H264, 8, Quality::High)
            };
            assert_eq!(recipe(Nvenc, &settings, &plain).gop, gop);
        }
    }

    /// What more is asked changes what it names, and nothing else.
    #[test]
    #[allow(clippy::too_many_lines, reason = "each thing asked in turn")]
    fn what_more_is_asked_of_an_encoder_changes_what_it_names_alone() {
        use EncoderPath::{Amf, Nvenc, ProResKs, Qsv, VideoToolbox};
        let h264 = picture(Codec::H264, 8, Quality::Medium);
        let hevc = picture(Codec::Hevc, 10, Quality::Medium);
        let rated = VideoOptions {
            bit_rate: Some(BitRate {
                mean: 8_000_000,
                most: 12_000_000,
            }),
            ..VideoOptions::default()
        };
        // A mean of bits with a most: no quality is said, each encoder in its varying rate.
        for (encoder, options) in [
            (Nvenc, "profile=high preset=p5 tune=hq rc=vbr"),
            (Qsv, "profile=high"),
            (Amf, "profile=high rc=vbr_peak quality=quality"),
            (VideoToolbox, ""),
        ] {
            let recipe = recipe(encoder, &h264, &rated);
            assert_eq!(said(&recipe), options, "{encoder}");
            assert_eq!(
                (recipe.bit_rate, recipe.max_bit_rate, recipe.global_quality),
                (8_000_000, Some(12_000_000), None),
                "{encoder}"
            );
            assert!(!recipe.fixed_quality, "{encoder}");
            assert_eq!(recipe.gop, 60);
        }
        // Key frames, B-frames and a profile: each alone.
        let keyed = VideoOptions {
            key_interval: Some(12),
            ..VideoOptions::default()
        };
        let plain = recipe(Nvenc, &h264, &VideoOptions::default());
        assert_eq!(
            recipe(Nvenc, &h264, &keyed),
            Recipe {
                gop: 12,
                ..plain.clone()
            }
        );
        let between = VideoOptions {
            b_frames: Some(2),
            ..VideoOptions::default()
        };
        assert_eq!(
            recipe(Nvenc, &h264, &between),
            Recipe {
                b_frames: Some(2),
                ..plain.clone()
            }
        );
        let profiled = |profile| VideoOptions {
            profile: Some(profile),
            ..VideoOptions::default()
        };
        let main = recipe(Nvenc, &h264, &profiled(Profile::Main));
        assert_eq!(said(&main), "profile=main preset=p5 tune=hq rc=vbr cq=23");
        let short = VideoOptions {
            key_interval: Some(1),
            ..VideoOptions::default()
        };
        assert_eq!(recipe(Nvenc, &h264, &short).b_frames, Some(0));
        assert!(said(&recipe(
            EncoderPath::MediaFoundation,
            &h264,
            &profiled(Profile::Main)
        ))
        .contains("profile=77"));
        let baseline = recipe(Amf, &h264, &profiled(Profile::Baseline));
        assert!(said(&baseline).starts_with("profile=constrained_baseline rc=cqp"));
        let high = recipe(VideoToolbox, &h264, &profiled(Profile::High));
        assert_eq!(said(&high), "profile=high");
        let ten = recipe(Qsv, &hevc, &profiled(Profile::Main10));
        assert_eq!(
            (said(&ten).as_str(), ten.global_quality),
            ("profile=main10", Some(23))
        );
        // The profiles of ProRes, and alpha.
        let prores = picture(Codec::ProRes, 10, Quality::Small);
        for (profile, name) in ProResProfile::ALL
            .into_iter()
            .zip(["proxy", "lt", "standard", "hq", "4444", "4444xq"])
        {
            let options = VideoOptions {
                prores: Some(profile),
                ..VideoOptions::default()
            };
            assert_eq!(
                said(&recipe(ProResKs, &prores, &options)),
                format!("profile={name}")
            );
            let format = if profile.is_4444() {
                Pixel::YUV444P10LE
            } else {
                Pixel::YUV422P10LE
            };
            assert_eq!(input_format(ProResKs, &prores, &options), format);
        }
        let with_alpha = VideoOptions {
            prores: Some(ProResProfile::P4444Xq),
            alpha: true,
            ..VideoOptions::default()
        };
        assert_eq!(
            said(&recipe(ProResKs, &prores, &with_alpha)),
            "profile=4444xq alpha_bits=16"
        );
        assert_eq!(
            input_format(ProResKs, &prores, &with_alpha),
            Pixel::YUVA444P10LE
        );
        // A timecode is said of the file, not of the encoder.
        let timed = VideoOptions {
            timecode: Some(Timecode {
                hours: 1,
                minutes: 0,
                seconds: 0,
                frames: 0,
                drop_frame: false,
            }),
            ..VideoOptions::default()
        };
        assert_eq!(recipe(Nvenc, &h264, &timed), plain);
        assert_eq!(timed.timecode.unwrap().to_string(), "01:00:00:00");
        let dropped = Timecode {
            hours: 23,
            minutes: 59,
            seconds: 59,
            frames: 29,
            drop_frame: true,
        };
        assert_eq!(dropped.to_string(), "23:59:59;29");
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "each thing asked in turn")]
    fn what_cannot_be_asked_of_a_codec_is_refused_before_anything_is_opened() {
        let mov = Container::Mov;
        let refused = |settings: &VideoSettings, options: VideoOptions| {
            matches!(
                check(settings, mov, &options),
                Err(MediaError::Unsupported(_))
            )
        };
        let h264 = picture(Codec::H264, 8, Quality::High);
        let hevc8 = picture(Codec::Hevc, 8, Quality::High);
        let hevc10 = picture(Codec::Hevc, 10, Quality::High);
        let prores = picture(Codec::ProRes, 10, Quality::High);
        let plain = VideoOptions::default();
        for settings in [&h264, &hevc8, &hevc10, &prores] {
            assert!(!refused(settings, plain));
        }
        let rate = |mean, most| VideoOptions {
            bit_rate: Some(BitRate { mean, most }),
            ..plain
        };
        assert!(!refused(&h264, rate(5_000_000, 5_000_000)));
        assert!(refused(&h264, rate(0, 5_000_000)));
        assert!(refused(&h264, rate(5_000_000, 4_999_999)));
        assert!(refused(&h264, rate(u64::MAX, u64::MAX)));
        let keyed = |frames| VideoOptions {
            key_interval: Some(frames),
            ..plain
        };
        assert!(!refused(&hevc8, keyed(1)) && refused(&hevc8, keyed(0)));
        let between = VideoOptions {
            b_frames: Some(2),
            ..plain
        };
        assert!(!refused(&h264, between));
        // ProRes takes none of the three.
        assert!(refused(&prores, rate(5_000_000, 5_000_000)));
        assert!(refused(&prores, keyed(12)) && refused(&prores, between));
        // A profile is of its codec and its bits.
        let profiled = |profile| VideoOptions {
            profile: Some(profile),
            ..plain
        };
        for (settings, fitting) in [
            (&h264, [true, true, true, false]),
            (&hevc8, [false, true, false, false]),
            (&hevc10, [false, false, false, true]),
            (&prores, [false, false, false, false]),
        ] {
            let every = [
                Profile::Baseline,
                Profile::Main,
                Profile::High,
                Profile::Main10,
            ];
            for (profile, fits) in every.into_iter().zip(fitting) {
                assert_eq!(
                    refused(settings, profiled(profile)),
                    !fits,
                    "{profile:?} of {settings:?}"
                );
            }
        }
        // A timecode is a time of the day, its frame one of the second; frames are dropped at
        // 29.97 and 59.94 alone.
        let timed = |hours, minutes, seconds, frames, drop_frame| VideoOptions {
            timecode: Some(Timecode {
                hours,
                minutes,
                seconds,
                frames,
                drop_frame,
            }),
            ..plain
        };
        assert!(!refused(&h264, timed(23, 59, 59, 29, true)));
        assert!(!refused(&prores, timed(1, 0, 0, 0, false)));
        for wrong in [
            timed(24, 0, 0, 0, false),
            timed(0, 60, 0, 0, false),
            timed(0, 0, 60, 0, false),
            timed(0, 0, 0, 30, false),
        ] {
            assert!(refused(&h264, wrong));
        }
        let pal = VideoSettings {
            rate: Rate { num: 25, den: 1 },
            ..h264
        };
        assert!(!refused(&pal, timed(0, 0, 0, 24, false)));
        assert!(refused(&pal, timed(0, 0, 0, 25, false)));
        assert!(refused(&pal, timed(0, 0, 0, 0, true)));
        // Where frames are dropped, the first two numbers of a minute are not counted, but of
        // every tenth minute: 00:01:00;00 and ;01 are no timecodes, 00:01:00;02 and
        // 00:10:00;00 are.
        for (minutes, seconds, frames, counted) in [
            (1, 0, 0, false),
            (1, 0, 1, false),
            (1, 0, 2, true),
            (1, 1, 0, true),
            (9, 0, 1, false),
            (10, 0, 0, true),
            (20, 0, 1, true),
            (59, 0, 0, false),
            (0, 0, 0, true),
        ] {
            assert_eq!(
                refused(&h264, timed(1, minutes, seconds, frames, true)),
                !counted,
                "01:{minutes:02}:{seconds:02};{frames:02}"
            );
            // Counted without dropping, every number is one.
            assert!(!refused(&h264, timed(1, minutes, seconds, frames, false)));
        }
        // At 59.94 frames a second, the first four.
        let fast = VideoSettings {
            rate: Rate {
                num: 60000,
                den: 1001,
            },
            ..h264
        };
        assert!(refused(&fast, timed(0, 1, 0, 3, true)));
        assert!(!refused(&fast, timed(0, 1, 0, 4, true)));
        assert!(!refused(&fast, timed(0, 30, 0, 3, true)));
        assert!(!refused(&fast, timed(0, 1, 0, 59, true)));
    }

    /// A timecode is counted on frame by frame as a clock of timecode counts: a second of the
    /// frames of the rate, past midnight to nothing again, and, where frames are dropped,
    /// past the numbers that are.
    #[test]
    fn a_timecode_is_counted_on_by_frames_past_the_numbers_that_are_dropped() {
        let at = |hours, minutes, seconds, frames, drop_frame| Timecode {
            hours,
            minutes,
            seconds,
            frames,
            drop_frame,
        };
        let pal = Rate { num: 25, den: 1 };
        assert_eq!(at(0, 0, 0, 24, false).after(1, pal), at(0, 0, 1, 0, false));
        assert_eq!(at(1, 0, 0, 0, false).after(0, pal), at(1, 0, 0, 0, false));
        assert_eq!(
            at(0, 59, 59, 24, false).after(1, pal),
            at(1, 0, 0, 0, false)
        );
        assert_eq!(
            at(23, 59, 59, 24, false).after(1, pal),
            at(0, 0, 0, 0, false)
        );
        assert_eq!(
            at(1, 0, 0, 0, false).after(90_000, pal),
            at(2, 0, 0, 0, false)
        );
        let ntsc = Rate {
            num: 30000,
            den: 1001,
        };
        // Counted without dropping at 29.97, a second has 30 numbers, and none is passed over.
        assert_eq!(
            at(0, 0, 59, 29, false).after(1, ntsc),
            at(0, 1, 0, 0, false)
        );
        // Dropping: 00:00:59;29 is followed by 00:01:00;02, and 00:09:59;29 by 00:10:00;00.
        assert_eq!(at(0, 0, 59, 29, true).after(1, ntsc), at(0, 1, 0, 2, true));
        assert_eq!(at(0, 9, 59, 29, true).after(1, ntsc), at(0, 10, 0, 0, true));
        assert_eq!(at(0, 1, 0, 2, true).after(1, ntsc), at(0, 1, 0, 3, true));
        // An hour of 29.97 is 107892 frames, and a day ends where it began.
        assert_eq!(
            at(0, 0, 0, 0, true).after(107_892, ntsc),
            at(1, 0, 0, 0, true)
        );
        assert_eq!(
            at(1, 0, 0, 0, true).after(24 * 107_892, ntsc),
            at(1, 0, 0, 0, true)
        );
        // Every timecode that it comes to is one of the rate.
        let mut timecode = at(0, 58, 59, 0, true);
        for _ in 0..4000 {
            timecode = timecode.after(1, ntsc);
            assert!(timecode.is_of(ntsc), "{timecode}");
        }
        // At 59.94 four numbers are dropped.
        let fast = Rate {
            num: 60000,
            den: 1001,
        };
        assert_eq!(at(0, 0, 59, 59, true).after(1, fast), at(0, 1, 0, 4, true));
    }

    /// An encoder is known to open by the picture that it opened for and what was asked of it,
    /// and no other: `prores_ks`, which is of the processor, opens for `ProRes` on any machine.
    #[test]
    fn an_encoder_is_found_to_open_by_the_picture_that_is_asked_of_it() {
        let prores = picture(Codec::ProRes, 10, Quality::High);
        let plain = VideoOptions::default();
        assert!(opens(EncoderPath::ProResKs, &prores, &plain));
        assert!(OPENED
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .contains(&Probed::of(EncoderPath::ProResKs, &prores, &plain)));
        assert_eq!(
            encoders_for_picture(&prores, &plain),
            [EncoderPath::ProResKs]
        );
        assert_eq!(encoders_for(Codec::ProRes), [EncoderPath::ProResKs]);
        // Another profile is another probe; an encoder of another codec opens for none.
        let xq = VideoOptions {
            prores: Some(ProResProfile::P4444Xq),
            alpha: true,
            ..plain
        };
        assert_ne!(
            Probed::of(EncoderPath::ProResKs, &prores, &xq),
            Probed::of(EncoderPath::ProResKs, &prores, &plain)
        );
        assert!(opens(EncoderPath::ProResKs, &prores, &xq));
        assert!(!opens(EncoderPath::Nvenc, &prores, &plain));
        // What it cannot be asked, it does not open for, and that is not kept.
        let odd = VideoSettings { width: 0, ..prores };
        assert!(!opens(EncoderPath::ProResKs, &odd, &plain));
        assert_eq!(encoders_for_picture(&odd, &plain), [] as [EncoderPath; 0]);
        forget_encoders(&prores, &plain);
        assert!(!OPENED
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .contains(&Probed::of(EncoderPath::ProResKs, &prores, &plain)));
    }

    /// AV1 is opened by each of its encoders at its own quantizers, further along their scale
    /// than those of H.264 and HEVC: those of the cards as they open the others, AMF by
    /// quantizers of 0 to 255, and SVT-AV1 at its preset 8 by a constant rate factor, its
    /// frames of 4:2:0 with their planes apart.
    #[test]
    #[allow(clippy::too_many_lines, reason = "each encoder in turn")]
    fn av1_is_opened_by_each_of_its_encoders_at_its_own_quantizers() {
        use EncoderPath::{Amf, Nvenc, Qsv, SvtAv1};
        let plain = VideoOptions::default();
        for (encoder, bits, quality, options, global_quality) in [
            (
                Nvenc,
                8,
                Quality::High,
                "preset=p5 tune=hq rc=vbr cq=23",
                None,
            ),
            (
                Nvenc,
                10,
                Quality::Medium,
                "preset=p5 tune=hq rc=vbr cq=29",
                None,
            ),
            (
                Nvenc,
                10,
                Quality::Small,
                "preset=p5 tune=hq rc=vbr cq=35",
                None,
            ),
            (Qsv, 8, Quality::Medium, "", Some(29)),
            (Qsv, 10, Quality::High, "", Some(23)),
            (
                Amf,
                8,
                Quality::High,
                "rc=cqp quality=quality qp_i=92 qp_p=92",
                None,
            ),
            (
                Amf,
                10,
                Quality::Small,
                "rc=cqp quality=quality qp_i=140 qp_p=140",
                None,
            ),
            (SvtAv1, 8, Quality::High, "preset=8 crf=23", None),
            (SvtAv1, 10, Quality::Medium, "preset=8 crf=29", None),
        ] {
            let what = format!("{encoder} of AV1 in {bits} bits, {quality:?}");
            let settings = picture(Codec::Av1, bits, quality);
            let recipe = recipe(encoder, &settings, &plain);
            assert_eq!(said(&recipe), options, "{what}");
            assert_eq!(recipe.global_quality, global_quality, "{what}");
            assert_eq!(
                (
                    recipe.gop,
                    recipe.bit_rate,
                    recipe.max_bit_rate,
                    recipe.b_frames
                ),
                (60, 0, None, None),
                "{what}"
            );
            assert!(!recipe.fixed_quality && !recipe.frame_threads, "{what}");
            let format = match (encoder, bits) {
                (SvtAv1, 10) => Pixel::YUV420P10LE,
                (SvtAv1, _) => Pixel::YUV420P,
                (_, 10) => Pixel::P010LE,
                _ => Pixel::NV12,
            };
            assert_eq!(input_format(encoder, &settings, &plain), format, "{what}");
            assert_eq!(
                EncoderPath::named(encoder.encoder_name(Codec::Av1).unwrap(), Codec::Av1),
                Some(encoder)
            );
        }
        // By a mean of bits with a most: no quantizer is said.
        let rated = VideoOptions {
            bit_rate: Some(BitRate {
                mean: 4_000_000,
                most: 6_000_000,
            }),
            ..plain
        };
        let av1 = picture(Codec::Av1, 8, Quality::Medium);
        for (encoder, options) in [
            (Nvenc, "preset=p5 tune=hq rc=vbr"),
            (Qsv, ""),
            (Amf, "rc=vbr_peak quality=quality"),
            (SvtAv1, "preset=8"),
        ] {
            let recipe = recipe(encoder, &av1, &rated);
            assert_eq!(said(&recipe), options, "{encoder}");
            // SVT-AV1 takes a most with a constant rate factor alone: its mean is aimed at.
            let most = (encoder != SvtAv1).then_some(6_000_000);
            assert_eq!(
                (recipe.bit_rate, recipe.max_bit_rate, recipe.global_quality),
                (4_000_000, most, None),
                "{encoder}"
            );
        }
        // In MP4 alone, in 8 or 10 bits, with no profile to name; its B-frames are those of
        // NVENC and Quick Sync.
        let refused = |settings: &VideoSettings, container, options: VideoOptions| {
            matches!(
                check(settings, container, &options),
                Err(MediaError::Unsupported(_))
            )
        };
        assert!(!refused(&av1, Container::Mp4, plain));
        assert!(refused(&av1, Container::Mov, plain));
        let twelve = VideoSettings { bits: 12, ..av1 };
        assert!(refused(&twelve, Container::Mp4, plain));
        for profile in [Profile::Main, Profile::Main10, Profile::High] {
            let profiled = VideoOptions {
                profile: Some(profile),
                ..plain
            };
            assert!(refused(&av1, Container::Mp4, profiled), "{profile:?}");
        }
        for (encoder, has) in [(Nvenc, true), (Qsv, true), (Amf, false), (SvtAv1, false)] {
            assert_eq!(encoder.has_b_frames(Codec::Av1), has, "{encoder}");
        }
        assert_eq!(EncoderPath::SvtAv1.encoder_name(Codec::Hevc), None);
        assert!(EncoderPath::of(Codec::Av1).contains(&SvtAv1));
    }

    /// `DNxHR` is opened in the profile asked for, or in that of its quality, on the processor,
    /// its frames of 4:2:2 in the 8 or 10 bits of its profile or of 4:4:4 in 10; in `QuickTime`
    /// or MXF and not in MP4, of 256 × 120 at the least, in MXF at a rate that MXF takes, and
    /// with no rate of bits, key frames or B-frames to set.
    #[test]
    #[allow(clippy::too_many_lines, reason = "each profile, then each refusal")]
    fn dnxhr_is_opened_in_its_profile_and_refused_what_it_cannot_be() {
        use EncoderPath::Dnx;
        let plain = VideoOptions::default();
        for (profile, name, format, bits, cid) in [
            (DnxProfile::Lb, "dnxhr_lb", Pixel::YUV422P, 8, 1274),
            (DnxProfile::Sq, "dnxhr_sq", Pixel::YUV422P, 8, 1273),
            (DnxProfile::Hq, "dnxhr_hq", Pixel::YUV422P, 8, 1272),
            (DnxProfile::Hqx, "dnxhr_hqx", Pixel::YUV422P10LE, 10, 1271),
            (DnxProfile::P444, "dnxhr_444", Pixel::YUV444P10LE, 10, 1270),
        ] {
            let options = VideoOptions {
                dnx: Some(profile),
                ..plain
            };
            // Whatever its bits and its quality say.
            let settings = picture(Codec::DnxHr, 8, Quality::Small);
            let recipe = recipe(Dnx, &settings, &options);
            assert_eq!(said(&recipe), format!("profile={name}"));
            assert!(recipe.frame_threads && recipe.global_quality.is_none());
            assert_eq!(
                (recipe.bit_rate, recipe.max_bit_rate, recipe.b_frames),
                (0, None, None)
            );
            assert_eq!(input_format(Dnx, &settings, &options), format);
            assert_eq!(
                (profile.name(), profile.bits(), profile.cid()),
                (name, bits, cid)
            );
            assert_eq!(profile.is_444(), profile == DnxProfile::P444);
        }
        // Without a profile, that of the quality: HQ, SQ, LB.
        for (quality, name) in [
            (Quality::High, "dnxhr_hq"),
            (Quality::Medium, "dnxhr_sq"),
            (Quality::Small, "dnxhr_lb"),
        ] {
            let settings = picture(Codec::DnxHr, 10, quality);
            let opened = recipe(Dnx, &settings, &plain);
            assert_eq!(said(&opened), format!("profile={name}"));
        }
        assert_eq!(EncoderPath::of(Codec::DnxHr), [Dnx]);
        assert_eq!(EncoderPath::named("dnxhd", Codec::DnxHr), Some(Dnx));
        assert_eq!(Dnx.encoder_name(Codec::ProRes), None);
        assert!(!Dnx.has_b_frames(Codec::DnxHr) && !Dnx.is_fallback());
        // In QuickTime and MXF, not in MP4; MXF holds no other picture.
        let refused = |settings: &VideoSettings, container, options: VideoOptions| {
            matches!(
                check(settings, container, &options),
                Err(MediaError::Unsupported(_))
            )
        };
        let dnx = picture(Codec::DnxHr, 10, Quality::High);
        assert!(!refused(&dnx, Container::Mov, plain));
        assert!(!refused(&dnx, Container::Mxf, plain));
        assert!(refused(&dnx, Container::Mp4, plain));
        for codec in [Codec::H264, Codec::Hevc, Codec::ProRes] {
            let other = picture(codec, 8, Quality::High);
            assert!(refused(&other, Container::Mxf, plain), "{codec:?}");
        }
        // 256 × 120 at the least.
        for (width, height, taken) in [(256, 120, true), (254, 120, false), (256, 118, false)] {
            let small = VideoSettings {
                width,
                height,
                ..dnx
            };
            assert_eq!(
                !refused(&small, Container::Mov, plain),
                taken,
                "{width} × {height}"
            );
        }
        // MXF at the rates of its content packages, QuickTime at any.
        let slow = VideoSettings {
            rate: Rate { num: 15, den: 1 },
            ..dnx
        };
        assert!(refused(&slow, Container::Mxf, plain));
        assert!(!refused(&slow, Container::Mov, plain));
        for (num, den, held) in [
            (24, 1, true),
            (24000, 1001, true),
            (25, 1, true),
            (50, 2, true),
            (30000, 1001, true),
            (60, 1, true),
            (75, 1, true),
            (120_000, 1001, true),
            (15, 1, false),
            (25000, 1001, false),
            (75000, 1001, false),
            (144, 1, false),
            (0, 1, false),
            (25, 0, false),
        ] {
            assert_eq!(mxf_takes(Rate { num, den }), held, "{num}/{den}");
        }
        // It takes no rate of bits, key frames, B-frames, profile of another codec or alpha;
        // and its profile is of no other codec.
        for options in [
            VideoOptions {
                bit_rate: Some(BitRate {
                    mean: 5_000_000,
                    most: 5_000_000,
                }),
                ..plain
            },
            VideoOptions {
                key_interval: Some(12),
                ..plain
            },
            VideoOptions {
                b_frames: Some(0),
                ..plain
            },
            VideoOptions {
                profile: Some(Profile::High),
                ..plain
            },
            VideoOptions {
                prores: Some(ProResProfile::Hq),
                ..plain
            },
            VideoOptions {
                alpha: true,
                ..plain
            },
        ] {
            assert!(refused(&dnx, Container::Mov, options), "{options:?}");
        }
        let of_dnx = VideoOptions {
            dnx: Some(DnxProfile::Hqx),
            ..plain
        };
        assert!(!refused(&dnx, Container::Mov, of_dnx));
        let prores = picture(Codec::ProRes, 10, Quality::High);
        assert!(refused(&prores, Container::Mov, of_dnx));
        // The sound of MXF is PCM of 24 bits at 48 kHz, and no other.
        let sound = |codec, rate| AudioSettings {
            rate,
            codec,
            ..AudioSettings::default()
        };
        assert!(check_audio(&sound(AudioCodec::PcmS24, 48_000), Container::Mxf).is_ok());
        for (codec, rate) in [
            (AudioCodec::PcmS24, 44_100),
            (AudioCodec::PcmF32, 48_000),
            (AudioCodec::Aac { bitrate: 192_000 }, 48_000),
        ] {
            assert!(
                check_audio(&sound(codec, rate), Container::Mxf).is_err(),
                "{codec:?} at {rate}"
            );
        }
    }

    /// Each codec of sound is held by its own containers and by no other, by the names that
    /// libav has for the codec and for its encoder, with its most channels and its rates.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "each codec, then its rates and its files"
    )]
    fn the_sound_of_a_file_is_held_by_the_containers_that_take_its_codec() {
        use Container::{Flac, M4a, Mov, Mp3, Mp4, Mxf, Opus, Wav};
        let every = [Mp4, Mov, Mxf, Wav, M4a, Flac, Mp3, Opus];
        let rated = 192_000;
        for (codec, name, encoder, most, held) in [
            (
                AudioCodec::Aac { bitrate: rated },
                "aac",
                "aac",
                8,
                &[Mp4, Mov, M4a][..],
            ),
            (
                AudioCodec::PcmS24,
                "pcm_s24le",
                "pcm_s24le",
                24,
                &[Mov, Mxf, Wav][..],
            ),
            (
                AudioCodec::PcmF32,
                "pcm_f32le",
                "pcm_f32le",
                24,
                &[Mov, Wav][..],
            ),
            (AudioCodec::Flac, "flac", "flac", 8, &[Mp4, Flac][..]),
            (
                AudioCodec::Mp3 { bitrate: rated },
                "mp3",
                "libmp3lame",
                2,
                &[Mp4, Mov, Mp3][..],
            ),
            (
                AudioCodec::Opus { bitrate: rated },
                "opus",
                "libopus",
                2,
                &[Mp4, Opus][..],
            ),
        ] {
            assert_eq!(
                (codec.name(), codec.encoder_name(), codec.most_channels()),
                (name, encoder, most)
            );
            let lossy = !matches!(
                codec,
                AudioCodec::PcmS24 | AudioCodec::PcmF32 | AudioCodec::Flac
            );
            assert_eq!(codec.bit_rate(), lossy.then_some(rated), "{name}");
            let settings = AudioSettings {
                codec,
                ..AudioSettings::default()
            };
            for container in every {
                assert_eq!(
                    check_audio(&settings, container).is_ok(),
                    held.contains(&container),
                    "{name} in {container:?}"
                );
                assert_eq!(container.holds(codec), held.contains(&container));
            }
            // Its most channels, and no more.
            let full = AudioSettings {
                channels: most,
                ..settings
            };
            let over = AudioSettings {
                channels: most + 1,
                ..settings
            };
            assert!(check_audio(&full, held[0]).is_ok(), "{name}");
            assert!(check_audio(&over, held[0]).is_err(), "{name}");
        }
        // MP3 and Opus at their own rates alone; the others at any.
        let at = |codec, rate| AudioSettings {
            rate,
            codec,
            ..AudioSettings::default()
        };
        let mp3 = AudioCodec::Mp3 { bitrate: rated };
        let opus = AudioCodec::Opus { bitrate: rated };
        for (codec, rate, taken) in [
            (mp3, 44_100, true),
            (mp3, 32_000, true),
            (mp3, 22_050, false),
            (mp3, 96_000, false),
            (opus, 48_000, true),
            (opus, 24_000, true),
            (opus, 44_100, false),
            (AudioCodec::Flac, 88_200, true),
            (AudioCodec::Flac, 37_800, true),
        ] {
            assert_eq!(
                check_audio(&at(codec, rate), Mp4).is_ok(),
                taken,
                "{codec:?} at {rate}"
            );
        }
        // The containers by their extensions, and those of sound alone hold no picture.
        for (leaf, container, pictured) in [
            ("a.flac", Flac, false),
            ("a.MP3", Mp3, false),
            ("a.opus.part", Opus, false),
            ("a.m4a", M4a, false),
            ("a.mxf", Mxf, true),
        ] {
            assert_eq!(Container::of(Path::new(leaf)).unwrap(), container);
            assert_eq!(container.pictured(), pictured, "{leaf}");
        }
        assert!(Container::of(Path::new("a.ogg")).is_err());
        // A film holds one track of sound without a name, or none, where no tracks are named.
        assert_eq!(Tracks::of(None), Tracks::default());
        let one = Tracks::of(Some(AudioSettings::default()));
        assert_eq!(
            one.sounds,
            [SoundTrack {
                settings: AudioSettings::default(),
                title: None
            }]
        );
        assert_eq!(one.subtitles, [] as [subtitle::TextTrack; 0]);
    }

    /// Media Foundation is what writes H.264 and HEVC after the encoders of the card, on
    /// Windows: by a quality of its own scale, told High of H.264 by its number, its HEVC by a
    /// transform of the hardware; and it is known to be a fallback.
    #[test]
    fn media_foundation_is_tried_after_the_cards_and_opened_by_its_own_scale() {
        use EncoderPath::MediaFoundation;
        let plain = VideoOptions::default();
        for (codec, quality, options) in [
            (
                Codec::H264,
                Quality::High,
                "profile=100 rate_control=quality quality=80",
            ),
            (
                Codec::H264,
                Quality::Medium,
                "profile=100 rate_control=quality quality=65",
            ),
            (
                Codec::H264,
                Quality::Small,
                "profile=100 rate_control=quality quality=50",
            ),
            (
                Codec::Hevc,
                Quality::High,
                "rate_control=quality quality=80 hw_encoding=1",
            ),
        ] {
            let settings = picture(codec, 8, quality);
            let recipe = recipe(MediaFoundation, &settings, &plain);
            assert_eq!(said(&recipe), options, "{codec:?} {quality:?}");
            assert_eq!(
                (recipe.gop, recipe.max_bit_rate, recipe.b_frames),
                (60, None, None)
            );
            // A mean of bits that fits 1080p at 29.97 beside the quality: 15, 10 or 6
            // hundredths of a bit a pixel.
            let mean = match quality {
                Quality::High => 9_321_878,
                Quality::Medium => 6_214_585,
                Quality::Small => 3_728_751,
            };
            assert_eq!(recipe.bit_rate, mean, "{codec:?} {quality:?}");
            assert_eq!(recipe.global_quality, None);
            assert_eq!(
                input_format(MediaFoundation, &settings, &plain),
                Pixel::NV12
            );
        }
        // Constrained VBR must preserve the requested H.264 Main profile (77).
        let asked = VideoOptions {
            bit_rate: Some(BitRate {
                mean: 4_000_000,
                most: 6_000_000,
            }),
            profile: Some(Profile::Main),
            ..plain
        };
        let h264 = picture(Codec::H264, 8, Quality::High);
        let rated = recipe(MediaFoundation, &h264, &asked);
        assert_eq!(said(&rated), "profile=77 rate_control=pc_vbr");
        assert_eq!(
            (rated.bit_rate, rated.max_bit_rate),
            (4_000_000, Some(6_000_000))
        );
        // It is the fallback of Windows, as VideoToolbox allowed the processor is that of
        // macOS, and no other is; it has no B-frames, and no AV1 or ProRes.
        for encoder in EncoderPath::ALL {
            assert_eq!(
                encoder.is_fallback(),
                matches!(encoder, MediaFoundation | EncoderPath::VideoToolboxSoftware),
                "{encoder}"
            );
        }
        assert!(!MediaFoundation.has_b_frames(Codec::H264));
        assert_eq!(MediaFoundation.encoder_name(Codec::H264), Some("h264_mf"));
        assert_eq!(MediaFoundation.encoder_name(Codec::Hevc), Some("hevc_mf"));
        assert_eq!(MediaFoundation.encoder_name(Codec::Av1), None);
        assert_eq!(
            EncoderPath::named("hevc_mf", Codec::Hevc),
            Some(MediaFoundation)
        );
        // After the encoders of the card, on Windows; nowhere else.
        for codec in [Codec::H264, Codec::Hevc] {
            let tried = EncoderPath::of(codec);
            assert_eq!(
                tried.last() == Some(&MediaFoundation),
                cfg!(windows),
                "{tried:?}"
            );
        }
        assert!(!EncoderPath::of(Codec::Av1).contains(&MediaFoundation));
    }

    /// VideoToolbox allowed the processor is what writes H.264 and HEVC after the graphics, on
    /// macOS: by the name of libav of the graphics, told so, and as the graphics is but that
    /// Apple's H.264 on the processor, which has no constant quality, is told a mean of bits
    /// that fits the picture, as Media Foundation is.
    #[test]
    fn videotoolbox_allowed_the_processor_is_tried_after_the_graphics_on_macos() {
        use EncoderPath::{VideoToolbox, VideoToolboxSoftware};
        let plain = VideoOptions::default();
        let lambda = ff::ffi::FF_QP2LAMBDA;
        for (codec, bits, quality, mean, global_quality) in [
            (Codec::H264, 8, Quality::High, 9_321_878, None),
            (Codec::H264, 8, Quality::Medium, 6_214_585, None),
            (Codec::H264, 8, Quality::Small, 3_728_751, None),
            (Codec::Hevc, 8, Quality::High, 0, Some(75 * lambda)),
            (Codec::Hevc, 10, Quality::Small, 0, Some(45 * lambda)),
        ] {
            let what = format!("{} in {bits} bits, {quality:?}", codec.name());
            let settings = picture(codec, bits, quality);
            let recipe = recipe(VideoToolboxSoftware, &settings, &plain);
            assert_eq!(said(&recipe), "allow_sw=1", "{what}");
            assert_eq!(
                (recipe.bit_rate, recipe.global_quality, recipe.fixed_quality),
                (mean, global_quality, global_quality.is_some()),
                "{what}"
            );
            assert_eq!(
                (recipe.gop, recipe.max_bit_rate, recipe.b_frames),
                (60, None, None),
                "{what}"
            );
            assert_eq!(
                input_format(VideoToolboxSoftware, &settings, &plain),
                input_format(VideoToolbox, &settings, &plain),
                "{what}"
            );
        }
        // A mean of bits with a most, and a profile, as the graphics is told them.
        let asked = VideoOptions {
            bit_rate: Some(BitRate {
                mean: 4_000_000,
                most: 6_000_000,
            }),
            profile: Some(Profile::Main),
            ..plain
        };
        let h264 = picture(Codec::H264, 8, Quality::High);
        let rated = recipe(VideoToolboxSoftware, &h264, &asked);
        assert_eq!(said(&rated), "profile=main allow_sw=1");
        assert_eq!(
            (rated.bit_rate, rated.max_bit_rate, rated.global_quality),
            (4_000_000, Some(6_000_000), None)
        );
        // It has the B-frames of the graphics, and its libav leaves out what it does.
        assert!(VideoToolboxSoftware.has_b_frames(Codec::H264));
        assert!(VideoToolboxSoftware.has_b_frames(Codec::Hevc));
        let two = VideoOptions {
            b_frames: Some(2),
            ..plain
        };
        assert_eq!(decode_lead(VideoToolboxSoftware, Codec::H264, &two), 1);
        let light = ContentLight {
            max_cll: 1000,
            max_fall: 400,
        };
        let tags = ColorTags {
            light: Some(light),
            ..ColorTags::default()
        };
        assert_eq!(
            hdr10_messages(VideoToolboxSoftware, Codec::Hevc, &tags),
            hdr10_messages(VideoToolbox, Codec::Hevc, &tags)
        );
        // By the name of libav of the graphics, which names the graphics alone.
        for (codec, name) in [
            (Codec::H264, "h264_videotoolbox"),
            (Codec::Hevc, "hevc_videotoolbox"),
        ] {
            assert_eq!(VideoToolboxSoftware.encoder_name(codec), Some(name));
            assert_eq!(EncoderPath::named(name, codec), Some(VideoToolbox));
        }
        assert_eq!(VideoToolboxSoftware.encoder_name(Codec::ProRes), None);
        // After the graphics, on macOS; nowhere else.
        for codec in [Codec::H264, Codec::Hevc] {
            let tried = EncoderPath::of(codec);
            if cfg!(target_os = "macos") {
                assert_eq!(tried, [VideoToolbox, VideoToolboxSoftware]);
            } else {
                assert!(!tried.contains(&VideoToolboxSoftware), "{tried:?}");
            }
        }
        assert!(!EncoderPath::of(Codec::Av1).contains(&VideoToolboxSoftware));
    }

    /// B-frames are of H.264 and HEVC, of the encoders that have them: AMF has none of HEVC,
    /// and that is known without opening it.
    #[test]
    fn an_encoder_without_b_frames_is_known_before_it_is_opened() {
        use EncoderPath::{Amf, Nvenc, ProResKs, Qsv, VideoToolbox};
        for (encoder, codec, has) in [
            (Nvenc, Codec::H264, true),
            (Nvenc, Codec::Hevc, true),
            (Qsv, Codec::H264, true),
            (Qsv, Codec::Hevc, true),
            (Amf, Codec::H264, true),
            (Amf, Codec::Hevc, false),
            (VideoToolbox, Codec::Hevc, true),
            (ProResKs, Codec::ProRes, false),
        ] {
            assert_eq!(encoder.has_b_frames(codec), has, "{encoder} of {codec:?}");
        }
        let hevc = picture(Codec::Hevc, 8, Quality::Medium);
        let plain = VideoOptions::default();
        let two = VideoOptions {
            b_frames: Some(2),
            ..plain
        };
        // None asked for, or none allowed: nothing is lacking, and nothing is opened.
        assert_eq!(lacks_b_frames(&[Amf], &hevc, &plain), None);
        let none = VideoOptions {
            b_frames: Some(0),
            ..plain
        };
        assert_eq!(lacks_b_frames(&[Amf], &hevc, &none), None);
        // An encoder of another codec is not one that would write the picture.
        assert_eq!(lacks_b_frames(&[ProResKs], &hevc, &two), None);
        assert_eq!(EncoderPath::of(Codec::ProRes), [ProResKs]);
    }

    #[test]
    fn videotoolbox_is_given_what_its_encoder_of_libav_leaves_out() {
        use EncoderPath::{Nvenc, VideoToolbox};
        // The mastering display of P3 at 1000 nits as the SEI of HEVC says it: green, blue, red
        // and white in 50000ths, then the most and the least luminance in 10000ths of a nit.
        let mastering = Mastering {
            primaries: [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06]],
            white: [0.3127, 0.329],
            min_nits: 0.0001,
            max_nits: 1000.0,
        };
        let mut wanted = Vec::new();
        for step in [
            13_250u16, 34_500, 7_500, 3_000, 34_000, 16_000, 15_635, 16_450,
        ] {
            wanted.extend_from_slice(&step.to_be_bytes());
        }
        wanted.extend_from_slice(&10_000_000u32.to_be_bytes());
        wanted.extend_from_slice(&1u32.to_be_bytes());
        assert_eq!(mastering_sei_of(&mastering), wanted);
        let light = ContentLight {
            max_cll: 812,
            max_fall: 123,
        };
        assert_eq!(light_sei_of(light), [0x03, 0x2C, 0x00, 0x7B]);
        // What lies beyond a field is held to it.
        let wild = Mastering {
            primaries: [[2.0, -1.0]; 3],
            white: [0.3127, 0.329],
            min_nits: -1.0,
            max_nits: 1e12,
        };
        let said = mastering_sei_of(&wild);
        assert_eq!(said[..4], [0xC3, 0x50, 0, 0]);
        assert_eq!(said[16..20], u32::MAX.to_be_bytes());
        assert_eq!(said[20..], [0, 0, 0, 0]);
        // Of HEVC by VideoToolbox alone, whose encoder of libav writes neither.
        let tags = ColorTags {
            primaries: 9,
            transfer: 16,
            matrix: 9,
            full_range: false,
            mastering: Some(mastering),
            light: Some(light),
        };
        assert_eq!(
            hdr10_messages(VideoToolbox, Codec::Hevc, &tags),
            [
                (hevc_sei::MASTERING_DISPLAY, wanted),
                (hevc_sei::CONTENT_LIGHT, light_sei_of(light))
            ]
        );
        assert_eq!(hdr10_messages(Nvenc, Codec::Hevc, &tags), []);
        assert_eq!(hdr10_messages(VideoToolbox, Codec::H264, &tags), []);
        let untagged = ColorTags::default();
        assert_eq!(hdr10_messages(VideoToolbox, Codec::Hevc, &untagged), []);
        // Its B-frames of H.264 are decoded a frame earlier than libav says; nothing else is.
        let plain = VideoOptions::default();
        let two = VideoOptions {
            b_frames: Some(2),
            ..plain
        };
        let none = VideoOptions {
            b_frames: Some(0),
            ..plain
        };
        assert_eq!(decode_lead(VideoToolbox, Codec::H264, &two), 1);
        assert_eq!(decode_lead(VideoToolbox, Codec::Hevc, &two), 0);
        assert_eq!(decode_lead(Nvenc, Codec::H264, &two), 0);
        assert_eq!(decode_lead(VideoToolbox, Codec::H264, &plain), 0);
        assert_eq!(decode_lead(VideoToolbox, Codec::H264, &none), 0);
    }
}
