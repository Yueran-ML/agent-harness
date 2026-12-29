//! Frames and sound of media for models (video spec §9, D35): what the video jobs give the
//! models of pictures and of sound, read on the thread of the job, never on those of the
//! monitors.
//!
//! # Pictures
//!
//! [`Frames`] reads the pictures of one media as the window tracker reads them
//! (`session/tracker.rs`): by libav on the processor, of its proxy where it has a usable one that
//! covers the size asked (unless the original is asked for), or of camera raw by the source that
//! reads its file ([`crate::raw_frames`]), developed with the settings of the media and the
//! project; each made a small picture of 8 bits of the size asked as it is stored
//! (`Converter::rgba_scaled`), then put upright: mirrored left to right where the facts of its
//! media say `mirror` (the decoder told so, `VideoDecoder::set_mirrored`, as the readers of
//! playback are), then turned by their rotation (video spec §2). What it gives is display R'G'B'
//! from 0 to 1, in shares of the upright picture.
//!
//! Where it is asked to manage the pictures and the input space of the media is log or wider
//! than Rec.709, each picture is passed, after it is made small and before it is turned, from
//! that space to `Gamma 2.4 Encoded Rec.709` by the processor of `OpenColorIO` (the reference
//! that the card is held to; no job takes the card for its frames), made once for the reader,
//! and held to 0..1. The input space is the one that colour management gives the media where the
//! project is managed (`color_management::media_input`: the space set by hand, else what the
//! file says, else the project's default), else the one that the facts of its file say
//! (`color::input_space`). Every other media (Rec.709, sRGB, Bypass, camera raw, or a project
//! not managed and a file that says nothing) is taken as it is, whatever is asked.
//!
//! [`Frames::native`] gives the picture as its file holds it, never a proxy's, for the models
//! that make pictures (Speed Warp, `UltraNR`, Super Scale), and [`coded`] its R'G'B'A from 0 to 1
//! in its own coding, at its size, not upright.
//!
//! # Sound
//!
//! [`Sound`] reads the sound of one media with its channels mixed to as many as asked and made
//! the rate asked by the media crate (`AudioDecoder::open` with that format, whose resampler is
//! libav's), through the reader of the mixer (`play/mix/reader.rs`): counted in media time as
//! the mixer counts it, from the first picture of media that has one, else from its first sample,
//! silence before and after the media. [`resample`] makes samples that are in memory another
//! rate, by the windowed sinc of the sound of an export (`clavilux_audio::deliver::Rerate`): the
//! server has no libav of its own.

#![allow(
    dead_code,
    reason = "the kinds of video AI of the next waves read the frames and the sound of media \
              through it; in this wave only its tests do"
)]

use std::collections::VecDeque;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use clavilux_audio::deliver::Rerate;
use clavilux_compose::ocio::{self, catalogue, Processor};
use clavilux_compose::{yuv, YuvCoding};
use clavilux_media::photo::{float_of_half, Orientation};
use clavilux_media::{
    Converter, Hardware, MediaError, NativePicture, PictureFormat, Rgba, VideoDecoder,
};
use clavilux_model::color::CAMERA_RAW_CODECS;
use clavilux_model::color_management::{self, MediaInput};
use clavilux_model::{Basis, Gamma, Gamut, InputSpace, Media, Project, Rate, Time, VideoFacts};
use clavilux_pixels::Plane;
use serde_json::json;

use crate::log::log;
use crate::play::mix::reader::{Layout, Reader as SoundReader};
use crate::proxy;
use crate::raw_frames::{self, RawFrames};
use crate::rpc::Fault;
use crate::session::cannot_read;

/// The colour space that managed pictures are passed to (in the config of the engine,
/// `Config::clavilux`): what the models take.
pub const DISPLAY: &str = "Gamma 2.4 Encoded Rec.709";

/// How many of the last pictures given a reader keeps, to give again without reading.
const KEPT: usize = 3;

/// An opaque black pixel of R'G'B'A.
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// What pictures of media a model is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FramesWant {
    /// The long side of the pictures given, at most (never larger than the media's).
    pub long_side: u32,
    /// Read the original even where a proxy is there (models that make pictures, and every
    /// result kept by source frame of the original where the proxy would not do: masks, depth).
    pub original: bool,
    /// Pass log and wide-gamut media from their input space to `Gamma 2.4 Encoded Rec.709`
    /// first, on the processor.
    pub managed: bool,
}

/// What reads the pictures of a file: libav (of the media, or of its proxy), or the source of
/// camera raw that reads it.
enum Reader {
    Libav(Box<VideoDecoder>, Converter),
    Raw(RawFrames),
}

impl Reader {
    /// The file at `path` read by libav on the processor, its frames numbered at `rate` where
    /// one is given (a proxy is numbered as its media), its pictures marked mirrored where
    /// `mirror` is.
    fn libav(path: &Path, rate: Option<Rate>, mirror: bool) -> Result<Reader, MediaError> {
        let mut decoder = match rate {
            Some(rate) => VideoDecoder::open_at_rate(path, Hardware::Off, rate)?,
            None => VideoDecoder::open(path, Hardware::Off)?,
        };
        decoder.set_mirrored(mirror);
        Ok(Reader::Libav(Box::new(decoder), Converter::new()))
    }

    /// The picture of source frame `frame` as a small picture of 8 bits of `size`, as it is
    /// stored (not turned); none where it cannot be read.
    fn rgba(&mut self, frame: i64, size: (u32, u32)) -> Option<Rgba> {
        match self {
            Reader::Libav(video, converter) => {
                let decoded = video.decoded_at(frame).ok()?;
                converter.rgba_scaled(&decoded, size.0, size.1).ok()
            }
            Reader::Raw(frames) => frames.rgba(frame, size.0, size.1).ok(),
        }
    }

    /// The picture of source frame `frame` as its file holds it; none where it cannot be read.
    fn native(&mut self, frame: i64) -> Option<NativePicture> {
        match self {
            Reader::Libav(video, converter) => {
                let decoded = video.decoded_at(frame).ok()?;
                converter.native(&decoded).ok()
            }
            Reader::Raw(frames) => frames.picture(frame).ok(),
        }
    }
}

/// Pictures of media for a model.
pub struct Frames {
    /// The media, with the settings of its camera raw in force put in its place
    /// (`raw_frames::media_in_force`), as a reader without the project develops it.
    media: Media,
    /// What reads the pictures that [`Frames::picture`] gives.
    reader: Reader,
    /// Whether `reader` reads the proxy of the media.
    proxy: bool,
    /// What reads the original where `reader` does not read it as its file holds it (it reads
    /// the proxy, or camera raw at a tier below the whole size); opened at its first use.
    original: Option<Reader>,
    /// The size of the pictures as they are stored, before they are turned upright.
    decoded: (u32, u32),
    /// The size of the pictures given, upright.
    size: (u32, u32),
    /// How they are put upright: mirrored, then turned.
    orientation: Orientation,
    /// From the input space of the media to [`DISPLAY`], where its pictures are managed.
    processor: Option<Processor>,
    /// How many frames the media has.
    count: i64,
    rate: Rate,
    /// The last pictures given, by source frame, the latest last.
    kept: VecDeque<(i64, Plane<[f32; 3]>)>,
}

