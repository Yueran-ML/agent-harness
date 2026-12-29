//! `ProRes` RAW, decoded by libav's own decoder (`prores_raw`) and developed by the engine
//! (`clavilux_raw`): the third kind of [`RawSource`] of [`crate::raw`], beside the plugins.
//!
//! # What libav gives
//!
//! The decoder of libavcodec 63 (FFmpeg 9.0) gives each frame as a mosaic of red, green and
//! blue sites (`bayer_rggb16le`), made linear already (the curve of eight points of each frame is
//! applied in the decoder), the crop of the picture in the fields of the frame, and what the
//! header of the frame says of its colours as side data (`AV_FRAME_DATA_RAW_COLOR_PARAMS`): the
//! black and the white of its sensor as fractions of 65535, the gains of red and of blue of the
//! white balance that it was taken with, one matrix from the balanced colours of the camera to
//! CIE XYZ under D65, a gain after the matrix, and the colour temperature of the white balance.
//! `ffi::raw_colour` copies them out ([`ColourParams`]) and [`sensor_of`] makes them a
//! [`Sensor`]. The decoder of FFmpeg 8 cuts its samples to 12 bits, does not make them linear and
//! says nothing of their colours, so that a frame of it cannot be developed: the source is there
//! only where the linked libavcodec is of version [`LEAST_AVCODEC`] or later ([`problem`]).
//!
//! # Which files
//!
//! A file is `ProRes` RAW by what it holds, not by its name: a `.mov` is ordinary video too.
//! [`crate::probe()`] finds it as it opens the file (its picture is of the codec [`CODEC`]) and
//! asks the registry ([`crate::raw::Registry::route_media`]): where the source cannot be used
//! (switched off, [`crate::raw::Registry::set_prores_raw`], or libav too old) the file is refused
//! as a file whose plugin cannot be used is ([`MediaError::NeedsPlugin`], by [`KNOWN`]); else its
//! facts are this source's. Media that was taken in says what it is by the codec of its facts,
//! which everything that reads it routes by. The sound and the timecode of the file are those of
//! any `QuickTime` file, which libav reads: libav may open the file, and this source reads only
//! its picture.
//!
//! # Developing
//!
//! A clip ([`RawClip::frame`]) gives each frame as a [`crate::PictureFormat::Mosaic`] picture: the
//! mosaic and its sensor, shared, and how it is developed with the settings of the clip
//! ([`develop_of`]), which the graphics card does as the picture is uploaded and the processor as
//! [`NativePicture::developed`]. A frame decoded once is kept for a few more, so that two clips of
//! the same frame with other settings develop it twice and decode it once. libav decodes no
//! frame at less than its size, so that a tier is a way of developing: [`Tier::Half`] is the
//! superpixels, and [`Tier::Full`] the direction of least change while a timeline plays and
//! Menon's for a render ([`RawRequest::best`]). There is no smaller tier: it would cost as much
//! to decode, and the card halves nothing.
//!
//! # Settings
//!
//! [`specs`]: the white balance as shot or a temperature and a tint of our own, the exposure in
//! stops, the recovery of highlights, and the demosaic of the whole size. No sidecar is read or
//! written: the source keeps the defaults of [`RawSource::sidecar`].
//!
//! A frame says one matrix, for the white that it was taken under, and nothing of how the camera
//! sees other whites. A white of a temperature and a tint is made gains by our own design
//! ([`gains_for`]): the white is adapted (Bradford) as the white that the frame was taken under
//! is adapted to D65, taken back through the inverse of the matrix to the balanced colours of the
//! camera, and the gains are those of the frame times what makes that white neutral, over what
//! makes the white of the frame neutral, so that the temperature of the frame and no tint give the
//! gains of the frame exactly. The matrix is not changed. Whether this matches what Apple's
//! decoder makes of the same temperature is not known.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::similar_names,
    reason = "the colours of a frame are worked out in floats of 64 bits and given to the \
              developing in floats of 32, sizes of sites are counted in floats, and the powers \
              of a temperature and of a chromaticity are named alike"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use clavilux_raw::colour::{self, Matrix};
use clavilux_raw::{
    Area, CameraColour, Cfa, Demosaic, Develop, Developed, Highlights, Mosaic, Sensor, SensorLevels,
};
use ff::format::Pixel;
use ffmpeg_next as ff;

use crate::raw::{
    Cancel, Choice, KnownRaw, RawAudio, RawClip, RawColor, RawFacts, RawFrame, RawPixels,
    RawRequest, RawSettings, RawSource, Route, SettingSpec, SettingValue, Tier, WhenValues,
};
use crate::{ffi, Hardware, MediaError, NativePicture, RawMosaic, Rgba, VideoDecoder};

/// What the source is known by: the `read_by` of the media that it reads.
pub const ID: &str = "prores-raw";

