//! What the retouching tools (healing, spot healing, clone, patch, red eye, fill) and the AI
//! remove job share (spec §9.1, §9.2): the Laplace correction of a seam, and a patch written
//! into the Retouch layer.
//!
//! - [`harmonic`]: the unknown samples of a problem made harmonic (Δg = 0 there, the known
//!   fixed), on the card by the Poisson pass of the compositor (made once for a card and kept),
//!   or on the processor where there is no card or it fails.
//! - [`seam_corrected`]: a source laid over a destination inside a mask with the Laplace
//!   correction of its seam: S + g, g harmonic inside the mask and D − S outside it, so that the
//!   result has the destination's colour at the seam and the source's texture inside.
//! - [`write_patch`]: a patch written into the Retouch layer of the current version as the
//!   tools find it (spec §7.7), or into one to be made (placed by spec §3.11), by a mask: each
//!   sample becomes the layer's sample there moved toward the patch's by the mask (all of the way
//!   where it is 255), premultiplied linear Rec.2020, only the tiles that change written; with
//!   the op that sets it (`set_layer` of the content, or `add_layer` of a new layer).
//!
//! A patch is in picture pixels; a Retouch layer placed by a transform (one moved by the move
//! tool) is written in its own pixels, the patch sampled where each of them lies on the picture;
//! a layer whose set does not reach the patch is grown to hold it (by whole tiles to its left and
//! top, its transform moved with them, so that nothing it holds moves on the picture).

#![allow(
    dead_code,
    reason = "the helpers of the retouching tools of wave 3 and of the AI remove job, written in \
              wave 2"
)]

use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use columbina_compose::poisson::{harmonic_cpu, PoissonPass, Problem, CYCLES};
use columbina_compose::Gpu;
use columbina_model::layers::{Affine, Hash, LayerContent};
use columbina_model::Look;
use columbina_pixels::{read_rgba, write_rgba, Format, PixelsError, Plane, Rect, Store, TileSet};
use serde_json::{json, Value};

use crate::log::log;
use crate::photo::tools::{ops, stroke, target};
use crate::rpc::{self, Fault};

/// The Poisson pass made last, and the card it is of.
type Kept = Option<(Weak<Gpu>, Arc<PoissonPass>)>;

/// The Poisson pass of the card asked for last: made once for a card, and kept.
static PASS: OnceLock<Mutex<Kept>> = OnceLock::new();

/// The Poisson pass of `gpu`: kept, or made and kept.
fn pass_of(gpu: &Arc<Gpu>) -> Arc<PoissonPass> {
    let mut kept = PASS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some((card, pass)) = kept.as_ref() {
        if card.upgrade().is_some_and(|card| Arc::ptr_eq(&card, gpu)) {
            return Arc::clone(pass);
        }
    }
    let made = Arc::new(PoissonPass::new(gpu));
    *kept = Some((Arc::downgrade(gpu), Arc::clone(&made)));
    made
}

/// g made harmonic on the unknown samples of `problem` (spec §9.2): on the card through
/// `columbina_compose::poisson::PoissonPass` where `gpu` is given and it does not fail, else
/// `harmonic_cpu`; [`CYCLES`] V-cycles.
#[must_use]
pub fn harmonic(gpu: Option<&Arc<Gpu>>, problem: &Problem<'_>) -> Vec<[f32; 4]> {
    if let Some(gpu) = gpu {
        match pass_of(gpu).harmonic(gpu, problem, CYCLES) {
            Ok(values) => return values,
            Err(error) => log(
                "retouch_card",
                &json!({"message": format!("the Poisson pass ran on the processor: {error}")}),
            ),
        }
    }
    harmonic_cpu(problem, CYCLES)
}

/// `source` laid over `dest` inside `mask` with the Laplace correction of its seam (spec §9.2:
/// S + g, g = D − S on ∂M), premultiplied linear Rec.2020, all three of one size (`rect` of the
/// caller's): `dest` where the mask is 0, the corrected source where it is not. Laid into the
/// Retouch layer by the same mask ([`write_patch`]), its soft edge stays soft. `dest` as it is
/// where the sizes differ.
#[must_use]
pub fn seam_corrected(
    gpu: Option<&Arc<Gpu>>,
    dest: &Plane<[f32; 4]>,
    source: &Plane<[f32; 4]>,
    mask: &Plane<u8>,
) -> Plane<[f32; 4]> {
    let size = (dest.width, dest.height);
    if (source.width, source.height) != size || (mask.width, mask.height) != size {
        return dest.clone();
    }
    let (values, known) = columbina_retouch::heal::boundary_problem(dest, source, mask);
    let problem = Problem {
        width: size.0,
        height: size.1,
        values: &values,
        known: &known,
    };
    let correction = harmonic(gpu, &problem);
    if correction.len() != source.data.len() {
        return dest.clone();
    }
    let data = source
        .data
        .iter()
        .zip(&correction)
        .map(|(laid, g)| std::array::from_fn(|channel| laid[channel] + g[channel]))
        .collect();
    Plane {
        width: size.0,
        height: size.1,
        data,
    }
}

