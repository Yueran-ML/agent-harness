//! The effects of a photo as operations of colour (photo plan L1, and L6 for camera raw): the
//! sharpening and noise reduction of Lightroom's Detail panel, done before the grade
//! ([`detail_ops`]), and the post-crop vignetting and grain of its Effects panel, done after it
//! ([`finish_ops`]), as Lightroom orders its panels. On the card they are `photo_effects.wgsl`
//! ([`LIBRARY`]); here the same maths on the processor, line for line ([`sharpen`],
//! [`luminance_noise`], [`colour_noise`], [`vignette`], [`grain`]), the reference that the card is
//! held to.
//!
//! They work on R'G'B' of the space that grades are done in, 0 black and 1 white, values beyond
//! kept, as every operation of a grade does; luma is by the weights of that space
//! ([`detail_ops_with_luma`]; [`detail_ops`] takes those of BT.709, the grades' at first). A group
//! that is none, or whose amount is 0, makes no operation, so that a photo without effects is
//! drawn as it was, to the bit.
//!
//! # Detail
//!
//! Each reads the colour that comes into it about each pixel, through Gaussians (neighbourhoods,
//! `color.rs`). A difference of a pixel and what is about it is taken of both kept in half floats,
//! as the textures of neighbourhoods keep them, less [`STEPS`] steps of half floats either way, as
//! the Blur palette takes its detail (`grade::blur`): so a flat field or a slow gradient has none,
//! and is left as it is, to the bit. In the order they are done (noise first, so that sharpening
//! does not sharpen what is taken away):
//!
//! 1. **Luminance noise reduction**, coring at two scales: of the luma `Y` of the pixel, `F` of its
//!    fine Gaussian ([`NOISE_FINE`]) and `C` of its coarse one ([`NOISE_COARSE`]), the finest
//!    detail `Y − F` and the middle detail `F − C` are each kept by `smoothstep(t, 2t, |detail|)`,
//!    `t = `[`NOISE_THRESHOLD`]` · Luminance · (1 − `[`NOISE_DETAIL`]` · Luminance Detail)`;
//!    Luminance Contrast gives back that share of the middle detail cored (the contrast of the
//!    larger blobs). What luma loses is taken from R, G and B alike.
//! 2. **Color noise reduction**: the colour of the pixel beside its luma (its luma is kept) is
//!    replaced by that of the colour about it through a Gaussian of `1 + 6 · Color` pixels
//!    ([`COLOUR_SIGMA`], [`COLOUR_REACH`]), mixed by Color Smoothness with that through one
//!    [`COLOUR_WIDE`] times as wide (the low frequencies of mottling), and by Color Detail back
//!    towards its own where the luma about it is [`EDGE_LOW`] to [`EDGE_HIGH`] from its own (an
//!    edge, whose colour is not to bleed). A Color below [`COLOUR_FADE`] replaces that share of it.
//! 3. **Sharpening**, an unsharp mask of luma: the detail `e` of the luma of the pixel against a
//!    Gaussian of Radius is added to R, G and B times Amount, and at an edge (where `|e|` is from
//!    [`HALO_LOW`] to [`HALO_HIGH`]) times no more than `1 − `[`HALO_SHARE`]` · (1 − Detail)`, so
//!    that a low Detail holds back the halos of strong edges; and, of Masking `m`, times
//!    `smoothstep(0.1 m, 0.15 m, |e|)` ([`MASK_LOW`], [`MASK_HIGH`]), which keeps it to the
//!    edges, and at 0 sharpens the whole picture.
//!
//! # Effects
//!
//! Each reads where the pixel lies (`colour_window_at`: in the upright picture of the whole, as a
//! grade's windows read it) and takes it to the crop ([`FinishGeometry`]), so that a part of the
//! photo drawn alone (a tile of an export, the part that a view shows) is that part of the photo
//! drawn whole.
//!
//! 4. **Post-crop vignetting**: of the point `c` of the crop, from −1 to 1 each way, the reach `r`
//!    is a superellipse through the middles of the crop's sides: an ellipse at a Roundness of 0,
//!    towards the crop's rectangle below it (its power doubled [`SQUARENESS`] times at −1), and
//!    towards a circle of the ellipse's area above it (the circle at 1). Its strength `e` is
//!    `Amount · smoothstep(Midpoint − Feather / 2, Midpoint + Feather / 2, r)`. Below 0 it darkens:
//!    each channel `x` (Highlight Priority), or the whole colour by its largest channel (Color
//!    Priority, which so keeps hue and saturation), is multiplied by `1 + e · (1 − h · k)`, `h`
//!    Highlights and `k = smoothstep(`[`HIGHLIGHT_KNEE`]`, 1, x)`, which keeps the highlights.
//!    Above 0 it lightens by `(1 + e) / (1 + e · x)`, which keeps white. Paint Overlay mixes
//!    towards black, or white, by `|e|`.
//! 5. **Grain**: value noise of cells of `0.5 + 3.5 · Size` pixels of the output ([`GRAIN_LEAST`],
//!    [`GRAIN_REACH`]) at the place of the pixel on the output, of two octaves (the second of cells
//!    half as large, weighed by Roughness, the spread of the two kept that of one), times
//!    `0.08 · Amount` ([`GRAIN_AMPLITUDE`]), added to R, G and B alike. Where a pixel drawn
//!    covers more than a grain (`scale · cell` below 1, a photo drawn `scale` times as large), it
//!    is times that, as the grains that the pixel covers average out. It is of the output's pixels,
//!    and does not move as the photo is drawn smaller or in tiles.
//!
//! # Units
//!
//! The reach of a neighbourhood is said in pixels of the reference frame
//! ([`REFERENCE_HEIGHT`](crate::color::REFERENCE_HEIGHT)), which the compositor multiplies by the
//! [`units`](crate::Part::units) of the part of the picture drawn: for a photo, that frame is its
//! picture's shorter side made 1080 pixels, so that noise reduction reaches as far on the photo
//! at any size of drawing, at any level of its pyramid and in any tile. Sharpening's Radius is of
//! pixels of the picture at its own size, as Lightroom's is: the caller makes it pixels of the
//! reference frame ([`reference_pixels`]: `σ_ref = σ_px · 1080 / shorter side`, by the units of
//! the picture at its own size), and the compositor's units make it again that many pixels of the
//! picture at its own size, and half as many at each coarser level.
//!
//! Lightroom publishes none of these numbers: the shapes are those of its manual, and the
//! constants are guesses, kept here in one place, to be set against it.

#![allow(
    clippy::many_single_char_names,
    reason = "the maths of the shader, line for line, in the short names of its formulas"
)]

use crate::color::{Filter, Neighbourhood};
use crate::grade::maths::{smoothstep, Params, Rgb};
use crate::grade::REC709_LUMA;
use crate::neighbourhood::half;
use crate::ColorOp;

/// The maths of the operations on the card: functions named `photo_effects_…` and constants
/// named `PHOTO_EFFECTS_…`, put once into a program however many of the operations it has.
pub const LIBRARY: &str = include_str!("photo_effects.wgsl");

/// How many steps of half floats a difference of a pixel and what is about it leaves out either
/// way, as the Blur palette's detail does: a card that rounds what it writes towards 0 keeps a
/// flat field a step off in the texture of a neighbourhood, and each pass of its filter may take
/// another step off.
pub const STEPS: f32 = 3.0;
/// The detail of luma from which sharpening takes a pixel for one at an edge, which Detail holds
/// back.
pub const HALO_LOW: f32 = 0.02;
/// The detail of luma from which a pixel is wholly at an edge.
pub const HALO_HIGH: f32 = 0.1;
/// How much of its Amount at most an edge is not sharpened by at a Detail of 0: it is sharpened
/// by no more than `1 − HALO_SHARE · (1 − Detail)`.
pub const HALO_SHARE: f32 = 0.7;
/// Where the band of Masking `m` begins, times `m`: detail of luma below it is not sharpened.
pub const MASK_LOW: f32 = 0.1;
/// Where the band of Masking `m` ends, times `m`: detail above it is sharpened wholly.
pub const MASK_HIGH: f32 = 0.15;
/// The standard deviation of the fine Gaussian of luminance noise reduction, in pixels of the
/// reference frame.
pub const NOISE_FINE: f32 = 1.0;
/// The standard deviation of its coarse Gaussian.
pub const NOISE_COARSE: f32 = 3.0;
/// The threshold of coring at a Luminance of 1 and a Luminance Detail of 0: detail of luma below
/// it is taken away, and above twice it kept.
pub const NOISE_THRESHOLD: f32 = 0.04;
/// How much of the threshold a Luminance Detail of 1 takes away.
pub const NOISE_DETAIL: f32 = 0.5;
/// The standard deviation of the Gaussian of colour noise reduction, in pixels of the reference
/// frame, at a Color of 0.
pub const COLOUR_SIGMA: f32 = 1.0;
/// What a Color of 1 adds to it.
pub const COLOUR_REACH: f32 = 6.0;
/// How many times as wide the Gaussian of Color Smoothness is.
pub const COLOUR_WIDE: f32 = 3.0;
/// The Color below which the colour is replaced by that share of it.
pub const COLOUR_FADE: f32 = 0.1;
/// The difference of the luma about a pixel and its own from which Color Detail takes it for one
/// at an edge.
pub const EDGE_LOW: f32 = 0.02;
/// The difference from which a pixel is wholly at an edge.
pub const EDGE_HIGH: f32 = 0.08;
/// The value from which a darkening vignette keeps the highlights, by Highlights.
pub const HIGHLIGHT_KNEE: f32 = 0.5;
/// How many times the power of the shape of a vignette is doubled at a Roundness of −1: from an
/// ellipse's 2 to 32, nearly the crop's rectangle.
pub const SQUARENESS: f32 = 4.0;
/// The size of the cells of grain at a Size of 0, in pixels of the output.
pub const GRAIN_LEAST: f32 = 0.5;
/// What a Size of 1 adds to it.
pub const GRAIN_REACH: f32 = 3.5;
/// How far a grain of an Amount of 1 moves luma, at most, of one octave.
pub const GRAIN_AMPLITUDE: f32 = 0.08;