/// Its name, as it is shown: the decoder is named, since it is not Apple's.
pub const NAME: &str = "ProRes RAW (FFmpeg decoder)";

/// The codec of its files, as libav names it: the codec of the facts of their media.
pub const CODEC: &str = "prores_raw";

/// The name of the format, as it is shown.
pub const FORMAT: &str = "ProRes RAW";

/// The first major version of libavcodec whose decoder of `ProRes` RAW makes its samples linear
/// and says their colours (FFmpeg 9.0).
pub const LEAST_AVCODEC: u32 = 63;

/// The format as a format whose reader cannot be used is refused by ([`Route::Needs`]).
pub const KNOWN: KnownRaw = KnownRaw {
    extension: "mov",
    format: FORMAT,
    plugin: ID,
    plugin_name: NAME,
};

/// What a frame's sample is a fraction of: the levels of the side data are fractions of it.
const FULL_SCALE: f64 = 65535.0;

/// The least and the most colour temperature of a setting, in kelvins.
const TEMPERATURES: (f64, f64) = (2000.0, 25000.0);

/// The temperature of the white of a frame that says none: D65's.
const NO_TEMPERATURE: f64 = 6504.0;

/// The most tint of a setting, either way.
const TINTS: f64 = 150.0;

/// The tints in a unit of the distance from the locus of Planck in CIE 1960 (u, v) (Δuv): a tint
/// of 150 is a Δuv of 0.05. Our own scale.
const TINT_SCALE: f64 = 3000.0;

/// The most stops of exposure of a setting, either way.
const STOPS: f64 = 5.0;

/// How many decoded frames a clip keeps, to be developed again with other settings.
const KEPT: usize = 4;
const MOSAIC_BYTES: usize = 128 * 1024 * 1024;

/// A fraction as libav writes it (`AVRational`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ratio {
    /// Its numerator.
    pub num: i32,
    /// Its denominator.
    pub den: i32,
}

impl Ratio {
    /// Its value; none of a denominator of 0.
    #[must_use]
    pub fn value(self) -> Option<f64> {
        let value = f64::from(self.num) / f64::from(self.den);
        (self.den != 0 && value.is_finite()).then_some(value)
    }
}

/// What a frame of `ProRes` RAW says of its sensor and its colours (`AVRawColorParams` and its
/// `AVProResRawColorParams`), copied out of its side data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColourParams {
    /// The sample of no light, as a fraction of 65535.
    pub black: Ratio,
    /// The sample of a full site, as a fraction of 65535.
    pub white: Ratio,
    /// The colour temperature of the white balance that it was taken with, in kelvins; 0 where
    /// it says none.
    pub temperature: u32,
    /// The gain of red of that white balance, about a green of 1.
    pub red: Ratio,
    /// The gain of blue of that white balance.
    pub blue: Ratio,
    /// From the balanced colours of the camera to CIE XYZ under D65, row after row.
    pub matrix: [[Ratio; 3]; 3],
    /// What the matrixed values are multiplied by.
    pub gain: Ratio,
}

/// What is cut from the edges of a frame, in pixels, as its decoder says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Crop {
    /// From the left.
    pub left: usize,
    /// From the right.
    pub right: usize,
    /// From the top.
    pub top: usize,
    /// From the bottom.
    pub bottom: usize,
}

/// A frame decoded and not developed: its mosaic, its sensor, and the temperature of its white
/// balance.
#[derive(Clone, Debug, PartialEq)]
pub struct Undeveloped {
    /// The samples.
    pub mosaic: Arc<Mosaic>,
    /// What the frame says of its sensor.
    pub sensor: Arc<Sensor>,
    /// The colour temperature of the white balance that it was taken with; 0 where it says none.
    pub temperature: u32,
}

/// The refusal of a frame that cannot be developed, and why.
fn refused(why: &str) -> MediaError {
    MediaError::Decode(format!("a frame of ProRes RAW cannot be developed: {why}"))
}

/// The sensor of a frame of `width` × `height` sites, as its side data and its crop say it: its
/// levels in the samples that the decoder gives (fractions of 65535 times 65535), no table (the
/// decoder made them linear), the area that is left of the crop (none where nothing is cut), the
/// gains of red, 1 and blue as it was shot, its matrix to XYZ under D65 and its gain.
///
/// # Errors
/// A value is no number (a denominator of 0), a gain is not above 0, or the crop leaves less than
/// a period of the pattern.
pub fn sensor_of(
    params: &ColourParams,
    width: u32,
    height: u32,
    crop: Crop,
) -> Result<Sensor, MediaError> {
    let said = |ratio: Ratio, what: &str| {
        ratio
            .value()
            .ok_or_else(|| refused(&format!("its {what} is {}/{}", ratio.num, ratio.den)))
    };
    let positive = |ratio: Ratio, what: &str| {
        let value = said(ratio, what)?;
        if value > 0.0 {
            Ok(value)
        } else {
            Err(refused(&format!("its {what} is {value}")))
        }
    };
    let black = said(params.black, "black")? * FULL_SCALE;
    let white = said(params.white, "white")? * FULL_SCALE;
    let red = positive(params.red, "gain of red")?;
    let blue = positive(params.blue, "gain of blue")?;
    let gain = positive(params.gain, "gain")?;
    let mut matrix: Matrix = [[0.0; 3]; 3];
    for (row, given) in matrix.iter_mut().zip(params.matrix) {
        for (value, ratio) in row.iter_mut().zip(given) {
            *value = said(ratio, "matrix")?;
        }
    }
    Ok(Sensor {
        levels: SensorLevels::uniform(black as f32, white as f32),
        linearization: None,
        area: area_of(width, height, crop)?,
        as_shot: [red as f32, 1.0, blue as f32],
        colour: CameraColour::ToXyzD65(matrix),
        gain: gain as f32,
    })
}