/// What [`write_patch`] wrote: the Retouch layer (none: a new one, its id to be made), its
/// content as it is now, and the op that sets it (`add_layer` or `set_layer`).
#[derive(Clone, Debug, PartialEq)]
pub struct RetouchWrite {
    pub layer: Option<String>,
    pub content: LayerContent,
    pub op: Value,
}

/// The Retouch layer of the current version of `photo` (`look`) as spec §7.7 finds it (the
/// layer `spec_layer` given by the page, else the topmost marked `retouch` below the grade layer,
/// else a new one named `name`, placed by spec §3.11), and `patch` written into its tiles at
/// `origin` (picture pixels) by `mask` (of the patch's size: each sample moved toward the
/// patch's by the mask over 255), staged or persisted (`persist`), with the op that sets it. A
/// layer that a generative model painted into is marked so (`generated`), and stays so.
///
/// # Errors
/// The patch and the mask are not of one size (`-32602`); the layer's set, or a tile of it,
/// cannot be read or written (`-32002`, `missing_pixels`, `pixels_format`).
#[allow(
    clippy::too_many_arguments,
    reason = "the parts of spec §9.1's write_patch, with the photo that its op names"
)]
pub fn write_patch(
    store: &Store,
    photo: &str,
    look: &Look,
    spec_layer: Option<&str>,
    name: &str,
    origin: (i64, i64),
    patch: &Plane<[f32; 4]>,
    mask: &Plane<u8>,
    generated: bool,
    persist: bool,
) -> Result<RetouchWrite, Fault> {
    if (patch.width, patch.height) != (mask.width, mask.height) {
        return Err(Fault::params(format!(
            "a patch of {}×{} is written by a mask of its size, not {}×{}",
            patch.width, patch.height, mask.width, mask.height
        )));
    }
    let found = target::retouch_layer_of(look, spec_layer);
    let content = found.layer.as_ref().map(|layer| &layer.content);
    let (base, transform, retouch, was_generated) = if let Some(LayerContent::Pixel {
        pixels,
        transform,
        retouch,
        generated,
    }) = content
    {
        (set_of(store, pixels)?, *transform, *retouch, *generated)
    } else {
        // A new one: a set that grows to hold what is written into it.
        (
            TileSet::new(Format::Rgba16f, 1, 1, 1),
            Affine::IDENTITY,
            true,
            false,
        )
    };
    let Some(mut on) = on_layer(patch, mask, origin, &transform) else {
        return Err(Fault::params(
            "the Retouch layer's transform has no inverse: a patch cannot be written into it",
        ));
    };
    if found.layer.is_none() {
        // A new layer lies on the picture as it is: what is left of it or above it is nothing.
        on = within_picture(on);
    }
    let wanted = [
        float(on.origin.0),
        float(on.origin.1),
        float(on.origin.0 + i64::from(on.patch.width)),
        float(on.origin.1 + i64::from(on.patch.height)),
    ];
    let (base, transform) = stroke::grown(&base, &transform, wanted).unwrap_or((base, transform));
    // Where the set grew to its left and top, the patch moved with its tiles.
    let moved = transform
        .inverse()
        .map_or((0, 0), |inverse| shift_between(&on.transform, &inverse));
    let at = (on.origin.0 + moved.0, on.origin.1 + moved.1);
    let rect = Rect {
        x0: at.0,
        y0: at.1,
        x1: at.0 + i64::from(on.patch.width),
        y1: at.1 + i64::from(on.patch.height),
    };
    let old = read_rgba(store, &base, rect, 0).map_err(|error| pixels_fault(&error))?;
    let laid = lay(&old, &on.patch, &on.mask);
    let set = write_rgba(store, &base, at, &laid, persist).map_err(|error| pixels_fault(&error))?;
    let digest = if persist {
        store.put_set(&set).map_err(|error| pixels_fault(&error))?
    } else {
        store.stage_set(set)
    };
    let content = LayerContent::Pixel {
        pixels: Hash(digest.hex()),
        transform,
        retouch,
        generated: was_generated || generated,
    };
    let (layer, op) = if let Some(layer) = &found.layer {
        (
            Some(layer.id.clone()),
            ops::set_content_json(photo, &layer.id, &content),
        )
    } else {
        let made = target::made_layer(name, content.clone());
        (None, ops::add_layer_json(photo, &made, None))
    };
    Ok(RetouchWrite { layer, content, op })
}

