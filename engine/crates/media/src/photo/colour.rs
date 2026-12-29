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

use clavilux_model::{Gamma, Gamut, InputSpace};
use moxcms::{
    ColorProfile, DataColorSpace, Layout, RenderingIntent, ToneReprCurve, TransformOptions,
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
    let count = pixels.width as usize * pixels.height as usize;
    let mut out = vec![0_f32; count * 4];
    convert(still, |first, block| {
        out[first..first + block.len()].copy_from_slice(block);
    })?;
    Ok(Pixels {
        width: pixels.width,
        height: pixels.height,
        channels: Channels::Rgba,
        samples: Samples::F32(out),
    })
}

/// A still's pixels in [`WORKING`] as [`working`] makes them, as half floats (IEEE 754
/// binary16, the nearest, ties to even; beyond the largest half, infinity): R, G, B and alpha a
/// pixel, row after row, `width · height · 4` of them. They are made a block of rows at a time,
/// so that a large still is never held in floats of 32 bits whole, as a picture of the card
/// takes it ([`crate::PictureFormat::RgbaF16`]).
///
/// # Errors
/// As [`working`].
pub fn working_halves(still: &Still) -> Result<Vec<u16>, MediaError> {
    let pixels = &still.pixels;
    let count = pixels.width as usize * pixels.height as usize;
    let mut out = vec![0_u16; count * 4];
    convert(still, |first, block| {
        for (half, value) in out[first..first + block.len()].iter_mut().zip(block) {
            *half = crate::native::half_of(*value);
        }
    })?;
    Ok(out)
}

/// Convert a still's colours into [`WORKING`] a block of rows at a time, giving `put` where
/// the block's first value is among the `width · height · 4` values of the whole, and the
/// block: R, G, B and alpha a pixel.
fn convert(still: &Still, mut put: impl FnMut(usize, &[f32])) -> Result<(), MediaError> {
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
    let hdr = still.codes.filter(|codes| {
        matches!(codes.transfer, 16 | 18)
            && matches!(pixels.channels, Channels::Rgb | Channels::Rgba)
            && still
                .icc
                .as_deref()
                .and_then(|bytes| ColorProfile::new_from_slice(bytes).ok())
                .is_none_or(|profile| profile.color_space != DataColorSpace::Rgb)
    });
    let source = if let Some(codes) = hdr {
        of_codes(Codes {
            transfer: 8,
            ..codes
        })
        .ok_or_else(|| MediaError::Unsupported("unknown HDR photo primaries".into()))?
    } else {
        source_profile(still)
    };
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
    let block_pixels = row * ROWS;
    let mut input = Vec::with_capacity(block_pixels * channels);
    let mut into = vec![0_f32; block_pixels * 4];
    let mut done = 0;
    while done < count {
        let taken = block_pixels.min(count - done);
        let first = done * channels;
        let length = taken * channels;
        input.clear();
        input.extend((first..first + length).map(|at| pixels.samples.unit(at)));
        if let Some(codes) = hdr {
            for pixel in input.chunks_exact_mut(channels) {
                linearize_hdr(pixel, codes);
            }
        }
        let into = &mut into[..taken * 4];
        transform.transform(&input, into).map_err(|error| {
            MediaError::Decode(format!("its colours cannot be converted: {error:?}"))
        })?;
        // Alpha as it was, and 1 where there is none.
        for (pixel, read) in into
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(input.chunks_exact(channels))
        {
            pixel[3] = if pixels.channels.has_alpha() {
                read[channels - 1]
            } else {
                1.0
            };
        }
        put(done * 4, into);
        done += taken;
    }
    Ok(())
}

fn linearize_hdr(pixel: &mut [f32], codes: Codes) {
    let rgb = [pixel[0], pixel[1], pixel[2]].map(|v| f64::from(v.clamp(0.0, 1.0)));
    let nits = if codes.transfer == 16 {
        rgb.map(|v| {
            let p = v.powf(32.0 / 2523.0);
            10_000.0
                * ((p - 3424.0 / 4096.0).max(0.0) / (2413.0 / 128.0 - 2392.0 / 128.0 * p))
                    .powf(16384.0 / 2610.0)
        })
    } else {
        // HLG at its 1000 nit reference display, as in the viewer.
        let scene = rgb.map(|v| {
            if v <= 0.5 {
                v * v / 3.0
            } else {
                (((v - 0.559_910_73) / 0.178_832_77).exp() + 0.284_668_92) / 12.0
            }
        });
        let gain = 1000.0 * (0.2627 * scene[0] + 0.6780 * scene[1] + 0.0593 * scene[2]).powf(0.2);
        scene.map(|v| v * gain)
    };
    // PQ spans at most 10,000 nits, HLG at most 1,000. The transform consumes f32.
    #[allow(clippy::cast_possible_truncation)]
    pixel[..3].copy_from_slice(&nits.map(|v| (v / 203.0) as f32));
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
pub(super) fn linear_rec2020() -> ColorProfile {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photo::{Format, Orientation};

    /// A still of 8 bits of R'G'B', 3 wide and `height` high, of colours that change down and
    /// across.
    fn still(height: u32) -> Still {
        let samples = (0..3 * height as usize * 3)
            .map(|at| u8::try_from((at * 37) % 256).unwrap())
            .collect();
        Still {
            format: Format::Png,
            pixels: Pixels {
                width: 3,
                height,
                channels: Channels::Rgb,
                samples: Samples::U8(samples),
            },
            bits: 8,
            orientation: Orientation::UPRIGHT,
            icc: None,
            codes: None,
            exif: None,
        }
    }

    #[test]
    fn the_halves_of_a_still_are_its_floats_each_made_the_nearest_half() {
        // Two blocks of rows whole, and a part of a third.
        let still = still(2 * u32::try_from(ROWS).unwrap() + 2);
        let floats = working(&still).unwrap();
        let Samples::F32(floats) = floats.samples else {
            panic!("floats")
        };
        let halves = working_halves(&still).unwrap();
        assert_eq!(halves.len(), floats.len());
        for (at, (half, float)) in halves.iter().zip(&floats).enumerate() {
            assert_eq!(*half, crate::native::half_of(*float), "{at}");
        }
        // Opaque: alpha is 1.
        assert!(halves
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 0x3c00));
    }

    #[test]
    fn a_still_whose_samples_are_short_is_refused_alike() {
        let mut short = still(4);
        if let Samples::U8(samples) = &mut short.pixels.samples {
            samples.pop();
        }
        assert!(working(&short).is_err());
        assert!(working_halves(&short).is_err());
    }
}