/// The area of a frame of `width` × `height` sites that is left of a crop; none where nothing is
/// cut. One that begins at an odd site is developed in the pattern that begins there.
///
/// # Errors
/// What is left is less than two sites either way.
pub fn area_of(width: u32, height: u32, crop: Crop) -> Result<Option<Area>, MediaError> {
    if crop == Crop::default() {
        return Ok(None);
    }
    let kept = |cut: Option<usize>, side: u32| {
        cut.and_then(|cut| (side as usize).checked_sub(cut))
            .filter(|kept| *kept >= 2)
    };
    let (Some(across), Some(down)) = (
        kept(crop.left.checked_add(crop.right), width),
        kept(crop.top.checked_add(crop.bottom), height),
    ) else {
        return Err(refused(&format!(
            "its crop {crop:?} leaves less than a period of its {width}×{height} sites"
        )));
    };
    let number = |value: usize| u32::try_from(value).map_err(|_| refused("its crop is too large"));
    Ok(Some(Area {
        left: number(crop.left)?,
        top: number(crop.top)?,
        width: number(across)?,
        height: number(down)?,
    }))
}

/// The samples of a plane of `height` rows of `width` little-endian words, `stride` bytes apart.
///
/// # Errors
/// The plane is shorter than its rows.
pub fn samples_of(
    plane: &[u8],
    stride: usize,
    width: usize,
    height: usize,
) -> Result<Vec<u16>, MediaError> {
    let row = width * 2;
    let mut samples = Vec::with_capacity(width * height);
    for y in 0..height {
        let start = y * stride;
        let line = plane.get(start..start + row).ok_or_else(|| {
            refused(&format!(
                "its plane of {} bytes holds no {height} rows of {stride} bytes",
                plane.len()
            ))
        })?;
        samples.extend(
            line.as_chunks::<2>()
                .0
                .iter()
                .map(|bytes| u16::from_le_bytes(*bytes)),
        );
    }
    Ok(samples)
}

/// Whether a decoded frame is a mosaic that this source develops: of `bayer_rggb16le`, with the
/// side data of its colours.
pub(crate) fn is_mosaic(frame: &ff::frame::Video) -> bool {
    frame.format() == Pixel::BAYER_RGGB16LE && ffi::raw_colour(frame).is_some()
}

/// A decoded frame, not developed.
///
/// # Errors
/// It is not a mosaic of RGGB in 16 bits, or says nothing of its colours, or what it says cannot
/// be developed.
pub(crate) fn undeveloped(frame: &ff::frame::Video) -> Result<Undeveloped, MediaError> {
    if frame.format() != Pixel::BAYER_RGGB16LE {
        return Err(refused(&format!(
            "its frame is of {:?}, and not a mosaic of RGGB in 16 bits",
            frame.format()
        )));
    }
    let params = ffi::raw_colour(frame).ok_or_else(|| {
        refused(&format!(
            "its frame says nothing of its colours, as libavcodec {LEAST_AVCODEC} and later say \
             them"
        ))
    })?;
    let (width, height) = (frame.width(), frame.height());
    let samples = samples_of(
        frame.data(0),
        frame.stride(0),
        width as usize,
        height as usize,
    )?;
    let mosaic = Mosaic {
        width,
        height,
        cfa: Cfa::Rggb,
        bits: 16,
        samples,
    };
    mosaic
        .check()
        .map_err(|error| refused(&error.to_string()))?;
    let sensor = sensor_of(&params, width, height, ffi::crop(frame))?;
    Ok(Undeveloped {
        mosaic: Arc::new(mosaic),
        sensor: Arc::new(sensor),
        temperature: params.temperature,
    })
}