/// The set named by `pixels`.
fn set_of(store: &Store, pixels: &Hash) -> Result<TileSet, Fault> {
    let digest = columbina_pixels::Digest::parse(&pixels.0).ok_or_else(|| {
        Fault::new(rpc::CANNOT_READ, format!("{} names no set", pixels.0))
            .with_data(json!({"reason": "missing_pixels", "hash": pixels.0}))
    })?;
    Ok(store
        .set(&digest)
        .map_err(|error| pixels_fault(&error))?
        .as_ref()
        .clone())
}

/// The fault of what the pixel store cannot do.
fn pixels_fault(error: &PixelsError) -> Fault {
    let reason = if matches!(error, PixelsError::Format(_)) {
        "pixels_format"
    } else {
        "missing_pixels"
    };
    Fault::new(rpc::CANNOT_READ, error.to_string()).with_data(json!({"reason": reason}))
}

/// A patch in a layer's own pixels: its samples, its mask, where its first sample is, and the
/// transform it was taken through.
struct OnLayer {
    patch: Plane<[f32; 4]>,
    mask: Plane<u8>,
    origin: (i64, i64),
    transform: Affine,
}

/// `patch` and `mask` (at `origin`, picture pixels) in the own pixels of a layer placed by
/// `transform`: moved, where it is a translation by whole pixels; else sampled (bilinearly)
/// where each pixel of the layer lies on the picture. None where it has no inverse.
fn on_layer(
    patch: &Plane<[f32; 4]>,
    mask: &Plane<u8>,
    origin: (i64, i64),
    transform: &Affine,
) -> Option<OnLayer> {
    if let Some(by) = whole_translation(transform) {
        return Some(OnLayer {
            patch: patch.clone(),
            mask: mask.clone(),
            origin: (origin.0 - by.0, origin.1 - by.1),
            transform: *transform,
        });
    }
    let inverse = transform.inverse()?;
    let (width, height) = (f64::from(patch.width), f64::from(patch.height));
    let (x, y) = (float(origin.0), float(origin.1));
    let [left, top, wide, high] = stroke::on_picture([x, y, x + width, y + height], &inverse);
    let first = (left.floor(), top.floor());
    let count_of = |length: f64, from: f64, start: f64| {
        let end = (start + length).ceil();
        u32::try_from(end_minus(end, from)).unwrap_or(0).min(16_384)
    };
    let (columns, rows) = (count_of(wide, first.0, left), count_of(high, first.1, top));
    let mut samples = Plane::new(columns, rows, [0.0_f32; 4]);
    let mut shares = Plane::new(columns, rows, 0_u8);
    for row in 0..rows {
        for column in 0..columns {
            let centre = (
                first.0 + f64::from(column) + 0.5,
                first.1 + f64::from(row) + 0.5,
            );
            let (px, py) = transform.apply(centre);
            let (u, v) = (px - x - 0.5, py - y - 0.5);
            if let Some((sample, share)) = sampled_at(patch, mask, u, v) {
                *samples.at_mut(column, row) = sample;
                *shares.at_mut(column, row) = share;
            }
        }
    }
    Some(OnLayer {
        patch: samples,
        mask: shares,
        origin: (whole(first.0), whole(first.1)),
        transform: *transform,
    })
}