/// The style of a vignette that darkens as an exposure would, keeping the highlights
/// ([`VignetteParams::style`]); any number that is not another style is this one.
pub const HIGHLIGHT_PRIORITY: u32 = 0;
/// The style of a vignette that keeps hue and saturation.
pub const COLOUR_PRIORITY: u32 = 1;
/// The style of a vignette that mixes towards black, or white.
pub const PAINT_OVERLAY: u32 = 2;

/// Sharpening and noise reduction: Lightroom's Detail panel, which [`detail_ops`] does before the
/// grade.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Detail {
    /// Sharpening: Amount (0 to 1.5, Lightroom's 0 to 150), Radius, Detail and Masking (each 0 to
    /// 1). Radius is in pixels of the reference frame: the model's 0.5 to 3 pixels of the picture
    /// made so by [`reference_pixels`].
    pub sharpen: Option<[f32; 4]>,
    /// Noise reduction: Luminance, Luminance Detail, Luminance Contrast, Color, Color Detail and
    /// Color Smoothness, each 0 to 1 (Lightroom's 0 to 100).
    pub noise: Option<[f32; 6]>,
}

/// Post-crop vignetting and grain: Lightroom's Effects panel, which [`finish_ops`] does after the
/// grade.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Finish {
    /// Post-crop vignetting.
    pub vignette: Option<VignetteParams>,
    /// Grain: Amount, Size and Roughness, each 0 to 1.
    pub grain: Option<[f32; 3]>,
}

/// Post-crop vignetting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VignetteParams {
    /// [`HIGHLIGHT_PRIORITY`], [`COLOUR_PRIORITY`] or [`PAINT_OVERLAY`].
    pub style: u32,
    /// −1 to 1: darker below 0, lighter above it.
    pub amount: f32,
    /// 0 to 1: how far out from the middle the vignette is half done.
    pub midpoint: f32,
    /// −1 (towards the crop's rectangle) to 1 (a circle); 0, the ellipse within the crop.
    pub roundness: f32,
    /// 0 to 1: how wide its edge is.
    pub feather: f32,
    /// 0 to 1: how much of the highlights a darkening keeps (of the first two styles).
    pub highlights: f32,
}

/// Where the crop of the photo is, for [`finish_ops`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FinishGeometry {
    /// The affine `[a, b, c, d, e, f]` that takes a point `(u, v)` of the upright picture of the
    /// whole (0 to 1 across and down, as a grade's windows read it) to the crop's centred
    /// coordinates, `x = a u + c v + e` and `y = b u + d v + f`: −1 at its left and top, 1 at its
    /// right and bottom ([`FinishGeometry::of_corners`]).
    pub upright_to_crop: [f32; 6],
    /// The width and height of the output, in its pixels (the photo at its own size).
    pub output: [f32; 2],
    /// How many pixels drawn make a pixel of the output.
    pub scale: f32,
}

impl FinishGeometry {
    /// The geometry of an output of `output` pixels drawn `scale` times as large, on which the top
    /// left, top right and bottom left corners of the upright picture lie at `corners` (in pixels
    /// of the output: where its frame turns, flips, straightens and crops them).
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "an affine and the size of a photo, as the card takes them"
    )]
    pub fn of_corners(corners: [[f64; 2]; 3], output: (u32, u32), scale: f64) -> FinishGeometry {
        let [origin, across, down] = corners;
        let width = f64::from(output.0.max(1));
        let height = f64::from(output.1.max(1));
        let affine = [
            2.0 * (across[0] - origin[0]) / width,
            2.0 * (across[1] - origin[1]) / height,
            2.0 * (down[0] - origin[0]) / width,
            2.0 * (down[1] - origin[1]) / height,
            2.0 * origin[0] / width - 1.0,
            2.0 * origin[1] / height - 1.0,
        ];
        FinishGeometry {
            upright_to_crop: affine.map(|value| value as f32),
            output: [width as f32, height as f32],
            scale: scale as f32,
        }
    }
}

/// `pixels` of a picture at its own size in pixels of the reference frame, `units` of the
/// picture's pixels at its own size making one (the [`units`](crate::Part::units) of a part drawn
/// from its finest level; on the server, `Framing::units(0)`, its shorter side over 1080): what
/// [`Detail::sharpen`] takes its Radius in. 0 where either is not a number or `units` is not more
/// than 0.
#[must_use]
#[allow(clippy::cast_possible_truncation, reason = "a radius of a few pixels")]
pub fn reference_pixels(pixels: f64, units: f32) -> f32 {
    let made = pixels / f64::from(units);
    if units > 0.0 && made.is_finite() {
        made as f32
    } else {
        0.0
    }
}

/// The operations of `detail`, in a space whose luma is that of BT.709 (the grades' at first):
/// see [`detail_ops_with_luma`].
#[must_use]
pub fn detail_ops(detail: &Detail) -> Vec<ColorOp> {
    detail_ops_with_luma(detail, REC709_LUMA)
}

/// The operations of `detail` in a space whose weights of luma are `luma`
/// (`grade::GradeOptions::luma`, which may change without the code of the operations changing):
/// the reduction of luminance noise where Luminance is above 0, that of colour noise where Color
/// is, and sharpening where Amount is, in that order (see the module). None where nothing is
/// done.
#[must_use]
pub fn detail_ops_with_luma(detail: &Detail, luma: [f32; 3]) -> Vec<ColorOp> {
    let mut ops = Vec::new();
    if let Some(noise) = detail.noise {
        if noise[0] > 0.0 {
            ops.push(luminance_op(noise, luma));
        }
        if noise[3] > 0.0 {
            ops.push(colour_op(noise, luma));
        }
    }
    if let Some(sharpen) = detail.sharpen.filter(|sharpen| sharpen[0] > 0.0) {
        ops.push(sharpen_op(sharpen, luma));
    }
    ops
}

/// The operations of `finish` where the crop is as `geometry` says: post-crop vignetting where
/// its Amount is not 0, and grain where its Amount is above 0, in that order. None where nothing
/// is done. They read where the pixel lies (`spatial`) and no neighbourhood.
#[must_use]
pub fn finish_ops(finish: &Finish, geometry: &FinishGeometry) -> Vec<ColorOp> {
    let mut ops = Vec::new();
    if let Some(vignette) = finish
        .vignette
        .filter(|vignette| vignette.amount.is_finite() && vignette.amount != 0.0)
    {
        ops.push(vignette_op(vignette, geometry));
    }
    if let Some(grain) = finish.grain.filter(|grain| grain[0] > 0.0) {
        ops.push(grain_op(grain, geometry));
    }
    ops
}

/// The body of sharpening: its neighbourhood, a Gaussian of Radius; its amount, the most of it
/// at an edge and the band of masking; the weights of luma.
const SHARPEN: &str = "rgb = photo_effects_sharpen(rgb, $N0, param($P), param($P + 1u));";
/// The body of luminance noise reduction: its fine and its coarse neighbourhood; the threshold of
/// coring, twice it, and Luminance Contrast; the weights of luma.
const LUMINANCE: &str =
    "rgb = photo_effects_luminance_noise(rgb, $N0, $N1, param($P), param($P + 1u));";