/// A decoded frame as a picture of its mosaic, to be developed as its file says (its white
/// balance, no exposure, highlights cut, the direction of least change): what a reader of frames
/// through libav is given of it ([`crate::Converter::native`]), which the card develops as it is
/// drawn, and whoever reads its pixels on the processor develops there
/// ([`NativePicture::developed`]).
///
/// # Errors
/// As [`undeveloped`]; or it cannot be developed.
pub(crate) fn as_shot(frame: &ff::frame::Video, number: i64) -> Result<NativePicture, MediaError> {
    let undeveloped = undeveloped(frame)?;
    let develop = Develop::as_shot(&undeveloped.sensor, Demosaic::Directional)
        .map_err(|error| refused(&error.to_string()))?;
    NativePicture::of_mosaic(
        number,
        RawMosaic {
            mosaic: undeveloped.mosaic,
            sensor: undeveloped.sensor,
            develop,
        },
    )
}

/// A decoded frame developed on the processor as its file says, in superpixels, made a small
/// picture of 8 bits for a display ([`rgba_of`]): a thumbnail.
///
/// # Errors
/// As [`as_shot`].
pub(crate) fn thumbnail(
    frame: &ff::frame::Video,
    width: u32,
    height: u32,
) -> Result<Rgba, MediaError> {
    let undeveloped = undeveloped(frame)?;
    let develop = Develop::as_shot(&undeveloped.sensor, Demosaic::Superpixel)
        .map_err(|error| refused(&error.to_string()))?;
    let developed = clavilux_raw::develop(&undeveloped.mosaic, &undeveloped.sensor, &develop)
        .map_err(|error| refused(&error.to_string()))?;
    Ok(rgba_of(&developed, width, height))
}

/// The chromaticities (x, y) of the red, the green and the blue of BT.709.
const REC709: [[f64; 2]; 3] = [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]];

/// A developed picture (linear light in the primaries of BT.2020) as a small picture of `width`
/// × `height` of R, G, B and A in bytes, for a display: each pixel the one nearest its middle,
/// its primaries made those of BT.709, cut to 0..1 and encoded by the curve of sRGB, alpha 255.
#[must_use]
pub fn rgba_of(developed: &Developed, width: u32, height: u32) -> Rgba {
    let to_709 = colour::inverse(&colour::xyz_from_rgb(REC709, colour::D65))
        .map_or(colour::IDENTITY, |back| {
            colour::product(&back, &colour::xyz_from_rgb(colour::REC2020, colour::D65))
        });
    let encode = |value: f64| {
        let value = value.clamp(0.0, 1.0);
        let coded = if value <= 0.003_130_8 {
            value * 12.92
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };
        (coded * 255.0).round().clamp(0.0, 255.0) as u8
    };
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let from_x = (x * 2 + 1) * developed.width / (width as usize * 2);
            let from_y = (y * 2 + 1) * developed.height / (height as usize * 2);
            let pixel = developed
                .pixels
                .get(from_y * developed.width + from_x)
                .copied()
                .unwrap_or_default()
                .map(f64::from);
            let [red, green, blue] = colour::apply(&to_709, pixel).map(encode);
            data.extend_from_slice(&[red, green, blue, 255]);
        }
    }
    Rgba {
        width,
        height,
        data,
    }
}

/// The major version of the libavcodec that the engine is linked with.
#[must_use]
pub fn avcodec_major() -> u32 {
    ff::codec::version() >> 16
}

/// Whether the linked libav has a decoder of `ProRes` RAW.
#[must_use]
pub fn has_decoder() -> bool {
    ff::decoder::find(ff::codec::Id::PRORES_RAW).is_some()
}

/// Why `ProRes` RAW cannot be read: switched off (`on` false), libav has no decoder of it, or its
/// libavcodec is of the major version `major`, before [`LEAST_AVCODEC`]; none where it can.
#[must_use]
pub fn problem(on: bool, major: u32, decoder: bool) -> Option<String> {
    if !on {
        return Some("it is switched off in the settings of camera raw".to_owned());
    }
    if !decoder {
        return Some("this build of libav has no decoder of it".to_owned());
    }
    if major < LEAST_AVCODEC {
        return Some(format!(
            "it needs FFmpeg 9 (libavcodec {LEAST_AVCODEC} or later), whose decoder makes its \
             samples linear and says their colours, and this build has libavcodec {major}"
        ));
    }
    None
}

/// What reads `ProRes` RAW: this source, or, where it cannot be used ([`problem`]), nothing, with
/// why.
#[must_use]
pub fn route(on: bool, major: u32, decoder: bool) -> Route {
    match problem(on, major, decoder) {
        Some(why) => Route::Needs(KNOWN, Some(why)),
        None => Route::Raw(source()),
    }
}

/// The source of the process.
#[must_use]
pub fn source() -> Arc<dyn RawSource> {
    static SOURCE: OnceLock<Arc<dyn RawSource>> = OnceLock::new();
    Arc::clone(SOURCE.get_or_init(|| Arc::new(ProResRaw)))
}