impl fmt::Debug for Frames {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Frames")
            .field("media", &self.media.id)
            .field("proxy", &self.proxy)
            .field("size", &self.size)
            .field("managed", &self.processor.is_some())
            .field("frames", &self.count)
            .finish_non_exhaustive()
    }
}

impl Frames {
    /// The pictures of `media` of `project`, as `want` says. This blocks while the file is
    /// opened and its first frame decoded.
    ///
    /// # Errors
    /// The media has no picture (`-32002`, `no_video`), the long side asked is 0 (`-32602`), or
    /// its file cannot be opened (`-32002`, with the reason of the media crate).
    pub fn open(project: &Project, media: &Media, want: FramesWant) -> Result<Frames, Fault> {
        let video = media
            .facts
            .video
            .as_ref()
            .ok_or_else(|| cannot_read(&media.path, "no_video", "the media has no picture"))?;
        if want.long_side == 0 {
            return Err(Fault::params(
                "the pictures given to a model are at least one pixel on their long side",
            ));
        }
        let orientation = Orientation::turned(video.rotation, video.mirror);
        let size = fitted(
            orientation.shown_size((video.width, video.height)),
            want.long_side,
        );
        let decoded = if video.rotation % 180 == 0 {
            size
        } else {
            (size.1, size.0)
        };
        let in_force = raw_frames::media_in_force(project, media, "");
        let unread =
            |error: MediaError| cannot_read(&media.path, error.reason(), &error.to_string());
        let proxied = if want.original {
            None
        } else {
            proxy_reader(project, media, video, size)
        };
        let (reader, proxy) = if let Some(reader) = proxied {
            (reader, true)
        } else if let Some(raw) = RawFrames::of_media(None, &in_force, "", Some(decoded), false) {
            (Reader::Raw(raw.map_err(unread)?), false)
        } else {
            let path = Path::new(&media.path);
            let reader = Reader::libav(path, None, video.mirror).map_err(unread)?;
            (reader, false)
        };
        let processor = if want.managed {
            processor_of(project, media)
        } else {
            None
        };
        Ok(Frames {
            count: frames_of(&in_force),
            rate: video.rate,
            media: in_force,
            reader,
            proxy,
            original: None,
            decoded,
            size,
            orientation,
            processor,
            kept: VecDeque::new(),
        })
    }

    /// The picture of source frame `frame`, upright, display R'G'B' from 0 to 1, of
    /// [`Frames::size`]; none past the end or where it cannot be read. Frames read one after
    /// another are read on; a frame that the proxy cannot give is read of the original.
    pub fn picture(&mut self, frame: i64) -> Option<Plane<[f32; 3]>> {
        if !(0..self.count).contains(&frame) {
            return None;
        }
        if let Some((_, kept)) = self.kept.iter().find(|(at, _)| *at == frame) {
            return Some(kept.clone());
        }
        let decoded = self.decoded;
        let rgba = match self.reader.rgba(frame, decoded) {
            Some(rgba) => rgba,
            None if self.proxy => self.original_reader()?.rgba(frame, decoded)?,
            None => return None,
        };
        let mut pixels: Vec<[f32; 3]> = rgba
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| [unit(pixel[0]), unit(pixel[1]), unit(pixel[2])])
            .collect();
        if let Some(processor) = &self.processor {
            if let Err(error) = processor.apply(&mut pixels) {
                log(
                    "video_frames_unmanaged",
                    &json!({
                        "media": self.media.id,
                        "frame": frame,
                        "message": error.to_string(),
                    }),
                );
                return None;
            }
            for pixel in &mut pixels {
                *pixel = pixel.map(clamped);
            }
        }
        let picture = upright(pixels, (rgba.width, rgba.height), self.orientation);
        if self.kept.len() == KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back((frame, picture.clone()));
        Some(picture)
    }

    /// The picture of source frame `frame` as its file holds it (never a proxy's), at its size,
    /// not upright (marked mirrored where its media is): for the models that make pictures
    /// (video spec §10). None past the end or where it cannot be read.
    pub fn native(&mut self, frame: i64) -> Option<Arc<NativePicture>> {
        if !(0..self.count).contains(&frame) {
            return None;
        }
        self.original_reader()?.native(frame).map(Arc::new)
    }

    /// The size of what [`Frames::picture`] gives: its width and height, upright.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// How many frames the media has: 1 of a still.
    #[must_use]
    pub fn frames(&self) -> i64 {
        self.count
    }

    /// The rate of the frames of the media.
    #[must_use]
    pub fn rate(&self) -> Rate {
        self.rate
    }

    /// Whether its pictures are passed through the processor of `OpenColorIO`: what a kind puts
    /// in the settings of its series where its results depend on it.
    #[must_use]
    pub fn managed(&self) -> bool {
        self.processor.is_some()
    }

    /// What reads the original as its file holds it: the reader of the pictures where it is
    /// one (libav of the original), else one opened at the first use.
    fn original_reader(&mut self) -> Option<&mut Reader> {
        let shared = !self.proxy && matches!(self.reader, Reader::Libav(..));
        if shared {
            return Some(&mut self.reader);
        }
        if self.original.is_none() {
            self.original = Some(original_of(&self.media)?);
        }
        self.original.as_mut()
    }
}

/// The reader of the original of `media` as its file holds it: camera raw at its whole size
/// and at its best, by its source, else libav.
fn original_of(media: &Media) -> Option<Reader> {
    let video = media.facts.video.as_ref()?;
    if let Some(raw) = RawFrames::of_media(None, media, "", None, true) {
        return raw.ok().map(Reader::Raw);
    }
    Reader::libav(Path::new(&media.path), None, video.mirror).ok()
}

/// The reader of the proxy of `media` of `project`, where it has one that may be read (of camera
/// raw, one developed with the settings in force) and that is as large as `size` on its long
/// side; none where it has none, or it cannot be opened.
fn proxy_reader(
    project: &Project,
    media: &Media,
    video: &VideoFacts,
    size: (u32, u32),
) -> Option<Reader> {
    let found = proxy::usable(media).filter(|_| proxy::current(Some(project), media))?;
    if found.width.max(found.height) < size.0.max(size.1) {
        return None;
    }
    Reader::libav(Path::new(&found.path), Some(video.rate), video.mirror).ok()
}

/// The processor from the input space of `media` of `project` to [`DISPLAY`], where its pictures
/// are managed ([`managed_space`]); none where they are not, or where it cannot be made (told).
fn processor_of(project: &Project, media: &Media) -> Option<Processor> {
    let from = managed_space(project, media)?;
    ocio::config()
        .and_then(|config| config.processor(from, DISPLAY))
        .inspect_err(|error| {
            log(
                "video_frames_unmanaged",
                &json!({ "media": media.id, "space": from, "message": error.to_string() }),
            );
        })
        .ok()
}