/// The body of colour noise reduction: its neighbourhood and the wider one of Smoothness; how much
/// of the colour is replaced, Color Detail and Color Smoothness; the weights of luma.
const COLOUR: &str = "rgb = photo_effects_colour_noise(rgb, $N0, $N1, param($P), param($P + 1u));";
/// The same without Smoothness, which reads one neighbourhood.
const COLOUR_ALONE: &str =
    "rgb = photo_effects_colour_noise(rgb, $N0, $N0, param($P), param($P + 1u));";
/// The body of post-crop vignetting: the rows of the affine to the crop; the style, Amount and the
/// ends of the feather; Highlights and the shape.
const VIGNETTE: &str = "rgb = photo_effects_vignette(rgb, photo_effects_crop(colour_window_at(), \
                        param($P), param($P + 1u)), param($P + 2u), param($P + 3u));";
/// The body of grain: the rows of the affine to the crop; the size of the output, the cells of
/// the noise to its pixel and the amplitude; Roughness and what keeps the spread of two octaves.
const GRAIN: &str = "rgb = photo_effects_grain(rgb, photo_effects_crop(colour_window_at(), \
                     param($P), param($P + 1u)), param($P + 2u), param($P + 3u));";

/// `value` where it is a number, else `otherwise`.
fn finite(value: f32, otherwise: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        otherwise
    }
}

/// The weights of luma, as the operations read them.
fn weights(luma: [f32; 3]) -> [f32; 4] {
    [luma[0], luma[1], luma[2], 0.0]
}

/// A Gaussian of `sigma` pixels of the reference frame each way (none where it is not a number).
fn gaussian(sigma: f32) -> Filter {
    Filter::Gaussian {
        sigma: [finite(sigma, 0.0).max(0.0); 2],
    }
}

/// A neighbourhood of the colour that comes into an operation, through a Gaussian of `sigma`.
fn about(sigma: f32) -> Neighbourhood {
    Neighbourhood {
        body: "".into(),
        filter: gaussian(sigma),
    }
}

/// An operation of the library.
fn operation(
    body: &str,
    params: Vec<[f32; 4]>,
    neighbourhoods: Vec<Neighbourhood>,
    spatial: bool,
) -> ColorOp {
    ColorOp {
        body: body.into(),
        library: LIBRARY.into(),
        params,
        neighbourhoods,
        spatial,
        ..ColorOp::default()
    }
}

/// The operation of sharpening `sharpen` ([`Detail::sharpen`]).
fn sharpen_op(sharpen: [f32; 4], luma: [f32; 3]) -> ColorOp {
    let [amount, radius, detail, masking] = sharpen;
    let most = 1.0 - HALO_SHARE * (1.0 - finite(detail, 1.0).clamp(0.0, 1.0));
    let masking = finite(masking, 0.0).clamp(0.0, 1.0);
    operation(
        SHARPEN,
        vec![
            [
                amount,
                amount.min(1.0) * most,
                MASK_LOW * masking,
                MASK_HIGH * masking,
            ],
            weights(luma),
        ],
        vec![about(radius)],
        false,
    )
}

/// The operation of reducing the luminance noise of `noise` ([`Detail::noise`]).
fn luminance_op(noise: [f32; 6], luma: [f32; 3]) -> ColorOp {
    let [luminance, detail, contrast, ..] = noise;
    let threshold = NOISE_THRESHOLD
        * finite(luminance, 0.0).max(0.0)
        * (1.0 - NOISE_DETAIL * finite(detail, 0.0).clamp(0.0, 1.0));
    operation(
        LUMINANCE,
        vec![
            [
                threshold,
                2.0 * threshold,
                finite(contrast, 0.0).clamp(0.0, 1.0),
                0.0,
            ],
            weights(luma),
        ],
        vec![about(NOISE_FINE), about(NOISE_COARSE)],
        false,
    )
}

/// The operation of reducing the colour noise of `noise` ([`Detail::noise`]).
fn colour_op(noise: [f32; 6], luma: [f32; 3]) -> ColorOp {
    let [.., colour, detail, smoothness] = noise;
    let colour = finite(colour, 0.0).max(0.0);
    let sigma = COLOUR_SIGMA + COLOUR_REACH * colour;
    let smoothness = finite(smoothness, 0.0).clamp(0.0, 1.0);
    let params = vec![
        [
            (colour / COLOUR_FADE).min(1.0),
            finite(detail, 0.0).clamp(0.0, 1.0),
            smoothness,
            0.0,
        ],
        weights(luma),
    ];
    if smoothness > 0.0 {
        operation(
            COLOUR,
            params,
            vec![about(sigma), about(COLOUR_WIDE * sigma)],
            false,
        )
    } else {
        operation(COLOUR_ALONE, params, vec![about(sigma)], false)
    }
}

/// The rows of the affine of `geometry` that takes the upright picture to the crop, as the
/// operations read them.
fn rows(geometry: &FinishGeometry) -> [[f32; 4]; 2] {
    let [a, b, c, d, e, f] = geometry.upright_to_crop;
    [[a, c, e, 0.0], [b, d, f, 0.0]]
}

/// The width of the output over its height (1 where it has no size).
fn aspect(geometry: &FinishGeometry) -> f32 {
    let [width, height] = geometry.output;
    let ratio = width / height;
    if width > 0.0 && height > 0.0 && ratio.is_finite() {
        ratio
    } else {
        1.0
    }
}

/// The operation of the vignette `vignette` on the crop of `geometry`.
fn vignette_op(vignette: VignetteParams, geometry: &FinishGeometry) -> ColorOp {
    let [across, down] = rows(geometry);
    let style = match vignette.style {
        COLOUR_PRIORITY => 1.0,
        PAINT_OVERLAY => 2.0,
        _ => 0.0,
    };
    let midpoint = finite(vignette.midpoint, 0.5);
    let spread = 0.5 * finite(vignette.feather, 0.5).max(0.0);
    let roundness = finite(vignette.roundness, 0.0).clamp(-1.0, 1.0);
    // Towards a circle of the ellipse's area above 0: its half axes in the crop's units.
    let rounder = roundness.max(0.0);
    let side = aspect(geometry).sqrt();
    let axes = [
        1.0 + (side.recip() - 1.0) * rounder,
        1.0 + (side - 1.0) * rounder,
    ];
    let exponent = 2.0 * (SQUARENESS * (-roundness).max(0.0)).exp2();
    operation(
        VIGNETTE,
        vec![
            across,
            down,
            [
                style,
                vignette.amount,
                (midpoint - spread).max(0.0),
                midpoint + spread,
            ],
            [
                finite(vignette.highlights, 0.0).clamp(0.0, 1.0),
                exponent,
                axes[0],
                axes[1],
            ],
        ],
        Vec::new(),
        true,
    )
}

/// The operation of the grain `grain` ([`Finish::grain`]) on the output of `geometry`.
fn grain_op(grain: [f32; 3], geometry: &FinishGeometry) -> ColorOp {
    let [amount, size, roughness] = grain;
    let cell = GRAIN_LEAST + GRAIN_REACH * finite(size, 0.0).clamp(0.0, 1.0);
    let scale = geometry.scale;
    let fade = if scale.is_finite() && scale > 0.0 {
        (cell * scale).min(1.0)
    } else {
        1.0
    };
    let roughness = finite(roughness, 0.0).clamp(0.0, 1.0);
    let [across, down] = rows(geometry);
    let [width, height] = geometry.output;
    operation(
        GRAIN,
        vec![
            across,
            down,
            [width, height, cell.recip(), GRAIN_AMPLITUDE * amount * fade],
            [roughness, 1.0_f32.hypot(roughness).recip(), 0.0, 0.0],
        ],
        Vec::new(),
        true,
    )
}

/// 0 below `low`, 1 from `high` on, smoothly between (WGSL's `smoothstep`); a step at `low` where
/// `high` is not above it.
fn ramp(low: f32, high: f32, v: f32) -> f32 {
    if high <= low {
        return if v >= low { 1.0 } else { 0.0 };
    }
    smoothstep(low, high, v)
}

/// WGSL's `mix`: `a (1 − t) + b t`.
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

/// The most that a half float keeps.
const HALF_MOST: f32 = 65504.0;

/// `v` as the textures of neighbourhoods keep it: a half float, to the nearest, within their
/// range.
fn rounded(v: f32) -> f32 {
    half(v.clamp(-HALF_MOST, HALF_MOST))
}

/// The step between half floats about a value whose size is `v`.
fn half_step(v: f32) -> f32 {
    (f32::from_bits(v.to_bits() & 0x7F80_0000) * 2.0_f32.powi(-10)).max(2.0_f32.powi(-24))
}