/// A setting with nothing said of it but its id, its name and its kind.
fn spec(id: &str, label: &str, kind: &str) -> SettingSpec {
    SettingSpec {
        id: id.to_owned(),
        label: label.to_owned(),
        kind: kind.to_owned(),
        min: None,
        max: None,
        step: None,
        options: Vec::new(),
        default: None,
        unit: None,
        group: None,
        formats: Vec::new(),
        when: BTreeMap::new(),
    }
}

/// A choice of a list.
fn choice(value: &str, label: &str) -> Choice {
    Choice {
        value: value.to_owned(),
        label: label.to_owned(),
    }
}

/// The temperature that a setting starts from of a frame whose white balance is of `temperature`
/// kelvins (none, 0): within the range of the setting.
fn shot_temperature(temperature: u32) -> f64 {
    if temperature == 0 {
        NO_TEMPERATURE
    } else {
        f64::from(temperature).clamp(TEMPERATURES.0, TEMPERATURES.1)
    }
}

/// The settings of the developing of a clip whose white balance is of `temperature` kelvins (0
/// where the file says none), in the order that they are shown: `white_balance` (`as_shot` or
/// `custom`), `temperature` and `tint` (with a custom white balance), `exposure` (stops),
/// `highlight_recovery`, and `debayer` (`auto`: the direction of least change while a timeline
/// plays and Menon's for a render; `directional`; `menon`), of the whole size only.
#[must_use]
pub fn specs(temperature: u32) -> Vec<SettingSpec> {
    let custom = BTreeMap::from([(
        "white_balance".to_owned(),
        WhenValues(vec![SettingValue::Choice("custom".to_owned())]),
    )]);
    vec![
        SettingSpec {
            options: vec![choice("as_shot", "As Shot"), choice("custom", "Custom")],
            default: Some(SettingValue::Choice("as_shot".to_owned())),
            ..spec("white_balance", "White Balance", "choice")
        },
        SettingSpec {
            min: Some(TEMPERATURES.0),
            max: Some(TEMPERATURES.1),
            step: Some(50.0),
            default: Some(SettingValue::Number(shot_temperature(temperature))),
            unit: Some("K".to_owned()),
            when: custom.clone(),
            ..spec("temperature", "Color Temp", "number")
        },
        SettingSpec {
            min: Some(-TINTS),
            max: Some(TINTS),
            step: Some(1.0),
            default: Some(SettingValue::Number(0.0)),
            when: custom,
            ..spec("tint", "Tint", "number")
        },
        SettingSpec {
            min: Some(-STOPS),
            max: Some(STOPS),
            step: Some(0.1),
            default: Some(SettingValue::Number(0.0)),
            unit: Some("stops".to_owned()),
            ..spec("exposure", "Exposure", "number")
        },
        SettingSpec {
            default: Some(SettingValue::Toggle(false)),
            ..spec("highlight_recovery", "Highlight Recovery", "toggle")
        },
        SettingSpec {
            options: vec![
                choice("auto", "Auto"),
                choice("directional", "Directional"),
                choice("menon", "Menon"),
            ],
            default: Some(SettingValue::Choice("auto".to_owned())),
            ..spec("debayer", "Debayer", "choice")
        },
    ]
}

/// The settings as the file says them, of a white balance of `temperature` kelvins (0 where it
/// says none): as shot, no exposure, highlights cut, the demosaic by what is asked.
#[must_use]
pub fn camera(temperature: u32) -> RawSettings {
    RawSettings(BTreeMap::from([
        (
            "white_balance".to_owned(),
            SettingValue::Choice("as_shot".to_owned()),
        ),
        (
            "temperature".to_owned(),
            SettingValue::Number(shot_temperature(temperature)),
        ),
        ("tint".to_owned(), SettingValue::Number(0.0)),
        ("exposure".to_owned(), SettingValue::Number(0.0)),
        ("highlight_recovery".to_owned(), SettingValue::Toggle(false)),
        (
            "debayer".to_owned(),
            SettingValue::Choice("auto".to_owned()),
        ),
    ]))
}

/// A number among settings, where it is one.
fn number(settings: &RawSettings, id: &str) -> Option<f64> {
    match settings.0.get(id) {
        Some(SettingValue::Number(value)) if value.is_finite() => Some(*value),
        _ => None,
    }
}

/// A choice among settings, where it is one.
fn chosen<'a>(settings: &'a RawSettings, id: &str) -> Option<&'a str> {
    if let Some(SettingValue::Choice(value)) = settings.0.get(id) {
        Some(value.as_str())
    } else {
        None
    }
}

/// How a frame is demosaiced at a tier: the superpixels below the whole size; at it, as the
/// setting `debayer` says, and where it says `auto` or nothing, Menon's for a render (`best`) and
/// the direction of least change else.
#[must_use]
pub fn demosaic_of(settings: &RawSettings, tier: Tier, best: bool) -> Demosaic {
    if tier != Tier::Full {
        return Demosaic::Superpixel;
    }
    match chosen(settings, "debayer") {
        Some("menon") => Demosaic::Menon,
        Some("directional") => Demosaic::Directional,
        _ if best => Demosaic::Menon,
        _ => Demosaic::Directional,
    }
}