/// The colour space of `OpenColorIO` that the pictures of `media` of `project` are passed from
/// where a model asks for them managed: the input space of the media where it is log or wider
/// than Rec.709; none for any other (Rec.709, sRGB, Bypass, camera raw, a file that says nothing
/// in a project not managed, a space that the catalogue has not).
#[must_use]
pub fn managed_space(project: &Project, media: &Media) -> Option<&'static str> {
    let video = media.facts.video.as_ref()?;
    // What the raw reader gives is a picture for a display already (its developing is made
    // BT.709 and encoded by the curve of sRGB, or the plugin's own).
    if CAMERA_RAW_CODECS.contains(&video.codec.as_str()) {
        return None;
    }
    let name = match color_management::media_input(&project.color, media) {
        Some((MediaInput::Space(name), _)) => name,
        Some((MediaInput::Bypass | MediaInput::CameraRaw, _)) => return None,
        None => {
            let (space, basis) = clavilux_model::input_space(video, None, InputSpace::REC709);
            if basis != Basis::Metadata {
                return None;
            }
            space.name()
        }
    };
    let space = catalogue::by_name(&name)?;
    wide_or_log(space).then_some(space.ocio.as_str())
}

/// Whether a space of the catalogue is log or wider than Rec.709: of another gamut than
/// Rec.709's or BT.601's, of linear light, PQ or HLG, or of a camera or a space to grade in.
fn wide_or_log(space: &catalogue::Space) -> bool {
    match space.input {
        Some(InputSpace { gamut, gamma }) => {
            !matches!(gamut, Gamut::Rec709 | Gamut::Rec601Pal | Gamut::Rec601Ntsc)
                || matches!(gamma, Gamma::Linear | Gamma::St2084 | Gamma::Hlg)
        }
        None => space.family != catalogue::Family::Video,
    }
}

/// How many frames media has, as the keys of grades count them: 1 of a still, else its
/// duration in frames of its rate, rounded up.
fn frames_of(media: &Media) -> i64 {
    let Some(video) = media.facts.video.as_ref() else {
        return 0;
    };
    if video.still {
        return 1;
    }
    let duration = media.facts.duration;
    let made = i128::from(duration.ticks) * i128::from(video.rate.num);
    let per = (i128::from(duration.scale) * i128::from(video.rate.den)).max(1);
    i64::try_from((made + per - 1).div_euclid(per))
        .unwrap_or(i64::MAX)
        .max(0)
}

/// The size of a picture of `shown` pixels made at most `long_side` on its long side, its shape
/// kept and each side at least 1; itself where it is no larger.
fn fitted(shown: (u32, u32), long_side: u32) -> (u32, u32) {
    let (width, height) = shown;
    let long = width.max(height);
    if long <= long_side {
        return (width.max(1), height.max(1));
    }
    let scaled = |side: u32| {
        let made = (u64::from(side) * u64::from(long_side) + u64::from(long) / 2) / u64::from(long);
        u32::try_from(made).unwrap_or(long_side).max(1)
    };
    (scaled(width), scaled(height))
}

/// The pixels `stored`, of a picture of `size` as it is stored, put upright as `orientation`
/// says.
fn upright<T: Copy>(stored: Vec<T>, size: (u32, u32), orientation: Orientation) -> Plane<T> {
    if orientation == Orientation::UPRIGHT {
        return Plane {
            width: size.0,
            height: size.1,
            data: stored,
        };
    }
    let (width, height) = orientation.shown_size(size);
    let mut shown = Vec::with_capacity(stored.len());
    for y in 0..height {
        for x in 0..width {
            let (from_x, from_y) = orientation.stored_at(size, x, y);
            shown.push(stored[from_y as usize * size.0 as usize + from_x as usize]);
        }
    }
    Plane {
        width,
        height,
        data: shown,
    }
}

/// A code of 8 bits as a share of its most.
fn unit(code: u8) -> f32 {
    f32::from(code) / 255.0
}

/// A value held to 0..1; 0 of one that is not a number.
fn clamped(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// A value held to 0..1, as a float of 32 bits; 0 of one that is not a number.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a value from 0 to 1 is a float of 32 bits"
)]
fn held(value: f64) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0) as f32
    }
}

/// R'G'B'A from 0 to 1 of a picture as its file holds it, in its own coding (its matrix and its
/// range made R'G'B', its chroma blended where its siting says it lies, as the compositor reads
/// it; no colour management), at its size, not upright: what Speed Warp, `UltraNR` and Super
/// Scale take and give back. Its alpha is its own (1 where it has none). A mosaic of camera raw
/// is developed on the processor first, as the card develops it to draw it; one that cannot be
/// developed is black.
#[must_use]
pub fn coded(picture: &NativePicture) -> Plane<[f32; 4]> {
    coded_range(picture, false)
}

/// Preserve superwhites and negative codes for frame interpolation.
pub(super) fn coded_range(picture: &NativePicture, extended: bool) -> Plane<[f32; 4]> {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the interpolation model consumes finite code values in f32"
    )]
    let colour = |value: f64| {
        if extended && value.is_finite() {
            value as f32
        } else {
            held(value)
        }
    };
    if picture.format == PictureFormat::Mosaic {
        return match picture.developed() {
            Ok(Some(developed)) => coded_range(&developed, extended),
            Ok(None) | Err(_) => Plane::new(picture.width, picture.height, BLACK),
        };
    }
    let mut pixels = Vec::with_capacity(picture.width as usize * picture.height as usize);
    if picture.format.is_rgb() {
        let floats = picture.format == PictureFormat::RgbaF16;
        let [black, range] =
            yuv::rgb_levels(YuvCoding::of_native(picture), picture.format, picture.bits);
        let value = |word: u16| {
            if floats {
                f64::from(float_of_half(word))
            } else {
                (f64::from(word) / 65535.0 - black) / range
            }
        };
        for y in 0..picture.height {
            for x in 0..picture.width {
                let [red, green, blue, _] = picture.rgba(x, y);
                pixels.push([
                    colour(value(red)),
                    colour(value(green)),
                    colour(value(blue)),
                    held(picture.alpha_at(x, y)),
                ]);
            }
        }
    } else {
        let codes = codes_of(picture);
        let [red_weight, blue_green, red_green, blue_weight] =
            YuvCoding::of_native(picture).coefficients();
        for y in 0..picture.height {
            for x in 0..picture.width {
                let [luma, toward_blue, toward_red] = codes.at(x, y);
                pixels.push([
                    colour(luma + red_weight * toward_red),
                    colour(luma - blue_green * toward_blue - red_green * toward_red),
                    colour(luma + blue_weight * toward_blue),
                    held(picture.alpha_at(x, y)),
                ]);
            }
        }
    }
    Plane {
        width: picture.width,
        height: picture.height,
        data: pixels,
    }
}