/// `first` less `second`, less [`STEPS`] steps of half floats either way: none where the two are
/// what half floats and their filters made of one value.
fn difference(first: f32, second: f32) -> f32 {
    let d = first - second;
    let steps = STEPS * half_step(first.abs().max(second.abs()));
    d - d.clamp(-steps, steps)
}

/// The luma of `x` by `weights`.
fn luma_of(weights: [f32; 4], x: Rgb) -> f32 {
    weights[0] * x[0] + weights[1] * x[1] + weights[2] * x[2]
}

/// The luma of `x` kept in half floats, by `weights`.
fn held_luma(weights: [f32; 4], x: Rgb) -> f32 {
    luma_of(weights, x.map(rounded))
}

/// What takes `x` to `other`, channel by channel, each kept in half floats, less [`STEPS`] steps
/// of half floats either way.
fn toward(x: Rgb, other: Rgb) -> Rgb {
    [0, 1, 2].map(|c| difference(rounded(other[c]), rounded(x[c])))
}

/// Sharpening, as the card does it: `x` the colour that comes into the operation, `near` the
/// colour about it through its neighbourhood, `params` those of the operation.
#[must_use]
pub fn sharpen(params: &[[f32; 4]], x: Rgb, near: Rgb) -> Rgb {
    let p = Params(params);
    let shape = p.at(0);
    let weights = p.at(1);
    let e = difference(held_luma(weights, x), held_luma(weights, near));
    let size = e.abs();
    let edge = ramp(HALO_LOW, HALO_HIGH, size);
    let gain = shape[0] - (shape[0] - shape[1]).max(0.0) * edge;
    let masked = ramp(shape[2], shape[3], size);
    let boost = gain * masked * e;
    x.map(|v| v + boost)
}

/// The reduction of luminance noise, as the card does it: `fine` and `coarse` the colour about
/// `x` through its two neighbourhoods.
#[must_use]
pub fn luminance_noise(params: &[[f32; 4]], x: Rgb, fine: Rgb, coarse: Rgb) -> Rgb {
    let p = Params(params);
    let shape = p.at(0);
    let weights = p.at(1);
    let held = held_luma(weights, fine);
    let finest = difference(held_luma(weights, x), held);
    let middle = difference(held, held_luma(weights, coarse));
    let finest_kept = ramp(shape[0], shape[1], finest.abs());
    let middle_kept = ramp(shape[0], shape[1], middle.abs());
    let removed = (1.0 - finest_kept) * finest + (1.0 - shape[2]) * (1.0 - middle_kept) * middle;
    x.map(|v| v - removed)
}

/// The reduction of colour noise, as the card does it: `near` and `wide` the colour about `x`
/// through its neighbourhood and through that of Smoothness (`near` again without one).
#[must_use]
pub fn colour_noise(params: &[[f32; 4]], x: Rgb, near: Rgb, wide: Rgb) -> Rgb {
    let p = Params(params);
    let shape = p.at(0);
    let weights = p.at(1);
    let to_near = toward(x, near);
    let to_wide = toward(x, wide);
    let edge = ramp(EDGE_LOW, EDGE_HIGH, luma_of(weights, to_near).abs());
    let mixed = [0, 1, 2].map(|c| mix(to_near[c], to_wide[c], shape[2]));
    let grey = luma_of(weights, mixed);
    let replaced = shape[0] * (1.0 - shape[1] * edge);
    [0, 1, 2].map(|c| x[c] + (mixed[c] - grey) * replaced)
}

/// Where the point `at` of the upright picture is on the crop, by the rows of an affine.
fn crop(at: [f32; 2], across: [f32; 4], down: [f32; 4]) -> [f32; 2] {
    [
        across[0] * at[0] + across[1] * at[1] + across[2],
        down[0] * at[0] + down[1] * at[1] + down[2],
    ]
}

/// `v` to the power `n`, 0 where it is not more than 0.
fn power(v: f32, n: f32) -> f32 {
    if v <= 0.0 {
        0.0
    } else {
        v.powf(n)
    }
}

/// How far `c` of the crop is out from its middle by the shape of a vignette: `more[1]` the power
/// of its superellipse and `more[2]`, `more[3]` its half axes.
fn reach(c: [f32; 2], more: [f32; 4]) -> f32 {
    let q = [c[0].abs() / more[2], c[1].abs() / more[3]];
    let largest = q[0].max(q[1]);
    if largest <= 0.0 {
        return 0.0;
    }
    let total = power(q[0] / largest, more[1]) + power(q[1] / largest, more[1]);
    largest * total.powf(1.0 / more[1])
}

/// What a value `v` is multiplied by where a vignette is `e`: darkened, its highlights kept by
/// `highlights`; lightened, white kept where it is.
fn gain(e: f32, v: f32, highlights: f32) -> f32 {
    if e < 0.0 {
        return 1.0 + e * (1.0 - highlights * ramp(HIGHLIGHT_KNEE, 1.0, v));
    }
    (1.0 + e) / (1.0 + e * v.clamp(0.0, 1.0))
}

/// The style of a vignette, from its parameter, as the card reads it.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a style, from 0 to 2, as the card takes it"
)]
fn style_of(value: f32) -> u32 {
    (value + 0.5) as u32
}

/// How much a vignette does at `at` of the upright picture: its Amount times how far it is
/// done there, 0 in the middle of the crop and the Amount at its corners.
#[must_use]
pub fn vignette_strength(params: &[[f32; 4]], at: [f32; 2]) -> f32 {
    let p = Params(params);
    let shape = p.at(2);
    let c = crop(at, p.at(0), p.at(1));
    shape[1] * ramp(shape[2], shape[3], reach(c, p.at(3)))
}

/// Post-crop vignetting, as the card does it, of `x` at `at` of the upright picture.
#[must_use]
pub fn vignette(params: &[[f32; 4]], at: [f32; 2], x: Rgb) -> Rgb {
    let e = vignette_strength(params, at);
    if e == 0.0 {
        return x;
    }
    let p = Params(params);
    let highlights = p.at(3)[0];
    match style_of(p.at(2)[0]) {
        PAINT_OVERLAY => {
            let towards = if e > 0.0 { 1.0 } else { 0.0 };
            x.map(|v| mix(v, towards, e.abs()))
        }
        COLOUR_PRIORITY => {
            let by = gain(e, x[0].max(x[1].max(x[2])), highlights);
            x.map(|v| v * by)
        }
        _ => x.map(|v| v * gain(e, v, highlights)),
    }
}

/// A hash of 32 bits (Wellons' "lowbias32"), as the card takes it.
fn hash(v: u32) -> u32 {
    let mut h = v;
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    h
}

/// The value of the noise of octave `seed` at the corner of its cells at `column` and `row`
/// (whole numbers): from −1 to 1.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "the bits of a corner of a cell, and 24 bits of a hash, as the card takes them"
)]
fn lattice(column: f32, row: f32, seed: u32) -> f32 {
    let across = (column as i32) as u32;
    let down = (row as i32) as u32;
    let h = hash(across ^ hash(down ^ hash(seed)));
    (h >> 8) as f32 / 8_388_608.0 - 1.0
}

/// Value noise of octave `seed` at `p`, in its cells: the values of the corners about it, mixed
/// smoothly.
fn value_noise(p: [f32; 2], seed: u32) -> f32 {
    let cell = [p[0].floor(), p[1].floor()];
    let t = [p[0] - cell[0], p[1] - cell[1]];
    let s = t.map(|v| v * v * (3.0 - 2.0 * v));
    let top = mix(
        lattice(cell[0], cell[1], seed),
        lattice(cell[0] + 1.0, cell[1], seed),
        s[0],
    );
    let bottom = mix(
        lattice(cell[0], cell[1] + 1.0, seed),
        lattice(cell[0] + 1.0, cell[1] + 1.0, seed),
        s[0],
    );
    mix(top, bottom, s[1])
}

/// Grain, as the card does it, of `x` at `at` of the upright picture.
#[must_use]
pub fn grain(params: &[[f32; 4]], at: [f32; 2], x: Rgb) -> Rgb {
    let p = Params(params);
    let c = crop(at, p.at(0), p.at(1));
    let sizes = p.at(2);
    let more = p.at(3);
    let place = [
        (c[0] * 0.5 + 0.5) * sizes[0] * sizes[2],
        (c[1] * 0.5 + 0.5) * sizes[1] * sizes[2],
    ];
    let finer = [place[0] * 2.0, place[1] * 2.0];
    let noise = (value_noise(place, 0) + more[0] * value_noise(finer, 1)) * more[1];
    let added = sizes[3] * noise;
    x.map(|v| v + added)
}