/// The chromaticity (x, y) of the locus of Planck at a colour temperature, after the cubic
/// approximation of Kim and others (2002), from 1667 K to 25000 K (a temperature beyond is
/// taken as the nearer end).
#[must_use]
pub fn planckian(temperature: f64) -> [f64; 2] {
    let t = temperature.clamp(1667.0, 25000.0);
    let (t2, t3) = (t * t, t * t * t);
    let x = if t <= 4000.0 {
        -0.266_123_9e9 / t3 - 0.234_358_9e6 / t2 + 0.877_695_6e3 / t + 0.179_910
    } else {
        -3.025_846_9e9 / t3 + 2.107_037_9e6 / t2 + 0.222_634_7e3 / t + 0.240_390
    };
    let (x2, x3) = (x * x, x * x * x);
    let y = if t <= 2222.0 {
        -1.106_381_4 * x3 - 1.348_110_20 * x2 + 2.185_558_32 * x - 0.202_196_83
    } else if t <= 4000.0 {
        -0.954_947_6 * x3 - 1.374_185_93 * x2 + 2.091_370_15 * x - 0.167_488_67
    } else {
        3.081_758_0 * x3 - 5.873_386_70 * x2 + 3.751_129_97 * x - 0.370_014_83
    };
    [x, y]
}

/// (x, y) as CIE 1960 (u, v).
fn uv_of(xy: [f64; 2]) -> [f64; 2] {
    let [x, y] = xy;
    let under = -2.0 * x + 12.0 * y + 3.0;
    [4.0 * x / under, 6.0 * y / under]
}

/// CIE 1960 (u, v) as (x, y).
fn xy_of(uv: [f64; 2]) -> [f64; 2] {
    let [u, v] = uv;
    let under = 2.0 * u - 8.0 * v + 4.0;
    [3.0 * u / under, 2.0 * v / under]
}

/// The chromaticity (x, y) of a white of a colour temperature and a tint: on the locus of Planck
/// ([`planckian`]) at the temperature, moved across it in CIE 1960 (u, v) by the tint over
/// `TINT_SCALE`, a positive tint to the side of green (a white that is greener, which the
/// picture is made more magenta to make neutral). Our own scale, after no one's.
#[must_use]
pub fn white_of(temperature: f64, tint: f64) -> [f64; 2] {
    let t = temperature.clamp(1667.0, 25000.0);
    let here = uv_of(planckian(t));
    // The direction of the locus, by a kelvin toward the end that is not passed.
    let (from, to) = if t < 25000.0 {
        (here, uv_of(planckian(t + 1.0)))
    } else {
        (uv_of(planckian(t - 1.0)), here)
    };
    let along = [to[0] - from[0], to[1] - from[1]];
    let length = along[0].hypot(along[1]);
    if length == 0.0 || !length.is_finite() {
        return xy_of(here);
    }
    let mut across = [-along[1] / length, along[0] / length];
    if across[1] < 0.0 {
        across = [-across[0], -across[1]];
    }
    let distance = tint / TINT_SCALE;
    xy_of([
        here[0] + across[0] * distance,
        here[1] + across[1] * distance,
    ])
}

/// The gains of red, green (1) and blue that make neutral a white of `temperature` kelvins and
/// `tint`, of a frame whose matrix to XYZ under D65 is `matrix` and which was shot with the gains
/// `as_shot` under a white of `shot` kelvins (0 where it says none, taken as D65's): our own
/// design (see the head of this module). None where the matrix has no inverse, or the gains would
/// not be positive numbers.
#[must_use]
pub fn gains_for(
    matrix: &Matrix,
    as_shot: [f32; 3],
    shot: u32,
    temperature: f64,
    tint: f64,
) -> Option<[f32; 3]> {
    let shot_white = if shot == 0 {
        colour::D65
    } else {
        white_of(f64::from(shot), 0.0)
    };
    let to_d65 = colour::adapted(colour::white(shot_white), colour::white(colour::D65));
    let back = colour::inverse(matrix)?;
    // The balanced colours of the camera of a white, as the frame was balanced.
    let seen = |xy: [f64; 2]| colour::apply(&back, colour::apply(&to_d65, colour::white(xy)));
    let wanted = seen(white_of(temperature, tint));
    let shot_seen = seen(shot_white);
    let mut gains = [1.0_f32; 3];
    for (channel, gain) in gains.iter_mut().enumerate() {
        let moved = (wanted[1] / wanted[channel]) / (shot_seen[1] / shot_seen[channel]);
        let value = f64::from(as_shot[channel]) / f64::from(as_shot[1]) * moved;
        if value.is_finite() && value > 0.0 {
            *gain = value as f32;
        } else {
            return None;
        }
    }
    gains[1] = 1.0;
    Some(gains)
}