/// Reads the codes of a picture of Y'CbCr at each of its pixels: its luma, and its chroma
/// blended between the four samples about the pixel where its siting says they lie.
struct Codes<'a> {
    picture: &'a NativePicture,
    /// How far chroma is halved across and down, as powers of 2.
    shift: (u32, u32),
    /// Where the first sample of chroma lies, in samples of luma, across and down.
    siting: [f64; 2],
    /// The codes of black, of the range of luma, of no colour and of the range of chroma.
    levels: [f64; 4],
    /// The samples of chroma across and down.
    chroma: (u32, u32),
}

/// The reader of the codes of `picture`, a picture of Y'CbCr.
fn codes_of(picture: &NativePicture) -> Codes<'_> {
    let [across, down] = yuv::siting(picture.format, picture.chroma_location);
    Codes {
        picture,
        shift: picture.format.chroma_shift(),
        siting: [f64::from(across), f64::from(down)],
        levels: yuv::levels(YuvCoding::of_native(picture), picture.bits),
        chroma: picture.chroma_size(),
    }
}

impl Codes<'_> {
    /// The code of sample `at` of `plane`.
    fn code(&self, plane: &[u8], at: usize) -> f64 {
        if self.picture.format == PictureFormat::Nv12 {
            f64::from(plane[at])
        } else {
            let word = u16::from_le_bytes([plane[2 * at], plane[2 * at + 1]]);
            f64::from(word >> (16 - u32::from(self.picture.bits.min(16))))
        }
    }

    /// The codes of Cb and Cr of the sample of chroma at `column` and `row` of its plane, held
    /// to the plane.
    fn chroma_at(&self, column: i64, row: i64) -> [f64; 2] {
        let (columns, rows) = self.chroma;
        let column = column.clamp(0, i64::from(columns.max(1)) - 1);
        let row = row.clamp(0, i64::from(rows.max(1)) - 1);
        let (column, row) = (
            usize::try_from(column).unwrap_or(0),
            usize::try_from(row).unwrap_or(0),
        );
        let start = row * self.picture.chroma_stride / self.picture.format.bytes() + 2 * column;
        [
            self.code(&self.picture.chroma, start),
            self.code(&self.picture.chroma, start + 1),
        ]
    }

    /// Y' from 0 to 1, and Cb and Cr about 0, at the pixel `(x, y)`.
    fn at(&self, x: u32, y: u32) -> [f64; 3] {
        let [black, luma_range, middle, chroma_range] = self.levels;
        let bytes = self.picture.format.bytes();
        let luma = self.code(
            &self.picture.luma,
            y as usize * self.picture.luma_stride / bytes + x as usize,
        );
        // Where the pixel lies in the plane of chroma, in its samples.
        let place =
            |at: u32, shift: u32, siting: f64| (f64::from(at) - siting) / f64::from(1_u32 << shift);
        let across = place(x, self.shift.0, self.siting[0]);
        let down = place(y, self.shift.1, self.siting[1]);
        let (left, top) = (across.floor(), down.floor());
        let (right_share, lower_share) = (across - left, down - top);
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a place within a picture of at most 16384 pixels"
        )]
        let (left, top) = (left as i64, top as i64);
        let mixed = |a: [f64; 2], b: [f64; 2], share: f64| {
            [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share]
        };
        let upper = mixed(
            self.chroma_at(left, top),
            self.chroma_at(left + 1, top),
            right_share,
        );
        let lower = mixed(
            self.chroma_at(left, top + 1),
            self.chroma_at(left + 1, top + 1),
            right_share,
        );
        let [blue, red] = mixed(upper, lower, lower_share);
        [
            (luma - black) / luma_range,
            (blue - middle) / chroma_range,
            (red - middle) / chroma_range,
        ]
    }
}

/// The sound of media for a model: its channels mixed to `channels` and made `rate` as the media
/// crate decodes it (`AudioDecoder::open` of its path with that `AudioFormat`, whose resampler
/// is libav's), counted in media time as the mixer counts it (`play/mix/reader.rs`, whose reader
/// it is).
pub struct Sound {
    reader: SoundReader,
    mix: usize,
    rate: u32,
    duration_us: i64,
    /// The path of the media, for what is told where it cannot be read.
    path: String,
}

impl fmt::Debug for Sound {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Sound")
            .field("path", &self.path)
            .field("rate", &self.rate)
            .field("duration_us", &self.duration_us)
            .finish_non_exhaustive()
    }
}

impl Sound {
    /// The sound of `media` at `rate` samples a second in `channels` channels (the default
    /// layout of libav of that many). This blocks while the file is opened.
    ///
    /// # Errors
    /// The rate or the channels are 0 (`-32602`); the media has no sound (`-32002`,
    /// `no_streams`); or its file cannot be opened (`-32002`, `unreadable`).
    pub fn speech(media: &Media, rate: u32) -> Result<Sound, Fault> {
        let layout = Layout::speech(media);
        let mix = match &layout {
            Layout::Auto(_) => 1,
            Layout::Mapped(lanes) => lanes.len(),
        };
        Self::with_layout(media, rate, 1, &layout, mix)
    }

    pub fn open(media: &Media, rate: u32, channels: u16) -> Result<Sound, Fault> {
        Self::with_layout(media, rate, channels, &Layout::Auto(channels), 1)
    }

    fn with_layout(
        media: &Media,
        rate: u32,
        channels: u16,
        layout: &Layout,
        mix: usize,
    ) -> Result<Sound, Fault> {
        if rate == 0 || channels == 0 {
            return Err(Fault::params(
                "the sound given to a model has a rate and at least one channel",
            ));
        }
        if media.facts.audio.is_none() {
            return Err(cannot_read(
                &media.path,
                "no_streams",
                "the media has no sound",
            ));
        }
        let reader = SoundReader::new(media, rate, layout)
            .map_err(|message| cannot_read(&media.path, "unreadable", &message))?;
        Ok(Sound {
            reader,
            mix,
            rate,
            duration_us: micros_of(media.facts.duration),
            path: media.path.clone(),
        })
    }

    /// Samples from `from_us` to `to_us` of media time (the sample at `t` the one numbered
    /// `round(t × rate)`), interleaved; silence before and beyond the media. Reads that follow
    /// one another are read on, without seeking.
    ///
    /// # Errors
    /// The sound cannot be decoded or the file read on (`-32002`, `read`).
    pub fn read(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, Fault> {
        let from = sample_at(from_us, self.rate);
        let to = sample_at(to_us, self.rate).max(from);
        let samples = self
            .reader
            .read(from..to)
            .map_err(|message| cannot_read(&self.path, "read", &message))?;
        if self.mix == 1 {
            return Ok(samples);
        }
        #[allow(
            clippy::cast_precision_loss,
            reason = "channel counts are far below 2^24 for any audio layout"
        )]
        let lanes = self.mix as f32;
        Ok(samples
            .chunks_exact(self.mix)
            .map(|frame| frame.iter().sum::<f32>() / lanes)
            .collect())
    }

    /// How long the media lasts, in microseconds.
    #[must_use]
    pub fn duration_us(&self) -> i64 {
        self.duration_us
    }
}

