//! The colours of a photograph made those of the engine: from what its ICC profile says (or, of
//! HEIF and AVIF without one, what their numbers of H.273 say; of a still that says nothing,
//! sRGB) into linear light of the primaries of BT.2020, in floats ([`WORKING`]), with `moxcms`.
//!
//! # Why linear BT.2020
//!
//! It is a space of the catalogue of colour management ("Rec.2020 Linear", the OCIO space
//! `Linear Rec.2020`), so that a photograph comes into the pipeline as any media does, by the
//! input transform of the space that it says it is in; its white is D65, as that of sRGB, Display
//! P3 and Adobe RGB, so that what is neutral in them stays neutral without an adaptation that
//! OCIO would have to undo; its primaries hold the gamuts of those three; and in linear floats
//! nothing of 16 bits or of floats is lost, and a colour beyond its gamut is a value below 0
//! rather than one cut off.

use columbina_model::{Gamma, Gamut, InputSpace};
use moxcms::{
    ColorProfile, DataColorSpace, Layout, RenderingIntent, ToneReprCurve, TransformExecutor,
    TransformOptions,
};

use super::{Channels, Codes, Pixels, Samples, Still};
use crate::MediaError;

/// The space that [`working`] makes a still's colours in: linear light of the primaries and the
/// white (D65) of BT.2020.
pub const WORKING: InputSpace = InputSpace {
    gamut: Gamut::Rec2020,
    gamma: Gamma::Linear,
};

/// How many rows are converted at a time, so that a large still is not copied whole into floats
/// before it is converted.
const ROWS: usize = 64;

/// A still's pixels in [`WORKING`]: R, G, B and alpha a pixel, alpha as it was (straight), 1
/// where the still has none. Its colours are taken from its ICC profile where it has one of its
/// kind of pixels (of R'G'B' for colour, of grey for grey); else from what a still of HEIF or
/// AVIF says (its primaries and its transfer); else as sRGB, which is what a JPEG, a PNG, a TIFF
/// or a WebP that says nothing is, but for one of floats, which is linear light of the primaries
/// of sRGB. The perceptual intent of the profile is used (the same as the colorimetric one of
/// the profiles of a matrix and curves, as those of sRGB, Display P3 and Adobe RGB are).
///
/// # Errors
/// [`MediaError::Decode`]: its colours cannot be converted (its pixels do not hold as many
/// samples as its size says).
pub fn working(still: &Still) -> Result<Pixels, MediaError> {
    let pixels = &still.pixels;
    let channels = pixels.channels.count();
    let count = pixels.width as usize * pixels.height as usize;
    if pixels.samples.len() != count * channels {
        return Err(MediaError::Decode(format!(
            "{} samples for {}×{} pixels of {channels}",
            pixels.samples.len(),
            pixels.width,
            pixels.height
        )));
    }
    let source = source_profile(still);
    let target = linear_rec2020();
    let layout = match pixels.channels {
        Channels::Gray => Layout::Gray,
        Channels::GrayAlpha => Layout::GrayAlpha,
        Channels::Rgb => Layout::Rgb,
        Channels::Rgba => Layout::Rgba,
    };
    // In floats throughout, and where the curves of both profiles are functions (as those of
    // the profiles of a matrix and curves are), by those functions rather than by tables, so
    // that floats beyond 0..1 (of a TIFF of floats) and beyond the gamut are kept.
    let options = TransformOptions {
        rendering_intent: RenderingIntent::Perceptual,
        prefer_fixed_point: false,
        allow_extended_range_rgb_xyz: true,
        ..TransformOptions::default()
    };
    let transform = source
        .create_transform_f32(layout, &target, Layout::Rgba, options)
        .map_err(|error| {
            MediaError::Decode(format!("its colours cannot be converted: {error:?}"))
        })?;
    let row = (pixels.width as usize).max(1);
    let mut out = vec![0_f32; count * 4];
    let mut input = Vec::with_capacity(row * ROWS * channels);
    for (block, into) in out.chunks_mut(row * ROWS * 4).enumerate() {
        let first = block * row * ROWS * channels;
        let length = into.len() / 4 * channels;
        input.clear();
        input.extend((first..first + length).map(|at| pixels.samples.unit(at)));
        transform.transform(&input, into).map_err(|error| {
            MediaError::Decode(format!("its colours cannot be converted: {error:?}"))
        })?;
        // Alpha as it was, and 1 where there is none.
        for (pixel, read) in into.chunks_exact_mut(4).zip(input.chunks_exact(channels)) {
            pixel[3] = if pixels.channels.has_alpha() {
                read[channels - 1]
            } else {
                1.0
            };
        }
    }
    Ok(Pixels {
        width: pixels.width,
        height: pixels.height,
        channels: Channels::Rgba,
        samples: Samples::F32(out),
    })
}