#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    reason = "places of pixels and bits of hashes, in pictures of tests"
)]
mod tests {
    use super::*;
    use crate::color::{program, program_of, with_program, Filter};
    use crate::grade::maths::Rgb;
    use crate::grade::REC709_LUMA;
    use crate::neighbourhood::{self, half, Image};
    use crate::{ColorOp, Stage};

    // Bounds of these tests that were guesses until they were run, all in one place; every other
    // number is exact, or follows from the formulas. Each is measured: the first run of the tests
    // (2026-11-28) gave what each says, and each held with the margin that it is kept at.

    /// The most that the luma of a noisy picture spreads once its luminance noise is reduced at
    /// 1, as a share of what it spread before. Measured: 0.19.
    const NOISE_LEFT: f32 = 0.5;
    /// The same of the colour of noise of colour, reduced at 1. Measured: 0.12.
    const COLOUR_LEFT: f32 = 0.5;
    /// How far the luma of a pixel may move when its colour alone is reduced. Measured: 6e-8,
    /// the rounding of floats.
    const LUMA_KEPT: f32 = 1e-5;
    /// The least that an edge is sharpened beyond its level at an Amount and a Detail of 1.
    /// Measured: 0.149 (and 0.045 at a Detail of 0).
    const SHARPENED: f32 = 0.05;
    /// The least share of its amplitude that grain reaches somewhere in 600 pixels. Measured:
    /// 0.82.
    const GRAIN_SEEN: f32 = 0.1;
    /// How far apart the grain of one pixel of the output may be, cut from two places of the
    /// upright picture (the roundings of two affines). Measured: 6e-8.
    const SAME_GRAIN: f32 = 1e-4;

    /// `code` parsed and validated by naga, as wgpu would.
    fn validated(code: &str) -> Result<(), String> {
        let module =
            naga::front::wgsl::parse_str(code).map_err(|error| error.emit_to_string(code))?;
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map_err(|error| format!("{:?}", error.into_inner()))?;
        Ok(())
    }

    /// The shaders that a program of colour is put into: of pictures, of layers of R'G'B'A, and
    /// of the stages over the canvas.
    fn hosts() -> [&'static str; 3] {
        [
            crate::yuv::SHADER,
            crate::compose::LAYER_SHADER,
            include_str!("stage.wgsl"),
        ]
    }

    /// `ops` made into a program as the compositor makes it (`color::program`), each `$N` read as
    /// a colour of its own where the compositor reads its texture (by code of its own, which
    /// needs a card), and that program put into each shader that takes one.
    fn assembled(ops: &[ColorOp]) -> Vec<String> {
        let read: Vec<ColorOp> = ops
            .iter()
            .map(|op| {
                let mut body = op.body.to_string();
                // From the last, as the compositor puts them in place.
                for number in (0..op.neighbourhoods.len()).rev() {
                    body = body.replace(
                        &format!("$N{number}"),
                        &format!("vec3<f32>(0.25, 0.5, {number}.75)"),
                    );
                }
                ColorOp {
                    body: body.into(),
                    neighbourhoods: Vec::new(),
                    ..op.clone()
                }
            })
            .collect();
        let stage = Stage { ops: read };
        let (made, _) = program(&[&stage]).expect("a program");
        hosts()
            .iter()
            .map(|host| with_program(host, &made))
            .collect()
    }

    /// The bodies of `ops`.
    fn bodies(ops: &[ColorOp]) -> Vec<String> {
        ops.iter().map(|op| op.body.to_string()).collect()
    }

    /// The filters of the neighbourhoods of `op`.
    fn filters(op: &ColorOp) -> Vec<Filter> {
        op.neighbourhoods.iter().map(|hood| hood.filter).collect()
    }

    /// A geometry whose crop is the whole of an upright picture of 300 × 200, drawn at its size.
    fn whole() -> FinishGeometry {
        FinishGeometry::of_corners([[0.0, 0.0], [300.0, 0.0], [0.0, 200.0]], (300, 200), 1.0)
    }

    /// Every group of detail, set.
    fn everything() -> Detail {
        Detail {
            sharpen: Some([1.0, 1.5, 0.25, 0.5]),
            noise: Some([0.6, 0.5, 0.3, 0.5, 0.5, 0.5]),
        }
    }

    /// A vignette of `style`, darkening by half, at Lightroom's other first settings.
    fn vignette_at(style: u32) -> VignetteParams {
        VignetteParams {
            style,
            amount: -0.5,
            midpoint: 0.5,
            roundness: 0.0,
            feather: 0.5,
            highlights: 0.0,
        }
    }

    /// A vignette of `style` and grain, both set.
    fn finished(style: u32) -> Finish {
        Finish {
            vignette: Some(VignetteParams {
                amount: -0.6,
                midpoint: 0.4,
                roundness: 0.3,
                feather: 0.6,
                highlights: 0.5,
                ..vignette_at(style)
            }),
            grain: Some([0.5, 0.3, 0.6]),
        }
    }

    /// Luma by the weights of BT.709.
    fn luma(x: Rgb) -> f32 {
        luma_of(weights(REC709_LUMA), x)
    }

    /// The standard deviation of `values`.
    fn spread(values: &[f32]) -> f32 {
        let count = values.len() as f32;
        let mean = values.iter().sum::<f32>() / count;
        let squares: f32 = values.iter().map(|v| (v - mean) * (v - mean)).sum();
        (squares / count).sqrt()
    }

    /// The middle of pixel `at` of a picture `width` wide and `height` high, from 0 to 1.
    fn place(at: usize, width: u32, height: u32) -> [f32; 2] {
        let across = width as usize;
        [
            ((at % across) as f32 + 0.5) / width as f32,
            ((at / across) as f32 + 0.5) / height as f32,
        ]
    }

    /// What `ops` (of [`detail_ops`]) make of a picture of `width` × `height`, `units` of its
    /// pixels to a pixel of the reference frame, as the compositor makes it: each neighbourhood of
    /// the colour that comes into its operation, kept in half floats, filtered as the card filters
    /// it (`neighbourhood::filtered`) and read between its texels.
    fn detailed(
        ops: &[ColorOp],
        (width, height): (u32, u32),
        pixels: &[Rgb],
        units: f32,
    ) -> Vec<Rgb> {
        let mut picture = pixels.to_vec();
        for op in ops {
            let image = Image {
                width,
                height,
                pixels: picture
                    .iter()
                    .map(|&[r, g, b]| [r, g, b, 1.0].map(half))
                    .collect(),
            };
            let around: Vec<Vec<Rgb>> = op
                .neighbourhoods
                .iter()
                .map(|hood| {
                    let filtered = neighbourhood::filtered(&image, hood.filter, units);
                    (0..picture.len())
                        .map(|at| neighbourhood::colour_at(&filtered, place(at, width, height)))
                        .collect()
                })
                .collect();
            picture = picture
                .iter()
                .enumerate()
                .map(|(at, &x)| {
                    let hood = |number: usize| around[number][at];
                    match &*op.body {
                        SHARPEN => sharpen(&op.params, x, hood(0)),
                        LUMINANCE => luminance_noise(&op.params, x, hood(0), hood(1)),
                        COLOUR => colour_noise(&op.params, x, hood(0), hood(1)),
                        COLOUR_ALONE => colour_noise(&op.params, x, hood(0), hood(0)),
                        _ => x,
                    }
                })
                .collect();
        }
        picture
    }

    /// A picture of mid grey with a noise of `amount` either way about it, the same at every run:
    /// of luma, or (`colour`) of red against blue.
    fn noisy(width: u32, height: u32, amount: f32, colour: bool) -> Vec<Rgb> {
        (0..width * height)
            .map(|at| {
                let n = ((hash(at) >> 8) as f32 / 16_777_216.0 - 0.5) * 2.0 * amount;
                if colour {
                    [0.5 + n, 0.5, 0.5 - n]
                } else {
                    [0.5 + n; 3]
                }
            })
            .collect()
    }

    /// A picture of `width` × `height`, dark on its left half and light on its right.
    fn edge(width: u32, height: u32) -> Vec<Rgb> {
        (0..width * height)
            .map(|at| {
                if at % width < width / 2 {
                    [0.25; 3]
                } else {
                    [0.75; 3]
                }
            })
            .collect()
    }

    /// A picture of `width` × 8 whose red rises by `step` a pixel from `from` across, green and
    /// blue level.
    fn slope(width: u32, from: f32, step: f32) -> Vec<Rgb> {
        (0..8_u32)
            .flat_map(|_| (0..width).map(move |x| [from + step * x as f32, 0.456_789, 2.345_678]))
            .collect()
    }