/// A time of the model in microseconds, rounded down.
fn micros_of(time: Time) -> i64 {
    let micros = i128::from(time.ticks) * 1_000_000 / i128::from(time.scale.max(1));
    saturated(micros)
}

/// The number of the sample at `micros` microseconds at `rate` samples a second:
/// `round(micros × rate / 10⁶)`.
fn sample_at(micros: i64, rate: u32) -> i64 {
    let scaled = i128::from(micros) * i128::from(rate);
    saturated((scaled + 500_000).div_euclid(1_000_000))
}

/// A number held to those of an `i64`.
fn saturated(value: i128) -> i64 {
    i64::try_from(value).unwrap_or(if value < 0 { i64::MIN } else { i64::MAX })
}

/// Samples of `channels` interleaved channels at `from` Hz made `to` Hz, by
/// `clavilux_audio::deliver::Rerate` (its windowed sinc, as the sound of an export is made the
/// rate of its file), not clipped: the first sample made at the time of the first given, the
/// ends padded with silence for the reach of the filter, `round(len × to / from)` samples a
/// channel. The samples as they are where the rates are the same; nothing where a rate is 0.
/// Of at most 24 channels, as the sound of the engine has.
#[must_use]
pub fn resample(samples: &[f32], channels: u16, from: u32, to: u32) -> Vec<f32> {
    let count = usize::from(channels.max(1));
    let frames = samples.len() / count;
    if from == 0 || to == 0 {
        return Vec::new();
    }
    if from == to {
        return samples[..frames * count].to_vec();
    }
    let wanted = usize::try_from(
        (u128::from(u64::try_from(frames).unwrap_or(u64::MAX)) * u128::from(to)
            + u128::from(from / 2))
            / u128::from(from),
    )
    .unwrap_or(usize::MAX);
    if wanted == 0 {
        return Vec::new();
    }
    let mut rerate = Rerate::new(from, to, count);
    rerate.start(0);
    // The filter reaches as far before the first sample as it is to be given from.
    let reach = usize::try_from(rerate.first_input().unsigned_abs()).unwrap_or(0);
    let mut planar: Vec<Vec<f32>> = (0..count)
        .map(|_| Vec::with_capacity(reach + frames + reach + 2))
        .collect();
    for channel in &mut planar {
        channel.resize(reach, 0.0);
    }
    for frame in samples.chunks_exact(count) {
        for (channel, sample) in planar.iter_mut().zip(frame) {
            channel.push(*sample);
        }
    }
    for channel in &mut planar {
        channel.resize(channel.len() + reach + 2, 0.0);
    }
    let given: Vec<&[f32]> = planar.iter().map(Vec::as_slice).collect();
    rerate.push(&given);
    let mut made: Vec<Vec<f32>> = vec![Vec::with_capacity(wanted); count];
    rerate.pull(wanted, &mut made);
    let mut interleaved = Vec::with_capacity(wanted * count);
    for at in 0..wanted {
        for channel in &made {
            interleaved.push(channel.get(at).copied().unwrap_or(0.0));
        }
    }
    interleaved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_media::{media as made, number_in, Sample};
    use clavilux_media::YuvMatrix;
    use clavilux_model::{ColorFacts, ColorRange, Proxy, Science};

    // The bounds of these tests that are guesses, to be confirmed by their first run:

    /// How far the grey of a digit of a numbered frame may come from its code, after H.264 and
    /// scaling.
    const NEAR_DIGIT: f32 = 0.06;

    /// How far a value made R'G'B' of its codes may come from what it is made of by hand.
    const NEAR_CODE: f32 = 0.01;

    /// The most that a sine of 1 kHz at half of full scale, made another rate, may differ from
    /// the same sine made at that rate, its ends aside.
    const NEAR_SINE: f32 = 5e-3;

    const RED: [f32; 3] = [1.0, 0.0, 0.0];
    const LIME: [f32; 3] = [0.0, 1.0, 0.0];
    const BLUE: [f32; 3] = [0.0, 0.0, 1.0];
    const WHITE: [f32; 3] = [1.0, 1.0, 1.0];

    /// Whether each value of `seen` is within `within` of the one of `wanted`.
    fn near<const N: usize>(seen: [f32; N], wanted: [f32; N], within: f32) -> bool {
        seen.iter()
            .zip(wanted)
            .all(|(a, b)| (a - b).abs() <= within)
    }

    /// Which of R', G' and B' of a pixel are lit (above half): what tells the quadrants of a
    /// JPEG apart however its codes are taken (a JPEG is of BT.601 and full range, which the
    /// small pictures of 8 bits take as BT.709 of limited range, as thumbnails do: lime comes
    /// out about 0.9 green).
    fn lit(pixel: [f32; 3]) -> [bool; 3] {
        pixel.map(|value| value > 0.5)
    }

    /// The sample project, its media the file of `sample`, probed; none where it cannot be made.
    fn project_of(sample: Sample) -> Option<Project> {
        let file = made(sample)?;
        let mut project = Project::sample();
        project.media[0].path = file.path.to_string_lossy().into_owned();
        project.media[0].facts = clavilux_media::probe(&file.path).unwrap();
        Some(project)
    }

    /// A JPEG of 64 × 32 as it is stored, in quadrants of 32 × 16: red, lime; blue, white; whose
    /// EXIF says the orientation `value`.
    fn quadrants(value: u16) -> Vec<u8> {
        let picture = image::ImageBuffer::from_fn(64, 32, |x, y| {
            image::Rgb(match (x < 32, y < 16) {
                (true, true) => [255, 0, 0],
                (false, true) => [0, 255, 0],
                (true, false) => [0, 0, 255],
                (false, false) => [255, 255, 255],
            })
        });
        let mut coded = Vec::new();
        image::DynamicImage::ImageRgb8(picture)
            .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(
                &mut coded, 100,
            ))
            .unwrap();
        // An EXIF of one entry, the orientation, little-endian, put after the segment of JFIF.
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
        exif.extend_from_slice(&value.to_le_bytes());
        exif.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let after_jfif = 4 + usize::from(u16::from_be_bytes([coded[4], coded[5]]));
        let mut with_exif = coded[..after_jfif].to_vec();
        with_exif.extend_from_slice(&[0xff, 0xe1]);
        with_exif.extend_from_slice(&u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
        with_exif.extend(exif);
        with_exif.extend_from_slice(&coded[after_jfif..]);
        with_exif
    }

    /// The sample project, its media the JPEG of [`quadrants`] of the orientation `value`,
    /// written in `dir`.
    fn still_project(dir: &Path, value: u16) -> Project {
        let path = dir.join(format!("quadrants-{value}.jpg"));
        std::fs::write(&path, quadrants(value)).unwrap();
        let mut project = Project::sample();
        project.media[0].path = path.to_string_lossy().into_owned();
        project.media[0].facts = clavilux_media::probe(&path).unwrap();
        project
    }

    #[test]
    fn a_size_asked_keeps_the_shape_of_the_picture_and_never_makes_it_larger() {
        assert_eq!(fitted((1920, 1080), 640), (640, 360));
        assert_eq!(fitted((1080, 1920), 640), (360, 640));
        assert_eq!(fitted((640, 360), 1280), (640, 360));
        assert_eq!(fitted((360, 640), 640), (360, 640));
        assert_eq!(fitted((4000, 3), 100), (100, 1));
        assert_eq!(fitted((1001, 1000), 10), (10, 10));
    }

    #[test]
    fn pixels_are_put_upright_mirrored_first_and_then_turned() {
        // As stored, 3 × 2: 0 1 2 above 3 4 5.
        let stored: Vec<u8> = (0..6).collect();
        let shown = |degrees, mirror| {
            let plane = upright(stored.clone(), (3, 2), Orientation::turned(degrees, mirror));
            (plane.width, plane.height, plane.data)
        };
        assert_eq!(shown(0, false), (3, 2, vec![0, 1, 2, 3, 4, 5]));
        assert_eq!(shown(0, true), (3, 2, vec![2, 1, 0, 5, 4, 3]));
        assert_eq!(shown(90, false), (2, 3, vec![3, 0, 4, 1, 5, 2]));
        assert_eq!(shown(90, true), (2, 3, vec![5, 2, 4, 1, 3, 0]));
        assert_eq!(shown(270, false), (2, 3, vec![2, 5, 1, 4, 0, 3]));
    }

    #[test]
    fn pictures_of_no_size_or_of_media_without_a_picture_are_refused() {
        let mut project = Project::sample();
        let want = FramesWant {
            long_side: 0,
            original: false,
            managed: false,
        };
        let refused = Frames::open(&project, &project.media[0], want).unwrap_err();
        assert_eq!(refused.code, crate::rpc::INVALID_PARAMS);
        project.media[0].facts.video = None;
        let want = FramesWant {
            long_side: 64,
            ..want
        };
        let refused = Frames::open(&project, &project.media[0], want).unwrap_err();
        assert_eq!(refused.data.unwrap()["reason"], "no_video");
    }

    #[test]
    fn pictures_of_a_turned_video_are_upright_and_of_the_size_asked() {
        let Some(project) = project_of(Sample::Portrait) else {
            return;
        };
        let want = FramesWant {
            long_side: 320,
            original: false,
            managed: false,
        };
        let mut frames = Frames::open(&project, &project.media[0], want).unwrap();
        // Stored 640 × 360, turned three quarters clockwise: shown 360 × 640, given 180 × 320.
        assert_eq!(frames.size(), (180, 320));
        assert_eq!(frames.frames(), 60);
        assert_eq!(frames.rate(), Rate { num: 30, den: 1 });
        assert!(!frames.managed());
        let picture = frames.picture(37).unwrap();
        assert_eq!((picture.width, picture.height), (180, 320));
        // The number of the frame lies in the top left corner of the picture as it is stored,
        // three blocks of 64 × 64, the least digit leftmost: upright, at the bottom left, the
        // least digit lowest. Frame 37 is 0x25.
        for (block, digit) in [(0_u32, 5.0_f32), (1, 2.0), (2, 0.0)] {
            let grey = 14.0 * digit / 219.0;
            let seen = picture.at(16, 304 - 32 * block);
            assert!(near(seen, [grey; 3], NEAR_DIGIT), "block {block}: {seen:?}");
        }
        // Read again, it is the same.
        assert_eq!(frames.picture(37), Some(picture));
        assert_eq!(frames.picture(-1), None);
        assert_eq!(frames.picture(60), None);
        // The picture as its file holds it: stored, at its size.
        let native = frames.native(37).unwrap();
        assert_eq!((native.width, native.height), (640, 360));
        assert_eq!(
            number_in(&native.luma, native.luma_stride, native.bits),
            Some(37)
        );
        assert!(!native.mirrored);
    }

    #[test]
    fn a_mirrored_still_is_mirrored_and_one_mirrored_and_turned_both() {
        let dir = tempfile::tempdir().unwrap();
        let want = FramesWant {
            long_side: 64,
            original: true,
            managed: false,
        };
        // EXIF 2: mirrored left to right.
        let project = still_project(dir.path(), 2);
        let video = project.media[0].facts.video.clone().unwrap();
        assert_eq!((video.still, video.mirror, video.rotation), (true, true, 0));
        let mut frames = Frames::open(&project, &project.media[0], want).unwrap();
        assert_eq!((frames.size(), frames.frames()), ((64, 32), 1));
        let picture = frames.picture(0).unwrap();
        let lying = [(16, 8), (48, 8), (16, 24), (48, 24)];
        for ((x, y), wanted) in lying.into_iter().zip([LIME, RED, WHITE, BLUE]) {
            let seen = picture.at(x, y);
            assert_eq!(lit(seen), lit(wanted), "({x}, {y}): {seen:?}");
        }
        assert!(frames.native(0).unwrap().mirrored);
        assert_eq!(frames.picture(1), None);
        // EXIF 7: mirrored, then turned a quarter clockwise, shown 32 × 64.
        let project = still_project(dir.path(), 7);
        let mut frames = Frames::open(&project, &project.media[0], want).unwrap();
        assert_eq!(frames.size(), (32, 64));
        let picture = frames.picture(0).unwrap();
        let standing = [(8, 16), (24, 16), (8, 48), (24, 48)];
        for ((x, y), wanted) in standing.into_iter().zip([WHITE, LIME, BLUE, RED]) {
            let seen = picture.at(x, y);
            assert_eq!(lit(seen), lit(wanted), "({x}, {y}): {seen:?}");
        }
    }

    #[test]
    fn native_pictures_come_from_the_original_where_the_proxy_is_read() {
        let Some(mut project) = project_of(Sample::Fhd) else {
            return;
        };
        let Some(shorter) = made(Sample::Prores) else {
            return;
        };
        // A proxy of ProRes in 4:2:2 of 10 bits, of 50 frames where the media has 100.
        let digest = project.media[0].identity.digest.clone();
        project.media[0].proxy = Some(Proxy {
            path: shorter.path.to_string_lossy().into_owned(),
            width: 1920,
            height: 1080,
            codec: "prores".into(),
            digest_of_source: digest,
        });
        let want = FramesWant {
            long_side: 640,
            original: false,
            managed: false,
        };
        let mut frames = Frames::open(&project, &project.media[0], want).unwrap();
        assert_eq!((frames.size(), frames.frames()), ((640, 360), 100));
        let native = frames.native(7).unwrap();
        assert_eq!(
            (native.format, native.width, native.height),
            (PictureFormat::Nv12, 1920, 1080)
        );
        assert_eq!(
            number_in(&native.luma, native.luma_stride, native.bits),
            Some(7)
        );
        // What the proxy cannot give is read of the original.
        assert_ne!(frames.picture(3), None);
        assert_ne!(frames.picture(73), None);
    }

    /// The space that the media of `project` is managed from, its file saying `color` and its
    /// input space set by hand to `input`.
    fn space_of(
        project: &mut Project,
        color: Option<ColorFacts>,
        input: Option<&str>,
    ) -> Option<&'static str> {
        let media = &mut project.media[0];
        media.facts.video.as_mut().unwrap().color = color;
        media.color_override.input = input.map(ToOwned::to_owned);
        managed_space(project, &project.media[0])
    }

    #[test]
    fn the_input_space_of_media_decides_whether_its_pictures_are_managed() {
        let mut project = Project::sample();
        let rec709 = ColorFacts {
            primaries: 1,
            transfer: 1,
            matrix: 1,
            ..ColorFacts::default()
        };
        let hlg = ColorFacts {
            primaries: 9,
            transfer: 18,
            matrix: 9,
            ..ColorFacts::default()
        };
        let slog3 = Some("Sony S-Gamut3.Cine/S-Log3");
        // Not managed: what the file says, and a file that says nothing is taken as it is.
        assert_eq!(space_of(&mut project, None, None), None);
        assert_eq!(space_of(&mut project, Some(rec709.clone()), None), None);
        assert_eq!(
            space_of(&mut project, Some(hlg.clone()), None),
            Some("Rec.2100-HLG - Display")
        );
        // A space set by hand counts only where the project is managed.
        assert_eq!(space_of(&mut project, Some(rec709.clone()), slog3), None);
        project.color.science = Science::YrgbManaged;
        assert_eq!(space_of(&mut project, Some(rec709.clone()), None), None);
        assert_eq!(space_of(&mut project, None, None), None);
        assert_eq!(
            space_of(&mut project, Some(rec709.clone()), slog3),
            Some("S-Log3 S-Gamut3.Cine")
        );
        assert_eq!(
            space_of(&mut project, None, Some("Rec.2020 Gamma 2.4")),
            Some("Gamma 2.4 Encoded Rec.2020")
        );
        assert_eq!(space_of(&mut project, None, Some("bypass")), None);
        assert_eq!(
            space_of(&mut project, Some(hlg.clone()), Some("sRGB")),
            None
        );
        assert_eq!(
            space_of(&mut project, Some(hlg.clone()), None),
            Some("Rec.2100-HLG - Display")
        );
        // Camera raw is given as its reader develops it.
        project.media[0].facts.video.as_mut().unwrap().codec = "prores_raw".into();
        assert_eq!(space_of(&mut project, Some(hlg), slog3), None);
    }

    #[test]
    fn managed_pictures_of_log_media_pass_through_ocio_and_those_of_rec709_media_are_unmanaged() {
        let Some(mut project) = project_of(Sample::Bt709Limited) else {
            return;
        };
        project.color.science = Science::YrgbManaged;
        let want = FramesWant {
            long_side: 320,
            original: true,
            managed: true,
        };
        let unmanaged = FramesWant {
            managed: false,
            ..want
        };
        // Rec.709 is taken as it is, whatever is asked.
        let mut rec709 = Frames::open(&project, &project.media[0], want).unwrap();
        assert!(!rec709.managed());
        let mut plain = Frames::open(&project, &project.media[0], unmanaged).unwrap();
        let picture = plain.picture(3).unwrap();
        assert_eq!(rec709.picture(3).as_ref(), Some(&picture));
        // Log is passed to Rec.709 by OCIO.
        project.media[0].color_override.input = Some("Sony S-Gamut3.Cine/S-Log3".into());
        let mut of_log = Frames::open(&project, &project.media[0], want).unwrap();
        assert!(of_log.managed());
        let managed = of_log.picture(3).unwrap();
        assert_eq!(
            (managed.width, managed.height),
            (picture.width, picture.height)
        );
        assert_ne!(managed, picture);
        assert!(managed
            .data
            .iter()
            .flatten()
            .all(|value| (0.0..=1.0).contains(value)));
    }

    /// A picture of NV12 of 4 × 2 of limited range and BT.709, its chroma sited left: luma
    /// `luma`, and the Cb and Cr of its two samples of chroma.
    fn nv12(luma: [u8; 4], chroma: [[u8; 2]; 2]) -> NativePicture {
        let stride = 64;
        let mut luma_plane = vec![0; stride * 2];
        luma_plane[..4].copy_from_slice(&luma);
        luma_plane[stride..stride + 4].copy_from_slice(&luma);
        let mut chroma_plane = vec![0; stride];
        chroma_plane[..2].copy_from_slice(&chroma[0]);
        chroma_plane[2..4].copy_from_slice(&chroma[1]);
        NativePicture {
            width: 4,
            height: 2,
            format: PictureFormat::Nv12,
            bits: 8,
            matrix: YuvMatrix::Bt709,
            range: ColorRange::Limited,
            chroma_location: 1,
            luma: luma_plane,
            chroma: chroma_plane,
            luma_stride: stride,
            chroma_stride: stride,
            ..NativePicture::default()
        }
    }

    #[test]
    fn coded_pictures_are_their_codes_made_r_g_b_by_their_matrix_range_and_siting() {
        // White and black over no colour, then the codes of red (63, 102, 240) on the second
        // sample of chroma.
        let picture = nv12([235, 16, 63, 63], [[128, 128], [102, 240]]);
        let made = coded(&picture);
        assert_eq!((made.width, made.height), (4, 2));
        let at = |x: u32| {
            let [red, green, blue, alpha] = made.at(x, 0);
            assert!((alpha - 1.0).abs() <= f32::EPSILON, "{alpha}");
            [red, green, blue]
        };
        assert!(near(at(0), WHITE, NEAR_CODE), "{:?}", at(0));
        assert!(near(at(2), RED, NEAR_CODE), "{:?}", at(2));
        assert!(near(at(3), RED, NEAR_CODE), "{:?}", at(3));
        // Between its two samples, chroma is blended: half the way to red, over black.
        let between = 1.5748 * (184.0 - 128.0) / 224.0;
        assert!(near(at(1), [between, 0.0, 0.0], NEAR_CODE), "{:?}", at(1));
        assert_eq!(made.at(2, 1), made.at(2, 0));
        // R'G'B'A of words: at full scale.
        let words = [65535_u16, 32768, 0, 65535];
        let mut plane = vec![0; 64];
        for (at, word) in words.iter().enumerate() {
            plane[2 * at..2 * at + 2].copy_from_slice(&word.to_le_bytes());
        }
        let rgb = NativePicture {
            width: 1,
            height: 1,
            format: PictureFormat::Rgba64,
            bits: 16,
            range: ColorRange::Full,
            luma: plane,
            luma_stride: 64,
            ..NativePicture::default()
        };
        let [red, green, blue, alpha] = coded(&rgb).at(0, 0);
        assert!(near([red, green, blue, alpha], [1.0, 0.5, 0.0, 1.0], 1e-4));
    }

    #[test]
    fn sound_is_read_in_media_time_from_the_first_picture_with_silence_before_and_beyond() {
        // Picture from 1 s of the file, sound from 0: 0.75 and -0.25 before 1 s, 0.25 and
        // -0.75 from then on.
        if let Some(project) = project_of(Sample::MkvOffsetAudio) {
            let mut sound = Sound::open(&project.media[0], 48_000, 2).unwrap();
            let first = sound.read(0, 20_000).unwrap();
            assert_eq!(first.len(), 2 * 960);
            for (at, pair) in first.as_chunks::<2>().0.iter().enumerate() {
                assert_eq!(*pair, [0.25, -0.75], "at {at}");
            }
            // Before the first picture is before the media, whatever the file holds there.
            let before = sound.read(-20_000, 0).unwrap();
            assert_eq!(before.len(), 2 * 960);
            assert!(before.iter().all(|&sample| sample == 0.0));
        }
        // A beep of 1 kHz for 10 ms at each whole second, from its peak.
        if let Some(project) = project_of(Sample::Clicks) {
            let mut sound = Sound::open(&project.media[0], 48_000, 2).unwrap();
            assert_eq!(sound.duration_us(), 4_000_000);
            let around = sound.read(900_000, 1_100_000).unwrap();
            assert_eq!(around.len(), 2 * 9_600);
            let onset = around
                .as_chunks::<2>()
                .0
                .iter()
                .position(|pair| pair[0].abs() > 0.25);
            assert_eq!(onset, Some(4_800));
            // From before the media: silence, then the beep at its start.
            let start = sound.read(-500_000, 100_000).unwrap();
            let onset = start
                .as_chunks::<2>()
                .0
                .iter()
                .position(|pair| pair[0].abs() > 0.25);
            assert_eq!(onset, Some(24_000));
        }
        // A sine of 440 Hz for 2 s: beyond it, silence.
        if let Some(project) = project_of(Sample::Wav) {
            let mut sound = Sound::open(&project.media[0], 48_000, 2).unwrap();
            assert_eq!(sound.duration_us(), 2_000_000);
            let end = sound.read(1_990_000, 2_500_000).unwrap();
            assert_eq!(end.len(), 2 * 24_480);
            let (heard, beyond) = end.split_at(2 * 480);
            assert!(heard.iter().any(|sample| sample.abs() > 0.05));
            assert!(beyond.iter().all(|&sample| sample == 0.0));
            // Mixed to one channel, at another rate.
            let mut mono = Sound::open(&project.media[0], 16_000, 1).unwrap();
            assert_eq!(mono.read(0, 1_000_000).unwrap().len(), 16_000);
        }
    }

    #[test]
    fn sound_of_media_that_has_none_is_refused() {
        let mut project = Project::sample();
        project.media[0].facts.audio = None;
        let refused = Sound::open(&project.media[0], 48_000, 2).unwrap_err();
        assert_eq!(refused.data.unwrap()["reason"], "no_streams");
        let refused = Sound::open(&project.media[0], 0, 2).unwrap_err();
        assert_eq!(refused.code, crate::rpc::INVALID_PARAMS);
    }

    #[test]
    fn microseconds_are_counted_in_samples_to_the_nearest() {
        assert_eq!(sample_at(1_000_000, 48_000), 48_000);
        assert_eq!(sample_at(10, 48_000), 0);
        assert_eq!(sample_at(11, 48_000), 1);
        assert_eq!(sample_at(-1_000_000, 44_100), -44_100);
        assert_eq!(sample_at(-11, 48_000), -1);
        let seconds = Time {
            ticks: 96_000,
            scale: 48_000,
        };
        assert_eq!(micros_of(seconds), 2_000_000);
    }

    /// A sine of 1 kHz at half of full scale, `frames` samples at `rate`.
    #[allow(clippy::cast_possible_truncation, reason = "samples of sound")]
    fn tone(rate: u32, frames: u32) -> Vec<f32> {
        (0..frames)
            .map(|at| {
                let phase = std::f64::consts::TAU * 1000.0 * f64::from(at) / f64::from(rate);
                (0.5 * phase.sin()) as f32
            })
            .collect()
    }

    /// The most that `made` differs from `wanted`, `margin` samples at each end aside.
    fn worst(made: &[f32], wanted: &[f32], margin: usize) -> f32 {
        let end = made.len().min(wanted.len()) - margin;
        made[margin..end]
            .iter()
            .zip(&wanted[margin..end])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn resampling_makes_as_many_samples_as_the_rates_say_and_back_within_one() {
        let silence = vec![0.0_f32; 48_000 * 2];
        let made = resample(&silence, 2, 48_000, 44_100);
        assert_eq!(made.len(), 44_100 * 2);
        assert_eq!(resample(&made, 2, 44_100, 48_000).len(), 48_000 * 2);
        for frames in [1_usize, 7, 1001, 12_345] {
            let samples = vec![0.25_f32; frames];
            let there = resample(&samples, 1, 48_000, 44_100);
            let back = resample(&there, 1, 44_100, 48_000);
            assert!(back.len().abs_diff(frames) <= 1, "{frames}: {}", back.len());
        }
        // Of the same rate, the samples as they are; of none, none.
        let same = [0.5_f32, -0.5, 0.25, -0.25];
        assert_eq!(resample(&same, 2, 48_000, 48_000), same);
        assert_eq!(resample(&[], 1, 48_000, 44_100), [] as [f32; 0]);
        assert_eq!(resample(&same, 2, 0, 44_100), [] as [f32; 0]);
    }

    #[test]
    fn a_sine_resampled_keeps_its_shape_and_its_channels_apart() {
        let made = resample(&tone(48_000, 48_000), 1, 48_000, 44_100);
        let error = worst(&made, &tone(44_100, 44_100), 64);
        assert!(error < NEAR_SINE, "48 kHz to 44.1 kHz: {error}");
        let back = resample(&made, 1, 44_100, 48_000);
        let error = worst(&back, &tone(48_000, 48_000), 128);
        assert!(error < NEAR_SINE, "and back: {error}");
        // Two channels, the second the first turned over, stay apart.
        let stereo: Vec<f32> = tone(48_000, 4_800)
            .into_iter()
            .flat_map(|sample| [sample, -sample])
            .collect();
        let made = resample(&stereo, 2, 48_000, 44_100);
        assert_eq!(made.len(), 2 * 4_410);
        for pair in made.as_chunks::<2>().0 {
            assert!((pair[0] + pair[1]).abs() < 1e-6, "{pair:?}");
        }
    }
}