/// `on` without its samples left of the picture or above it (at a place below 0).
fn within_picture(on: OnLayer) -> OnLayer {
    let skip = |at: i64| u32::try_from((-at).max(0)).unwrap_or(u32::MAX);
    let (left, top) = (skip(on.origin.0), skip(on.origin.1));
    if left == 0 && top == 0 {
        return on;
    }
    let columns = on.patch.width.saturating_sub(left);
    let rows = on.patch.height.saturating_sub(top);
    let mut patch = Plane::new(columns, rows, [0.0_f32; 4]);
    let mut mask = Plane::new(columns, rows, 0_u8);
    for row in 0..rows {
        for column in 0..columns {
            *patch.at_mut(column, row) = on.patch.at(column + left, row + top);
            *mask.at_mut(column, row) = on.mask.at(column + left, row + top);
        }
    }
    OnLayer {
        patch,
        mask,
        origin: (on.origin.0.max(0), on.origin.1.max(0)),
        transform: on.transform,
    }
}

/// `value` as a float: a place on a picture, far within 2^52.
#[allow(
    clippy::cast_precision_loss,
    reason = "a place on a picture, far within 2^52"
)]
fn float(value: i64) -> f64 {
    value as f64
}

/// `end − from` as a count of samples, 0 where it is not more than 0.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a count of samples, held to 16384 by the caller"
)]
fn end_minus(end: f64, from: f64) -> i64 {
    let count = (end - from).clamp(0.0, 16_384.0);
    count as i64
}

/// `value`, a whole number, as one.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a place on a picture, a whole number of pixels"
)]
fn whole(value: f64) -> i64 {
    value.clamp(-1.0e12, 1.0e12) as i64
}

/// The translation of `transform` by whole pixels, where that is all it is.
#[allow(clippy::float_cmp, reason = "a translation by whole pixels, exactly")]
fn whole_translation(transform: &Affine) -> Option<(i64, i64)> {
    let [across, down_of_across, across_of_down, down, right, lower] = transform.0;
    let plain = across == 1.0 && down_of_across == 0.0 && across_of_down == 0.0 && down == 1.0;
    let whole_pixels = right.fract() == 0.0 && lower.fract() == 0.0;
    (plain && whole_pixels).then(|| (whole(right), whole(lower)))
}

/// How many whole pixels a point of a layer moved between two of its placings: `before` (layer
/// pixels to picture pixels) then `after_inverse` (picture pixels to the layer's own, as it is
/// now), at its origin.
fn shift_between(before: &Affine, after_inverse: &Affine) -> (i64, i64) {
    let (x, y) = after_inverse.apply(before.apply((0.0, 0.0)));
    (whole(x.round()), whole(y.round()))
}

/// The patch's sample and mask at `(u, v)` of its own samples (their centres at whole numbers),
/// read between the four about it; none outside it.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "places within the patch, checked first; a mask of 0 to 255"
)]
fn sampled_at(patch: &Plane<[f32; 4]>, mask: &Plane<u8>, u: f64, v: f64) -> Option<([f32; 4], u8)> {
    let (width, height) = (f64::from(patch.width), f64::from(patch.height));
    if !(u > -1.0 && v > -1.0 && u < width && v < height) {
        return None;
    }
    let (left, top) = (u.floor(), v.floor());
    let (fx, fy) = ((u - left) as f32, (v - top) as f32);
    let (left, top) = (left as i64, top as i64);
    let weights = [
        (left, top, (1.0 - fx) * (1.0 - fy)),
        (left + 1, top, fx * (1.0 - fy)),
        (left, top + 1, (1.0 - fx) * fy),
        (left + 1, top + 1, fx * fy),
    ];
    let mut sample = [0.0_f32; 4];
    let mut share = 0.0_f32;
    for (column, row, weight) in weights {
        let (Some(of_patch), Some(of_mask)) = (patch.get(column, row), mask.get(column, row))
        else {
            continue;
        };
        for (total, channel) in sample.iter_mut().zip(of_patch) {
            *total += weight * channel;
        }
        share += weight * f32::from(of_mask);
    }
    Some((sample, share.round().clamp(0.0, 255.0) as u8))
}

/// `old` with `patch` laid on it by `mask`: each sample moved toward the patch's by the mask over
/// 255, premultiplied.
fn lay(old: &Plane<[f32; 4]>, patch: &Plane<[f32; 4]>, mask: &Plane<u8>) -> Plane<[f32; 4]> {
    let data = old
        .data
        .iter()
        .zip(&patch.data)
        .zip(&mask.data)
        .map(|((below, laid), share)| {
            let k = f32::from(*share) / 255.0;
            std::array::from_fn(|channel| below[channel] + k * (laid[channel] - below[channel]))
        })
        .collect();
    Plane {
        width: old.width,
        height: old.height,
        data,
    }
}