    #[test]
    fn the_library_is_wgsl_that_the_card_takes() {
        validated(LIBRARY).unwrap_or_else(|why| panic!("{why}"));
    }

    #[test]
    fn every_operation_put_into_each_shader_that_takes_colour_is_wgsl_that_the_card_takes() {
        let detail = everything();
        let smoothless = Detail {
            noise: Some([0.6, 0.5, 0.3, 0.5, 0.5, 0.0]),
            ..detail
        };
        let mut sets = vec![detail_ops(&detail), detail_ops(&smoothless)];
        for style in [HIGHLIGHT_PRIORITY, COLOUR_PRIORITY, PAINT_OVERLAY] {
            let finish = finish_ops(&finished(style), &whole());
            sets.push(finish.clone());
            // Before and after a grade, as the server puts them: an operation that reads where
            // the pixel is makes every operation read its parameters from its base.
            sets.push(detail_ops(&detail).into_iter().chain(finish).collect());
        }
        for ops in &sets {
            assert_ne!(bodies(ops), [] as [&str; 0]);
            for (host, code) in assembled(ops).iter().enumerate() {
                validated(code)
                    .unwrap_or_else(|why| panic!("{:?} in shader {host}: {why}", bodies(ops)));
            }
        }
    }

    #[test]
    fn a_neighbourhood_read_after_an_operation_that_reads_where_the_pixel_is_is_wgsl_too() {
        // The vignette and grain, then sharpening: the program of the neighbourhood of the
        // sharpening is the vignette and grain whole and the input of the sharpening, as the
        // compositor draws it.
        let mut ops = finish_ops(&finished(HIGHLIGHT_PRIORITY), &whole());
        ops.extend(detail_ops(&Detail {
            sharpen: Some([1.0, 1.0, 0.5, 0.0]),
            noise: None,
        }));
        let stage = Stage { ops };
        let (made, inputs) =
            program_of(&[&stage], crate::color::Part::Neighbourhood(0), &[]).expect("a program");
        assert!(made.code.contains("rgb = photo_effects_vignette("));
        assert!(!made.code.contains("rgb = photo_effects_sharpen("));
        assert!(!made.code.contains('$'));
        // The base of each operation, then the parameters of the vignette, of the grain and of
        // the sharpening.
        assert_eq!(inputs.params.len(), 3 + 4 + 4 + 2);
        for host in hosts() {
            validated(&with_program(host, &made)).unwrap_or_else(|why| panic!("{why}"));
        }
    }

    #[test]
    fn every_name_of_the_library_is_its_own() {
        for line in LIBRARY.lines() {
            if let Some(name) = line.strip_prefix("fn ") {
                assert!(name.starts_with("photo_effects_"), "{line}");
            }
            if let Some(name) = line.strip_prefix("const ") {
                assert!(name.starts_with("PHOTO_EFFECTS_"), "{line}");
            }
            for kept in ["var", "struct", "alias", "override", "@"] {
                assert!(!line.starts_with(kept), "{line}");
            }
        }
    }

    #[test]
    fn the_constants_of_the_card_are_those_of_the_processor() {
        for (name, value) in [
            ("STEPS", STEPS),
            ("HALO_LOW", HALO_LOW),
            ("HALO_HIGH", HALO_HIGH),
            ("EDGE_LOW", EDGE_LOW),
            ("EDGE_HIGH", EDGE_HIGH),
            ("HIGHLIGHT_KNEE", HIGHLIGHT_KNEE),
        ] {
            let line = format!("const PHOTO_EFFECTS_{name}: f32 = {value:?};");
            assert!(LIBRARY.contains(&line), "{line}");
        }
        for (name, value) in [
            ("COLOUR_PRIORITY", COLOUR_PRIORITY),
            ("PAINT_OVERLAY", PAINT_OVERLAY),
        ] {
            let line = format!("const PHOTO_EFFECTS_{name}: u32 = {value}u;");
            assert!(LIBRARY.contains(&line), "{line}");
        }
        let most = format!("min(abs(v), {HALF_MOST:?})");
        assert!(LIBRARY.contains(&most), "{most}");
        // The first style is any other number, here as on the card.
        assert_eq!(style_of(0.0), HIGHLIGHT_PRIORITY);
        assert_eq!(style_of(1.0), COLOUR_PRIORITY);
        assert_eq!(style_of(2.0), PAINT_OVERLAY);
    }

    #[test]
    fn groups_that_are_not_set_or_change_nothing_make_no_operation() {
        assert_eq!(bodies(&detail_ops(&Detail::default())), [] as [&str; 0]);
        assert_eq!(
            bodies(&finish_ops(&Finish::default(), &whole())),
            [] as [&str; 0]
        );
        let resting = Detail {
            sharpen: Some([0.0, 1.0, 0.25, 0.0]),
            noise: Some([0.0, 0.5, 0.0, 0.0, 0.5, 0.5]),
        };
        assert_eq!(bodies(&detail_ops(&resting)), [] as [&str; 0]);
        let quiet = Finish {
            vignette: Some(VignetteParams {
                amount: 0.0,
                ..vignette_at(HIGHLIGHT_PRIORITY)
            }),
            grain: Some([0.0, 0.25, 0.5]),
        };
        assert_eq!(bodies(&finish_ops(&quiet, &whole())), [] as [&str; 0]);
    }

    #[test]
    fn each_group_is_an_operation_of_its_own_in_the_order_of_lightroom() {
        let ops = detail_ops(&everything());
        assert_eq!(bodies(&ops), [LUMINANCE, COLOUR, SHARPEN]);
        for op in &ops {
            assert!(!op.spatial, "{}", op.body);
            assert_eq!(&*op.library, LIBRARY);
        }
        let finish = finish_ops(&finished(PAINT_OVERLAY), &whole());
        assert_eq!(bodies(&finish), [VIGNETTE, GRAIN]);
        for op in &finish {
            assert!(op.spatial, "{}", op.body);
            assert_eq!(op.neighbourhoods.len(), 0, "{}", op.body);
            assert_eq!(&*op.library, LIBRARY);
        }
    }

    #[test]
    fn neighbourhoods_reach_as_far_as_their_settings_say_in_pixels_of_the_reference_frame() {
        let ops = detail_ops(&Detail {
            sharpen: Some([0.4, 0.75, 0.25, 0.0]),
            noise: Some([0.5, 0.5, 0.0, 0.5, 0.5, 0.5]),
        });
        assert_eq!(
            filters(&ops[0]),
            [gaussian(NOISE_FINE), gaussian(NOISE_COARSE)]
        );
        let colour = COLOUR_SIGMA + COLOUR_REACH * 0.5;
        assert_eq!(
            filters(&ops[1]),
            [gaussian(colour), gaussian(COLOUR_WIDE * colour)]
        );
        assert_eq!(filters(&ops[2]), [gaussian(0.75)]);
        // Without Smoothness, the reduction of colour reads one.
        let plain = detail_ops(&Detail {
            sharpen: None,
            noise: Some([0.0, 0.5, 0.0, 0.5, 0.5, 0.0]),
        });
        assert_eq!(bodies(&plain), [COLOUR_ALONE]);
        assert_eq!(filters(&plain[0]), [gaussian(colour)]);
        // Each filters the colour that comes into its operation, as it is.
        let made: usize = ops
            .iter()
            .flat_map(|op| &op.neighbourhoods)
            .map(|hood| hood.body.len())
            .sum();
        assert_eq!(made, 0);
    }

    #[test]
    fn other_values_of_the_same_groups_make_the_same_code_and_other_parameters() {
        let one = detail_ops(&everything());
        let other = detail_ops(&Detail {
            sharpen: Some([0.3, 2.5, 1.0, 0.1]),
            noise: Some([0.2, 0.1, 0.9, 0.9, 0.0, 0.2]),
        });
        assert_eq!(bodies(&one), bodies(&other));
        let params = |ops: &[ColorOp]| ops.iter().map(|op| op.params.clone()).collect::<Vec<_>>();
        assert_ne!(params(&one), params(&other));
        let first = finish_ops(&finished(HIGHLIGHT_PRIORITY), &whole());
        let second = finish_ops(
            &finished(PAINT_OVERLAY),
            &FinishGeometry {
                scale: 0.25,
                ..whole()
            },
        );
        assert_eq!(bodies(&first), bodies(&second));
        assert_ne!(params(&first), params(&second));
    }