/// The profile that a still's colours are in (see [`working`]).
fn source_profile(still: &Still) -> ColorProfile {
    let gray = matches!(still.pixels.channels, Channels::Gray | Channels::GrayAlpha);
    let wanted = if gray {
        DataColorSpace::Gray
    } else {
        DataColorSpace::Rgb
    };
    if let Some(profile) = still
        .icc
        .as_deref()
        .and_then(|icc| ColorProfile::new_from_slice(icc).ok())
        .filter(|profile| profile.color_space == wanted)
    {
        return profile;
    }
    if let Some(profile) = still.codes.and_then(of_codes) {
        if !gray {
            return profile;
        }
    }
    let float = matches!(still.pixels.samples, Samples::F32(_));
    if gray {
        let mut profile = ColorProfile::new_gray_with_gamma(1.0);
        profile.gray_trc = Some(if float { linear() } else { srgb_curve() });
        profile
    } else if float {
        with_curve(ColorProfile::new_srgb(), &linear())
    } else {
        ColorProfile::new_srgb()
    }
}

/// The profile that numbers of H.273 say, where they say primaries of a gamut that is known and
/// a transfer that a curve can be: the primaries of sRGB (and BT.709), BT.2020, DCI-P3 and P3 of
/// D65, and the transfers of sRGB, BT.709 (and BT.601 and BT.2020), linear light and the powers
/// of 2.2 and 2.8. An unspecified number is taken as that of sRGB.
fn of_codes(codes: Codes) -> Option<ColorProfile> {
    let profile = match codes.primaries {
        1 | 2 => ColorProfile::new_srgb(),
        9 => ColorProfile::new_bt2020(),
        11 => ColorProfile::new_dci_p3(),
        12 => ColorProfile::new_display_p3(),
        _ => return None,
    };
    let curve = match codes.transfer {
        2 | 13 => srgb_curve(),
        1 | 6 | 14 | 15 => bt709_curve(),
        8 => linear(),
        4 => ToneReprCurve::Parametric(vec![2.2]),
        5 => ToneReprCurve::Parametric(vec![2.8]),
        _ => return None,
    };
    Some(with_curve(profile, &curve))
}

/// Linear light of the primaries and the white of BT.2020: [`WORKING`].
fn linear_rec2020() -> ColorProfile {
    with_curve(ColorProfile::new_bt2020(), &linear())
}

/// A profile of RGB with `curve` for each of R, G and B. What it said of its transfer in the
/// numbers of H.273 (as `moxcms` makes those of sRGB and the P3s) is taken away, since `moxcms`
/// follows those numbers before its curves.
fn with_curve(mut profile: ColorProfile, curve: &ToneReprCurve) -> ColorProfile {
    profile.red_trc = Some(curve.clone());
    profile.green_trc = Some(curve.clone());
    profile.blue_trc = Some(curve.clone());
    profile.cicp = None;
    profile
}

/// The curve of linear light.
fn linear() -> ToneReprCurve {
    ToneReprCurve::Parametric(vec![1.0])
}

/// The curve of sRGB (IEC 61966-2-1), as a parametric curve of ICC (type 4): `((x + 0.055) /
/// 1.055)^2.4` from 0.04045, `x / 12.92` below.
fn srgb_curve() -> ToneReprCurve {
    ToneReprCurve::Parametric(vec![2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045])
}

/// The inverse of the camera curve of BT.709 (the same of BT.601 and BT.2020), as a parametric
/// curve of ICC (type 4): `((x + 0.099) / 1.099)^(1 / 0.45)` from 0.081, `x / 4.5` below.
fn bt709_curve() -> ToneReprCurve {
    ToneReprCurve::Parametric(vec![
        1.0 / 0.45,
        1.0 / 1.099,
        0.099 / 1.099,
        1.0 / 4.5,
        0.081,
    ])
}