/// The gains of the white balance that settings say, of a frame of `sensor` whose white balance
/// is of `temperature` kelvins: those of the file unless the white balance is `custom`, and then
/// those of [`gains_for`] of the temperature (that of the file where none is set) and the tint (0
/// where none is set), within their ranges; those of the file where they cannot be found.
#[must_use]
pub fn gains_of(sensor: &Sensor, temperature: u32, settings: &RawSettings) -> [f32; 3] {
    if chosen(settings, "white_balance") != Some("custom") {
        return sensor.as_shot;
    }
    let CameraColour::ToXyzD65(matrix) = &sensor.colour else {
        return sensor.as_shot;
    };
    let wanted = number(settings, "temperature")
        .unwrap_or_else(|| shot_temperature(temperature))
        .clamp(TEMPERATURES.0, TEMPERATURES.1);
    let tint = number(settings, "tint").unwrap_or(0.0).clamp(-TINTS, TINTS);
    gains_for(matrix, sensor.as_shot, temperature, wanted, tint).unwrap_or(sensor.as_shot)
}

/// How a frame of `sensor` (whose white balance is of `temperature` kelvins) is developed with
/// `settings` at `tier`, for a render or not (`best`): the gains of [`gains_of`], the exposure in
/// stops (within ±5), the highlights recovered where `highlight_recovery` is on and cut else, and
/// the demosaic of [`demosaic_of`].
///
/// # Errors
/// The matrix of the sensor cannot be made that of the developing.
pub fn develop_of(
    sensor: &Sensor,
    temperature: u32,
    settings: &RawSettings,
    tier: Tier,
    best: bool,
) -> Result<Develop, MediaError> {
    let gains = gains_of(sensor, temperature, settings);
    let stops = number(settings, "exposure")
        .unwrap_or(0.0)
        .clamp(-STOPS, STOPS);
    let highlights = if matches!(
        settings.0.get("highlight_recovery"),
        Some(SettingValue::Toggle(true))
    ) {
        Highlights::Recover
    } else {
        Highlights::Clip
    };
    Develop::with(
        sensor,
        gains,
        stops as f32,
        highlights,
        demosaic_of(settings, tier, best),
    )
    .map_err(|error| refused(&error.to_string()))
}

/// The colours of a developed frame: linear light in the primaries of BT.2020.
#[must_use]
pub fn developed_colour() -> RawColor {
    RawColor {
        gamut: Some("rec2020".to_owned()),
        gamma: Some("linear".to_owned()),
        ocio: Some("Linear Rec.2020".to_owned()),
    }
}

/// The source.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProResRaw;

/// What this source says of a file, its first frame, and the decoder that decoded it.
type Probed = (RawFacts, Undeveloped, VideoDecoder);

/// What a file holds, as this source says it, and its first frame: the facts of libav, the
/// picture of the size that is left of the crop of its first frame, in 16 bits; its two tiers,
/// the settings of its developing with the temperature of its first frame, and no sound (which
/// libav reads, as of any `QuickTime` file).
fn probed(path: &Path) -> Result<Probed, MediaError> {
    let mut facts = crate::probe::libav_facts(path)?;
    let mut decoder = VideoDecoder::open(path, Hardware::Off)?;
    let first = undeveloped(decoder.decoded_at(0)?.raw())?;
    let area = clavilux_raw::develop::area_of(&first.mosaic, &first.sensor)
        .map_err(|error| refused(&error.to_string()))?;
    let video = facts.video.as_mut().ok_or(MediaError::NoVideo)?;
    video.width = area.width;
    video.height = area.height;
    video.bits = 16;
    CODEC.clone_into(&mut video.codec);
    let (rate, duration) = (video.rate, facts.duration);
    let frames = if duration.ticks > 0 {
        clavilux_model::span::media_frame(duration.ticks - 1, rate, duration) + 1
    } else {
        0
    };
    let (half_width, half_height) =
        Demosaic::Superpixel.size(area.width as usize, area.height as usize);
    let sizes = vec![
        (Tier::Full, area.width, area.height),
        (Tier::Half, half_width as u32, half_height as u32),
    ];
    let mut metadata = BTreeMap::new();
    metadata.insert(
        "decoder".to_owned(),
        format!("FFmpeg prores_raw, libavcodec {}", avcodec_major()),
    );
    if first.temperature > 0 {
        metadata.insert(
            "white_balance_temperature".to_owned(),
            first.temperature.to_string(),
        );
    }
    let [red, _, blue] = first.sensor.as_shot;
    metadata.insert("white_balance_red".to_owned(), red.to_string());
    metadata.insert("white_balance_blue".to_owned(), blue.to_string());
    metadata.insert("gain".to_owned(), first.sensor.gain.to_string());
    let raw = RawFacts {
        facts,
        source: ID.to_owned(),
        format: CODEC.to_owned(),
        frames,
        sizes,
        pixels: vec![RawPixels::RgbaF16],
        sound: None,
        metadata,
        settings: specs(first.temperature),
        camera: camera(first.temperature),
        sidecar: None,
        targets: Vec::new(),
    };
    Ok((raw, first, decoder))
}