    #[test]
    fn detail_reads_luma_by_the_weights_of_its_space() {
        for op in detail_ops(&everything()) {
            assert_eq!(op.params[1], weights(REC709_LUMA));
        }
        let luma = [0.2627, 0.678, 0.0593];
        for op in detail_ops_with_luma(&everything(), luma) {
            assert_eq!(op.params[1], [luma[0], luma[1], luma[2], 0.0]);
        }
    }

    #[test]
    fn sharpening_of_no_amount_is_the_identity() {
        let params = sharpen_op([0.0, 1.0, 0.25, 0.0], REC709_LUMA).params;
        for (x, near) in [
            ([0.3, 0.5, 0.7], [0.1, 0.2, 0.3]),
            ([4.0, 2.0, 1.0], [0.0; 3]),
            ([-0.2, 0.0, 0.9], [0.5; 3]),
        ] {
            assert_eq!(sharpen(&params, x, near), x);
        }
    }

    #[test]
    fn sharpening_adds_the_detail_of_luma_times_its_amount_to_every_channel() {
        let params = sharpen_op([1.0, 1.0, 1.0, 0.0], REC709_LUMA).params;
        let x = [0.5; 3];
        let near = [0.49; 3];
        // A faint detail, below an edge: all of it, but for the steps of half floats.
        let e = difference(held_luma(params[1], x), held_luma(params[1], near));
        assert!(e > 0.0 && e < 0.01, "{e}");
        assert_eq!(sharpen(&params, x, near), x.map(|v| v + e));
    }

    #[test]
    fn detail_holds_back_the_sharpening_of_an_edge_and_masking_keeps_it_to_edges() {
        let x = [0.7; 3];
        let strong = [0.5; 3];
        let faint = [0.69; 3];
        let boost = |sharpening: [f32; 4], near: Rgb| {
            let params = sharpen_op(sharpening, REC709_LUMA).params;
            sharpen(&params, x, near)[0] - x[0]
        };
        let luma_weights = weights(REC709_LUMA);
        let e = difference(held_luma(luma_weights, x), held_luma(luma_weights, strong));
        assert!(e > HALO_HIGH, "{e}");
        // At Detail 1 an edge is sharpened by 1 at most, at Detail 0 by 0.3; faint detail by all
        // of 1.5 either way.
        assert!((boost([1.5, 1.0, 1.0, 0.0], strong) - e).abs() < 1e-6);
        let held = boost([1.5, 1.0, 0.0, 0.0], strong);
        assert!((held - (1.0 - HALO_SHARE) * e).abs() < 1e-6, "{held}");
        assert_eq!(
            boost([1.5, 1.0, 1.0, 0.0], faint),
            boost([1.5, 1.0, 0.0, 0.0], faint)
        );
        // Masking 1 leaves the faint detail and sharpens the edge.
        assert_eq!(boost([1.5, 1.0, 1.0, 1.0], faint), 0.0);
        assert!(boost([1.5, 1.0, 1.0, 1.0], strong) > 0.0);
    }

    #[test]
    fn sharpening_overshoots_an_edge_less_as_detail_holds_its_halo_back() {
        let (width, height) = (80, 40);
        let pixels = edge(width, height);
        let at = (height / 2 * width + width / 2) as usize;
        let overshoot = |detail: f32| {
            let ops = detail_ops(&Detail {
                sharpen: Some([1.0, 1.0, detail, 0.0]),
                noise: None,
            });
            detailed(&ops, (width, height), &pixels, 1.0)[at][0] - pixels[at][0]
        };
        let (held, free) = (overshoot(0.0), overshoot(1.0));
        assert!(free > SHARPENED, "{free}");
        assert!(held > 0.0 && held < free, "{held} {free}");
    }

    #[test]
    fn a_flat_field_and_a_slow_gradient_are_left_as_they_are_to_the_bit() {
        let all = detail_ops(&Detail {
            sharpen: Some([1.5, 2.0, 1.0, 0.0]),
            noise: Some([1.0, 0.0, 0.0, 1.0, 1.0, 1.0]),
        });
        assert_eq!(bodies(&all), [LUMINANCE, COLOUR, SHARPEN]);
        // Colours that half floats do not keep, within the range and far beyond it.
        for colour in [
            [0.1, 0.3, 0.7],
            [0.123_456_7, 0.654_321, 0.999],
            [3.3, 7.77, 12.345],
            [-0.25, -0.125, 0.0625],
        ] {
            assert_eq!(detailed(&all, (9, 7), &[colour; 63], 1.0), vec![colour; 63]);
        }
        // A slope so slow that a half float keeps each of its values for some 24 pixels, and one
        // of HDR.
        for (from, step) in [(0.3, 1e-5), (5.0, 2e-4)] {
            let pixels = slope(256, from, step);
            assert_ne!(half(pixels[0][0]), half(pixels[255][0]));
            assert_eq!(detailed(&all, (256, 8), &pixels, 1.0), pixels);
        }
    }

    #[test]
    fn noise_reduction_of_nothing_is_the_identity() {
        let none = [0.0, 0.5, 0.5, 0.0, 0.5, 0.5];
        let luminance = luminance_op(none, REC709_LUMA).params;
        let colour = colour_op(none, REC709_LUMA).params;
        for (x, near, far) in [
            ([0.3, 0.5, 0.7], [0.1, 0.2, 0.3], [0.9, 0.8, 0.7]),
            ([4.0, 2.0, 1.0], [0.0; 3], [1.0; 3]),
            ([-0.2, 0.0, 0.9], [0.5; 3], [0.25, 0.5, 0.75]),
        ] {
            assert_eq!(luminance_noise(&luminance, x, near, far), x);
            assert_eq!(colour_noise(&colour, x, near, far), x);
        }
    }

    #[test]
    fn luminance_noise_reduction_takes_faint_detail_away_and_contrast_keeps_an_edge() {
        let (width, height) = (64, 48);
        let reduced = |noise: [f32; 6], pixels: &[Rgb]| {
            let ops = detail_ops(&Detail {
                sharpen: None,
                noise: Some(noise),
            });
            detailed(&ops, (width, height), pixels, 1.0)
        };
        let lumas = |pixels: &[Rgb]| pixels.iter().map(|x| luma(*x)).collect::<Vec<_>>();
        let pixels = noisy(width, height, 0.02, false);
        let before = spread(&lumas(&pixels));
        let after = spread(&lumas(&reduced([1.0, 0.0, 0.0, 0.0, 0.5, 0.5], &pixels)));
        assert!(after < NOISE_LEFT * before, "{after} of {before}");
        // An edge far above the threshold is kept at its two sides, with all its contrast.
        let sharp = edge(width, height);
        let kept = reduced([1.0, 0.0, 1.0, 0.0, 0.5, 0.5], &sharp);
        for x in [width / 2 - 1, width / 2] {
            let at = (height / 2 * width + x) as usize;
            assert_eq!(kept[at], sharp[at], "{x}");
        }
    }

    #[test]
    fn colour_noise_reduction_takes_the_colour_of_noise_away_and_keeps_luma() {
        let (width, height) = (64, 48);
        let pixels = noisy(width, height, 0.02, true);
        let ops = detail_ops(&Detail {
            sharpen: None,
            noise: Some([0.0, 0.5, 0.0, 1.0, 0.0, 0.5]),
        });
        assert_eq!(bodies(&ops), [COLOUR]);
        let reduced = detailed(&ops, (width, height), &pixels, 1.0);
        let chroma =
            |pixels: &[Rgb]| spread(&pixels.iter().map(|x| x[0] - x[2]).collect::<Vec<_>>());
        assert!(
            chroma(&reduced) < COLOUR_LEFT * chroma(&pixels),
            "{} of {}",
            chroma(&reduced),
            chroma(&pixels)
        );
        for (made, was) in reduced.iter().zip(&pixels) {
            assert!(
                (luma(*made) - luma(*was)).abs() < LUMA_KEPT,
                "{made:?} {was:?}"
            );
        }
    }

    #[test]
    fn a_vignette_with_full_feather_keeps_the_center() {
        let settings = VignetteParams {
            midpoint: 0.0,
            feather: 1.0,
            ..vignette_at(HIGHLIGHT_PRIORITY)
        };
        let params = vignette_op(settings, &whole()).params;
        assert_eq!(vignette_strength(&params, [0.5; 2]), 0.0);
        assert_eq!(vignette_strength(&params, [1.0; 2]), settings.amount);
    }

    #[test]
    fn a_vignette_is_nothing_in_the_middle_and_its_amount_at_the_corners() {
        for roundness in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            for amount in [-1.0, -0.3, 0.6, 1.0] {
                let set = VignetteParams {
                    amount,
                    roundness,
                    ..vignette_at(HIGHLIGHT_PRIORITY)
                };
                let params = vignette_op(set, &whole()).params;
                assert_eq!(vignette_strength(&params, [0.5, 0.5]), 0.0);
                for corner in [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]] {
                    let strength = vignette_strength(&params, corner);
                    assert_eq!(strength, amount, "{roundness} {corner:?}");
                }
                // Between, it grows from the middle out.
                let along: Vec<f32> = (0..=10)
                    .map(|i| vignette_strength(&params, [0.5 + 0.05 * i as f32; 2]).abs())
                    .collect();
                assert!(along.windows(2).all(|pair| pair[0] <= pair[1]), "{along:?}");
            }
        }
    }

    #[test]
    fn each_style_darkens_its_own_way_and_lightening_keeps_white() {
        let at_corner = |style: u32, amount: f32, highlights: f32, x: Rgb| {
            let set = VignetteParams {
                amount,
                highlights,
                ..vignette_at(style)
            };
            vignette(&vignette_op(set, &whole()).params, [1.0, 1.0], x)
        };
        let x = [1.0, 0.25, 0.5];
        // In the middle, nothing.
        for style in [HIGHLIGHT_PRIORITY, COLOUR_PRIORITY, PAINT_OVERLAY] {
            let params = vignette_op(vignette_at(style), &whole()).params;
            assert_eq!(vignette(&params, [0.5, 0.5], x), x);
        }
        // Without Highlights, both priorities are a gain of 1 + Amount.
        assert_eq!(
            at_corner(HIGHLIGHT_PRIORITY, -0.5, 0.0, x),
            [0.5, 0.125, 0.25]
        );
        assert_eq!(at_corner(COLOUR_PRIORITY, -0.5, 0.0, x), [0.5, 0.125, 0.25]);
        // With them, highlight priority keeps each bright channel, and the colour shifts; colour
        // priority keeps the colour by its brightest, and so its hue and saturation.
        assert_eq!(at_corner(HIGHLIGHT_PRIORITY, -1.0, 1.0, x), [1.0, 0.0, 0.0]);
        assert_eq!(at_corner(COLOUR_PRIORITY, -1.0, 1.0, x), x);
        // Paint Overlay: black, or white.
        assert_eq!(at_corner(PAINT_OVERLAY, -1.0, 0.0, x), [0.0; 3]);
        assert_eq!(at_corner(PAINT_OVERLAY, 1.0, 0.0, x), [1.0; 3]);
        // Lightening keeps white and black where they are, and lifts what is between.
        for style in [HIGHLIGHT_PRIORITY, COLOUR_PRIORITY] {
            assert_eq!(at_corner(style, 1.0, 0.0, [1.0; 3]), [1.0; 3]);
            assert_eq!(at_corner(style, 1.0, 0.0, [0.0; 3]), [0.0; 3]);
            assert!(at_corner(style, 1.0, 0.0, [0.5; 3])[0] > 0.5);
        }
    }

    #[test]
    fn grain_of_no_amount_changes_nothing() {
        let params = grain_op([0.0, 0.5, 0.5], &whole()).params;
        for at in [[0.1, 0.2], [0.5, 0.5], [0.97, 0.33]] {
            for x in [[0.3, 0.5, 0.7], [2.0, 0.0, -0.1]] {
                assert_eq!(grain(&params, at, x), x);
            }
        }
    }

    #[test]
    fn grain_moves_every_channel_alike_within_its_amplitude() {
        let roughness = 0.6;
        let params = grain_op([1.0, 0.25, roughness], &whole()).params;
        let most = GRAIN_AMPLITUDE * (1.0 + roughness) / 1.0_f32.hypot(roughness);
        let mut moved = Vec::new();
        for y in 0..20_u32 {
            for x in 0..30_u32 {
                let at = [(x as f32 + 0.5) / 30.0, (y as f32 + 0.5) / 20.0];
                let out = grain(&params, at, [0.5; 3]);
                assert_eq!(out[0], out[1]);
                assert_eq!(out[1], out[2]);
                moved.push(out[0] - 0.5);
            }
        }
        assert!(moved.iter().all(|m| m.abs() <= most + 1e-6), "{most}");
        assert!(moved.iter().any(|m| m.abs() > GRAIN_SEEN * most));
    }

    #[test]
    fn grain_drawn_smaller_than_a_grain_fades_by_how_much_of_a_pixel_a_grain_covers() {
        let size = 0.25;
        let cell = GRAIN_LEAST + GRAIN_REACH * size;
        let amplitude = |scale: f32| {
            grain_op([1.0, size, 0.5], &FinishGeometry { scale, ..whole() }).params[2][3]
        };
        assert_eq!(amplitude(1.0), GRAIN_AMPLITUDE);
        assert_eq!(amplitude(2.0), GRAIN_AMPLITUDE);
        assert_eq!(amplitude(0.1), GRAIN_AMPLITUDE * (cell * 0.1));
    }

    #[test]
    fn grain_is_of_the_pixels_of_the_output_wherever_they_are_cut_from() {
        // The pixel (12.5, 7.5) of an output that is the whole of a picture of 300 × 200, and of
        // one cut from (100, 50) of a picture of 400 × 200.
        let cut = FinishGeometry::of_corners(
            [[-100.0, -50.0], [300.0, -50.0], [-100.0, 150.0]],
            (200, 100),
            1.0,
        );
        let grained = |geometry: &FinishGeometry, at: [f32; 2]| {
            grain(&grain_op([1.0, 0.5, 0.5], geometry).params, at, [0.5; 3])[0]
        };
        let of_whole = grained(&whole(), [12.5 / 300.0, 7.5 / 200.0]);
        let of_cut = grained(&cut, [112.5 / 400.0, 57.5 / 200.0]);
        assert!(
            (of_whole - of_cut).abs() < SAME_GRAIN,
            "{of_whole} {of_cut}"
        );
    }

    #[test]
    fn value_noise_is_its_lattice_at_the_corners_of_its_cells_and_smooth_between() {
        for seed in [0, 1] {
            for corner in [[0.0, 0.0], [3.0, -2.0], [-7.0, 11.0]] {
                let value = value_noise(corner, seed);
                assert_eq!(value, lattice(corner[0], corner[1], seed));
                assert!((-1.0..1.0).contains(&value), "{value}");
            }
            // Its slope is at most 3 a cell: 1.5 of the smooth step, times 2 between two corners.
            for p in [[0.3, 0.4], [5.7, -1.2]] {
                let moved = value_noise([p[0] + 1e-3, p[1]], seed) - value_noise(p, seed);
                assert!(moved.abs() <= 3e-3 + 1e-6, "{moved}");
            }
        }
        assert_ne!(lattice(2.0, 3.0, 0), lattice(2.0, 3.0, 1));
    }

    #[test]
    fn the_corners_of_the_upright_picture_on_the_output_take_its_points_to_the_crop() {
        let plain = whole();
        assert_eq!(plain.upright_to_crop, [2.0, 0.0, 0.0, 2.0, -1.0, -1.0]);
        assert_eq!(plain.output, [300.0, 200.0]);
        // A crop of 200 × 100 from (100, 50) of a picture of 400 × 200, drawn at half its size.
        let cut = FinishGeometry::of_corners(
            [[-100.0, -50.0], [300.0, -50.0], [-100.0, 150.0]],
            (200, 100),
            0.5,
        );
        let [across, down] = rows(&cut);
        assert_eq!(crop([0.5, 0.5], across, down), [0.0, 0.0]);
        assert_eq!(crop([0.25, 0.25], across, down), [-1.0, -1.0]);
        assert_eq!(crop([0.75, 0.75], across, down), [1.0, 1.0]);
        assert_eq!(cut.scale, 0.5);
        // Turned a quarter clockwise: the top left of the upright picture is the top right of the
        // output, and its bottom right the output's bottom left.
        let turned =
            FinishGeometry::of_corners([[200.0, 0.0], [200.0, 300.0], [0.0, 0.0]], (200, 300), 1.0);
        let [across, down] = rows(&turned);
        assert_eq!(crop([0.0, 0.0], across, down), [1.0, -1.0]);
        assert_eq!(crop([1.0, 1.0], across, down), [-1.0, 1.0]);
    }

    #[test]
    fn a_radius_of_pixels_of_the_picture_is_made_pixels_of_the_reference_frame_by_its_units() {
        // A picture of 6480 × 4320 is 4 of its pixels to a pixel of the reference frame.
        assert_eq!(reference_pixels(2.0, 4.0), 0.5);
        assert_eq!(reference_pixels(1.0, 1.0), 1.0);
        assert_eq!(reference_pixels(1.0, 0.0), 0.0);
        assert_eq!(reference_pixels(f64::NAN, 2.0), 0.0);
    }
}