impl RawSource for ProResRaw {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        NAME
    }

    /// None: its files are found by what they hold ([`crate::raw::Registry::route_media`]).
    fn extensions(&self) -> Vec<String> {
        Vec::new()
    }

    fn probe(&self, path: &Path) -> Result<RawFacts, MediaError> {
        Ok(probed(path)?.0)
    }

    fn open(&self, path: &Path) -> Result<Box<dyn RawClip>, MediaError> {
        let (facts, first, decoder) = probed(path)?;
        Ok(Box::new(Clip {
            path: path.to_owned(),
            facts,
            decoder: Mutex::new(Some(decoder)),
            kept: Mutex::new(vec![(0, first)]),
        }))
    }
}

/// A file of `ProRes` RAW, open: its decoder, opened when a frame is first decoded, and the frames
/// decoded last.
struct Clip {
    path: PathBuf,
    facts: RawFacts,
    decoder: Mutex<Option<VideoDecoder>>,
    kept: Mutex<Vec<(i64, Undeveloped)>>,
}

/// A lock, through the poison of a thread that panicked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Clip {
    /// The frame `frame`, decoded: kept, or decoded now (one at a time, by the decoder of the
    /// clip) and kept.
    fn undeveloped(&self, frame: i64, cancel: Option<&Cancel>) -> Result<Undeveloped, MediaError> {
        let found = lock(&self.kept)
            .iter()
            .find(|(at, _)| *at == frame)
            .map(|(_, kept)| kept.clone());
        if let Some(found) = found {
            return Ok(found);
        }
        if cancel.is_some_and(Cancel::is_cancelled) {
            return Err(MediaError::Cancelled);
        }
        let made = {
            let mut decoder = lock(&self.decoder);
            if decoder.is_none() {
                *decoder = Some(VideoDecoder::open(&self.path, Hardware::Off)?);
            }
            let decoded = decoder
                .as_mut()
                .map(|decoder| decoder.decoded_at(frame))
                .ok_or(MediaError::NoVideo)??;
            undeveloped(decoded.raw())?
        };
        let mut kept = lock(&self.kept);
        kept.retain(|(at, _)| *at != frame);
        kept.push((frame, made.clone()));
        while kept.len() > 1
            && (kept.len() > KEPT
                || kept
                    .iter()
                    .map(|(_, raw)| std::mem::size_of_val(raw.mosaic.samples.as_slice()))
                    .sum::<usize>()
                    > MOSAIC_BYTES)
        {
            kept.remove(0);
        }
        Ok(made)
    }
}

impl RawClip for Clip {
    fn facts(&self) -> &RawFacts {
        &self.facts
    }

    fn frame(&self, request: &RawRequest<'_>) -> Result<RawFrame, MediaError> {
        if !(0..self.facts.frames).contains(&request.frame) {
            return Err(MediaError::OutOfRange {
                frame: request.frame,
                last: Some(self.facts.frames - 1),
            });
        }
        if self.facts.size(request.tier).is_none() {
            return Err(MediaError::Unsupported(format!(
                "the clip is not developed at {}",
                request.tier.name()
            )));
        }
        if !self.facts.pixels.contains(&request.pixels) {
            return Err(MediaError::Unsupported(format!(
                "the clip is not developed in {}",
                request.pixels.name()
            )));
        }
        if let Some(target) = request.target {
            return Err(MediaError::Unsupported(format!(
                "the clip is not developed to {target}"
            )));
        }
        let undeveloped = self.undeveloped(request.frame, request.cancel)?;
        let develop = develop_of(
            &undeveloped.sensor,
            undeveloped.temperature,
            request.settings,
            request.tier,
            request.best,
        )?;
        let picture = NativePicture::of_mosaic(
            request.frame,
            RawMosaic {
                mosaic: undeveloped.mosaic,
                sensor: undeveloped.sensor,
                develop,
            },
        )?;
        Ok(RawFrame {
            picture,
            tier: request.tier,
            color: developed_colour(),
        })
    }

    fn audio(
        &self,
        start: i64,
        frames: u32,
        cancel: Option<&Cancel>,
    ) -> Result<RawAudio, MediaError> {
        let _ = (start, frames, cancel);
        Err(MediaError::Unsupported(
            "the sound of ProRes RAW is read through libav, as that of any QuickTime file".into(),
        ))
    }
}

#[cfg(test)]
#[path = "prores_raw_tests.rs"]
mod tests;
