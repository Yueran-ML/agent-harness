//! The healing brush (photo spec §7.7, §9.2), and what the retouching tools beside it share:
//! the clone stamp (`clone`), spot healing (`spot_heal`), the patch tool (`patch`) and red eye
//! (`red_eye`).
//!
//! # The healing brush
//!
//! Alt+click sets the source point. A stroke lays round dabs of the tool's size along the
//! pointer (§7.9a's spacing and smoothing), their edges soft by its hardness; the union of them
//! is the stroke's mask M. While it is drawn, the pixels of the source shifted by the stroke's
//! offset Δ (the destination less the source, in whole pixels) are shown inside M through a
//! pending look of the Retouch layer. On up, off the monitor's thread (`Commit::finish`), D (the
//! destination) and S (the source shifted by Δ) are sampled as the tool samples (§9.1); S is
//! corrected by g, harmonic inside M and D − S on its edge (`retouch::seam_corrected`, on the
//! card that the commit captured, on the processor where that fails); the result is laid into D
//! by M's soft edge and written, opaque, into the Retouch layer: one `set_layer`, or the
//! `add_layer` of a new Retouch layer placed below the lowest warp (§3.11), one step.
//!
//! Aligned, Δ is set by the first stroke after an Alt+click and kept for every stroke after it,
//! so that the source follows the brush; not aligned, each stroke samples from the source point
//! again.
//!
//! # What the retouching tools share
//!
//! - [`Target`]: the Retouch layer of §7.7 (the layer that the page chose where it is an
//!   unlocked pixel layer, else the topmost pixel layer marked `retouch` below the grade layer),
//!   or the new one that the first stroke makes, as `retouch::write_patch` finds or plans it.
//! - [`Pixels`]: what the tools sample (§9.1): "current and below" (the zone-L composite of the
//!   background and the layers up to and including the Retouch layer), the Retouch layer alone,
//!   or zone L whole; [`Stacked`] reads them through `stack::composite_until`.
//! - [`Path`] and [`Coverage`]: the dabs of a stroke and what they cover.
//! - [`Patch`], [`Healing`] and [`commit`]: what a stroke writes, the Laplace correction, and the
//!   commit, whose work reads the project again off the monitor's thread, so that a stroke that
//!   follows one still being committed lays its pixels over it; a stroke is refused as stale only
//!   where its version, or its Retouch layer, changed between that reading and the transaction.
//! - [`with_write`] and [`Staged`]: the pending look of a stroke and what it stages (§5.3).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use columbina_compose::Gpu;
use columbina_model::grade::Composite;
use columbina_model::layers::{self, Hash, Layer, LayerContent, GRADE_LAYER};
use columbina_model::{Look, Project};
use columbina_pixels::{Digest, PixelsError, Plane, Rect, Store};
use columbina_view::{Button, Cursor, PointerKind};
use serde_json::Value;

use super::{
    Action, Changed, Commit, Paint, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec,
};
use crate::photo::draw;
use crate::photo::jobs::EngineParts;
use crate::photo::retouch::{self, RetouchWrite};
use crate::photo::stack::{self, StackParts};
use crate::photo::still::Wanted;
use crate::photo::Library;
use crate::rpc::Fault;

/// The name of a Retouch layer that a stroke makes where the page gives none (§7.2).
pub(super) const RETOUCH_NAME: &str = "Retouch";

/// The id that a new Retouch layer has in a pending look, before its stroke is applied and the
/// model gives it its own: none that the model makes.
const PENDING_LAYER: &str = "pending";

/// How many pixels about a stroke's mask its commit reads: the edge that the Laplace correction
/// is held to (§9.2), and a pixel more.
pub(super) const MARGIN: i64 = 2;

/// The side of the tiles that a stroke's coverage is kept by, in pixels.
const SIDE: i64 = 256;

/// The samples of a tile of a stroke's coverage.
const SIDE_SAMPLES: usize = 65_536;

/// How often a stroke's preview is drawn at most (§7.6 step 2: every 16 ms).
pub(super) const PREVIEW_EVERY: Duration = Duration::from_millis(16);

/// The spacing of the dabs, of the brush's size, and the smoothing of the points of a stroke
/// (§7.9a, as the brush has them).
pub(super) const SPACING: f64 = 0.25;
pub(super) const SMOOTHING: f64 = 0.1;

/// The least and the most that a brush is across, in picture pixels (§7.7's `size`).
pub(super) const SIZES: (f64, f64) = (1.0, 5000.0);

/// The size and hardness of the healing brush and of the clone stamp unless set (§7.7).
const SIZE: f64 = 40.0;
const HARDNESS: f64 = 0.5;

// --- Options ---------------------------------------------------------------------------------

/// The refusal of option `key` given as what it may not be.
pub(super) fn bad_option(key: &str) -> ToolRefusal {
    ToolRefusal {
        reason: "options",
        message: format!("the option {key} is not one that this tool takes"),
    }
}

/// Option `key` of `options`, a number from `least` to `most`, where it is given.
///
/// # Errors
/// It is given and is not such a number (`options`).
pub(super) fn number(
    options: &Value,
    key: &str,
    least: f64,
    most: f64,
) -> Result<Option<f64>, ToolRefusal> {
    let Some(value) = options.get(key).filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    value
        .as_f64()
        .filter(|given| given.is_finite() && (least..=most).contains(given))
        .map(Some)
        .ok_or_else(|| bad_option(key))
}

/// Option `key` of `options`, a share from 0 to 1, where it is given.
///
/// # Errors
/// It is given and is not such a number (`options`).
pub(super) fn share_of(options: &Value, key: &str) -> Result<Option<f32>, ToolRefusal> {
    Ok(number(options, key, 0.0, 1.0)?.map(single))
}

/// Option `key` of `options`, true or false, where it is given.
///
/// # Errors
/// It is given and is neither (`options`).
pub(super) fn flag(options: &Value, key: &str) -> Result<Option<bool>, ToolRefusal> {
    let Some(value) = options.get(key).filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    value.as_bool().map(Some).ok_or_else(|| bad_option(key))
}

/// Option `key` of `options`, one of `words`, where it is given.
///
/// # Errors
/// It is given and is none of them (`options`).
pub(super) fn word(
    options: &Value,
    key: &str,
    words: &[&'static str],
) -> Result<Option<&'static str>, ToolRefusal> {
    let Some(value) = options.get(key).filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    value
        .as_str()
        .and_then(|given| words.iter().copied().find(|word| *word == given))
        .map(Some)
        .ok_or_else(|| bad_option(key))
}

/// Refuse a binding that asks a retouching tool to paint a mask: they paint the pixels of the
/// Retouch layer (§7.7).
///
/// # Errors
/// `spec` asks for a mask (`target`).
pub(super) fn pixels_only(spec: &ToolSpec) -> Result<(), ToolRefusal> {
    if spec.paint == Paint::Pixels {
        Ok(())
    } else {
        Err(ToolRefusal {
            reason: "target",
            message: "the retouching tools paint the pixels of the Retouch layer, not a mask"
                .to_owned(),
        })
    }
}

/// The name of the Retouch layer that the tool of `spec` makes: the page's, else English.
pub(super) fn name_of(spec: &ToolSpec) -> String {
    spec.name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| RETOUCH_NAME.to_owned())
}

/// What a retouching tool samples (§9.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sample {
    /// The zone-L composite of the background and the layers up to and including the Retouch
    /// layer (the grade layer, and the layers above the Retouch layer, left out).
    CurrentAndBelow,
    /// The Retouch layer alone.
    Current,
    /// The composite of zone L whole.
    All,
}

impl Sample {
    /// The option `sample` of `options`, where it is given.
    ///
    /// # Errors
    /// It is not one of `current_and_below`, `current` and `all` (`options`).
    pub(super) fn of(options: &Value) -> Result<Option<Sample>, ToolRefusal> {
        let given = word(options, "sample", &["current_and_below", "current", "all"])?;
        Ok(given.map(|word| match word {
            "current" => Sample::Current,
            "all" => Sample::All,
            _ => Sample::CurrentAndBelow,
        }))
    }
}

// --- Refusals and faults --------------------------------------------------------------------

/// A fault of drawing or of the pixel store, as a tool's refusal: its reason where it is one
/// that the page knows, else `failed`.
pub(super) fn refusal(fault: &Fault) -> ToolRefusal {
    let reason = fault
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str);
    let reason = match reason {
        Some("missing_pixels") => "missing_pixels",
        Some("pixels") => "pixels",
        Some("draw") => "draw",
        Some("missing") => "missing",
        _ => "failed",
    };
    ToolRefusal {
        reason,
        message: fault.message.clone(),
    }
}

/// What the pixel store could not do, as a fault (`-32002`, `pixels`).
pub(super) fn pixels_fault(error: &PixelsError) -> Fault {
    Fault::new(
        crate::rpc::CANNOT_READ,
        format!("the pixels of the photo cannot be read or written: {error}"),
    )
    .with_data(serde_json::json!({ "reason": "pixels" }))
}

/// The refusal of a stroke whose photo changed under it (§7.6 step 3: `stale`).
pub(super) fn stale() -> ToolRefusal {
    ToolRefusal {
        reason: "stale",
        message: "the photo changed while the stroke was drawn, and nothing of it was applied"
            .to_owned(),
    }
}

// --- Numbers ---------------------------------------------------------------------------------

/// `value` rounded to the nearest whole number (0 for no number): a place among pixels.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a place among the pixels of a picture, held far within i64 first"
)]
pub(super) fn whole(value: f64) -> i64 {
    if value.is_finite() {
        value.round().clamp(-1.0e15, 1.0e15) as i64
    } else {
        0
    }
}

/// `value` rounded down to a whole number (0 for no number).
#[allow(
    clippy::cast_possible_truncation,
    reason = "a place among the pixels of a picture, held far within i64 first"
)]
pub(super) fn below(value: f64) -> i64 {
    if value.is_finite() {
        value.floor().clamp(-1.0e15, 1.0e15) as i64
    } else {
        0
    }
}

/// `value` rounded up to a whole number (0 for no number).
#[allow(
    clippy::cast_possible_truncation,
    reason = "a place among the pixels of a picture, held far within i64 first"
)]
pub(super) fn above(value: f64) -> i64 {
    if value.is_finite() {
        value.ceil().clamp(-1.0e15, 1.0e15) as i64
    } else {
        0
    }
}

/// A place among pixels, as a number.
#[allow(
    clippy::cast_precision_loss,
    reason = "a place among the pixels of a picture, far below 2^52"
)]
pub(super) fn float(value: i64) -> f64 {
    value as f64
}

/// A setting of a tool, as the single floats that pixels are made in.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a share or a size of a tool, which a single float holds"
)]
pub(super) fn single(value: f64) -> f32 {
    value as f32
}

/// A share from 0 to 1 as a byte of a mask (255 for 1).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 0..=255 and rounded first"
)]
pub(super) fn byte(share: f32) -> u8 {
    (share.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A byte of a mask as a share from 0 to 1.
pub(super) fn share(value: u8) -> f32 {
    f32::from(value) / 255.0
}

/// The offset from `from` to `to` in whole pixels.
pub(super) fn offset_between(from: [f64; 2], to: [f64; 2]) -> (i64, i64) {
    (whole(to[0] - from[0]), whole(to[1] - from[1]))
}

// --- Rectangles ------------------------------------------------------------------------------

/// Whether `rect` holds no pixel.
pub(super) fn is_empty(rect: Rect) -> bool {
    rect.x1 <= rect.x0 || rect.y1 <= rect.y0
}

/// How many pixels `rect` holds across and down (none of a rectangle that holds none).
pub(super) fn size_of(rect: Rect) -> (u32, u32) {
    (
        u32::try_from(rect.x1 - rect.x0).unwrap_or(0),
        u32::try_from(rect.y1 - rect.y0).unwrap_or(0),
    )
}

/// The rectangle that holds both.
pub(super) fn union(a: Rect, b: Rect) -> Rect {
    Rect {
        x0: a.x0.min(b.x0),
        y0: a.y0.min(b.y0),
        x1: a.x1.max(b.x1),
        y1: a.y1.max(b.y1),
    }
}

/// What `a` and `b` have in common (maybe nothing).
pub(super) fn common(a: Rect, b: Rect) -> Rect {
    Rect {
        x0: a.x0.max(b.x0),
        y0: a.y0.max(b.y0),
        x1: a.x1.min(b.x1),
        y1: a.y1.min(b.y1),
    }
}

/// What of `rect` lies within a picture of `picture` pixels (maybe nothing).
pub(super) fn clipped(rect: Rect, picture: (u32, u32)) -> Rect {
    common(
        rect,
        Rect {
            x0: 0,
            y0: 0,
            x1: i64::from(picture.0),
            y1: i64::from(picture.1),
        },
    )
}

/// `rect` grown by `by` pixels each way and clipped to the picture.
pub(super) fn grown(rect: Rect, by: i64, picture: (u32, u32)) -> Rect {
    clipped(
        Rect {
            x0: rect.x0 - by,
            y0: rect.y0 - by,
            x1: rect.x1 + by,
            y1: rect.y1 + by,
        },
        picture,
    )
}

/// `rect` moved by `by`.
pub(super) fn moved(rect: Rect, by: (i64, i64)) -> Rect {
    Rect {
        x0: rect.x0 + by.0,
        y0: rect.y0 + by.1,
        x1: rect.x1 + by.0,
        y1: rect.y1 + by.1,
    }
}

/// `rect` held within the picture, a pixel each way at least: the pixels of the picture's edge
/// nearest it where it lies beyond it.
fn held(rect: Rect, picture: (u32, u32)) -> Rect {
    let (width, height) = (i64::from(picture.0.max(1)), i64::from(picture.1.max(1)));
    let x0 = rect.x0.clamp(0, width - 1);
    let y0 = rect.y0.clamp(0, height - 1);
    Rect {
        x0,
        y0,
        x1: rect.x1.clamp(x0 + 1, width),
        y1: rect.y1.clamp(y0 + 1, height),
    }
}

/// `rect` as a pending look tells what changed: `[x, y, width, height]` of the picture.
pub(super) fn xywh(rect: Rect) -> [f64; 4] {
    [
        float(rect.x0),
        float(rect.y0),
        float(rect.x1 - rect.x0),
        float(rect.y1 - rect.y0),
    ]
}

/// The place of pixel (x, y) of the picture in a plane over `rect`, where it lies within it.
pub(super) fn index_in(rect: Rect, x: i64, y: i64) -> Option<usize> {
    if x < rect.x0 || y < rect.y0 || x >= rect.x1 || y >= rect.y1 {
        return None;
    }
    let width = rect.x1 - rect.x0;
    usize::try_from((y - rect.y0) * width + (x - rect.x0)).ok()
}

/// The pixels of `rect` of `plane`, which holds `region` of the same picture: the default (0)
/// where `rect` reaches beyond `region`.
pub(super) fn cropped<T: Copy + Default>(plane: &Plane<T>, region: Rect, rect: Rect) -> Plane<T> {
    let (width, height) = size_of(rect);
    let mut out = Plane::new(width, height, T::default());
    let both = common(region, rect);
    for y in both.y0..both.y1 {
        for x in both.x0..both.x1 {
            if let (Some(to), Some(from)) = (index_in(rect, x, y), index_in(region, x, y)) {
                if let Some(value) = plane.data.get(from) {
                    out.data[to] = *value;
                }
            }
        }
    }
    out
}

/// The rectangles of the tiles of [`SIDE`] pixels that `rect` lies over, each cut to `rect`, by
/// the tile's column and row.
fn tiles_of(rect: Rect) -> Vec<((i64, i64), Rect)> {
    if is_empty(rect) {
        return vec![];
    }
    let mut found = vec![];
    for row in rect.y0.div_euclid(SIDE)..=(rect.y1 - 1).div_euclid(SIDE) {
        for column in rect.x0.div_euclid(SIDE)..=(rect.x1 - 1).div_euclid(SIDE) {
            let tile = Rect {
                x0: column * SIDE,
                y0: row * SIDE,
                x1: (column + 1) * SIDE,
                y1: (row + 1) * SIDE,
            };
            found.push(((column, row), common(tile, rect)));
        }
    }
    found
}

/// The place of pixel (x, y) of the picture within its tile of [`SIDE`] pixels.
fn in_tile(x: i64, y: i64) -> usize {
    usize::try_from(y.rem_euclid(SIDE) * SIDE + x.rem_euclid(SIDE)).unwrap_or(0)
}

// --- Strokes ---------------------------------------------------------------------------------

/// A dab of a round brush: its centre and radius, in picture pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Dab {
    pub(super) centre: [f64; 2],
    pub(super) radius: f64,
}

/// Where a stroke lays its dabs (§7.9a): the points it is given smoothed by an exponential
/// moving average of weight `1 − smoothing` each, a dab every `spacing · size` pixels (half a
/// pixel at least) along the line through them, the first at the down.
#[derive(Clone, Debug)]
pub(super) struct Path {
    /// The last point, smoothed.
    at: [f64; 2],
    radius: f64,
    step: f64,
    smoothing: f64,
    /// How far the stroke has gone since its last dab.
    since: f64,
}

impl Path {
    /// The path of a stroke begun at `at` by a brush of `size` pixels across, and its first dab.
    pub(super) fn start(at: [f64; 2], size: f64, spacing: f64, smoothing: f64) -> (Path, Dab) {
        let radius = 0.5 * size;
        let path = Path {
            at,
            radius,
            step: (spacing * size).max(0.5),
            smoothing: smoothing.clamp(0.0, 0.99),
            since: 0.0,
        };
        (path, Dab { centre: at, radius })
    }

    /// The dabs that the stroke lays as it goes on to `point`.
    pub(super) fn to(&mut self, point: [f64; 2]) -> Vec<Dab> {
        let weight = 1.0 - self.smoothing;
        let next = [
            self.at[0] + weight * (point[0] - self.at[0]),
            self.at[1] + weight * (point[1] - self.at[1]),
        ];
        let length = (next[0] - self.at[0]).hypot(next[1] - self.at[1]);
        let mut dabs = vec![];
        let mut travelled = 0.0;
        while self.since + (length - travelled) >= self.step {
            travelled += self.step - self.since;
            self.since = 0.0;
            let along = travelled / length;
            dabs.push(Dab {
                centre: [
                    self.at[0] + along * (next[0] - self.at[0]),
                    self.at[1] + along * (next[1] - self.at[1]),
                ],
                radius: self.radius,
            });
        }
        if length.is_finite() {
            self.since += length - travelled;
            self.at = next;
        }
        dabs
    }
}

/// The coverage of a dab of radius `radius` at `distance` from its centre (§7.9a): 1 within
/// `hardness · radius`, falling by a smoothstep to 0 at `radius`, 0 beyond.
#[must_use]
pub(super) fn falloff(distance: f64, radius: f64, hardness: f64) -> f64 {
    let inner = hardness.clamp(0.0, 1.0) * radius;
    if distance <= inner {
        1.0
    } else if distance >= radius {
        0.0
    } else {
        let t = (distance - radius) / (inner - radius);
        t * t * (3.0 - 2.0 * t)
    }
}

/// How a dab is laid into the coverage of a stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Lay {
    /// The union of the dabs, the larger of the two at each pixel: the mask of healing.
    Union,
    /// Accumulated by a flow: `S ← S + a·(1 − S)`, `a = flow · c` (the stroke buffer of §7.9a).
    Flow(f32),
}

/// What a stroke covers of the picture: a value from 0 to 1 at each pixel, kept by tiles of
/// [`SIDE`] pixels, none where nothing was laid.
#[derive(Clone, Debug, Default)]
pub(super) struct Coverage {
    tiles: BTreeMap<(i64, i64), Vec<f32>>,
    bounds: Option<Rect>,
}

impl Coverage {
    /// `dab` laid in by `lay`, its edge soft by `hardness`, sampled at the centres of the
    /// pixels of a picture of `picture` pixels: the rectangle of it that the dab reached, none
    /// where it lies beyond it.
    pub(super) fn lay(
        &mut self,
        dab: Dab,
        hardness: f64,
        lay: Lay,
        picture: (u32, u32),
    ) -> Option<Rect> {
        let reach = Rect {
            x0: below(dab.centre[0] - dab.radius),
            y0: below(dab.centre[1] - dab.radius),
            x1: above(dab.centre[0] + dab.radius),
            y1: above(dab.centre[1] + dab.radius),
        };
        let rect = clipped(reach, picture);
        if is_empty(rect) {
            return None;
        }
        for (key, part) in tiles_of(rect) {
            let tile = self
                .tiles
                .entry(key)
                .or_insert_with(|| vec![0.0; SIDE_SAMPLES]);
            for y in part.y0..part.y1 {
                for x in part.x0..part.x1 {
                    let distance =
                        (float(x) + 0.5 - dab.centre[0]).hypot(float(y) + 0.5 - dab.centre[1]);
                    let covered = single(falloff(distance, dab.radius, hardness));
                    if covered <= 0.0 {
                        continue;
                    }
                    let value = &mut tile[in_tile(x, y)];
                    *value = match lay {
                        Lay::Union => value.max(covered),
                        Lay::Flow(flow) => {
                            let alpha = flow.clamp(0.0, 1.0) * covered;
                            *value + alpha * (1.0 - *value)
                        }
                    };
                }
            }
        }
        self.bounds = Some(self.bounds.map_or(rect, |bounds| union(bounds, rect)));
        Some(rect)
    }

    /// The rectangle of the pixels that its dabs reached; none before the first.
    pub(super) fn bounds(&self) -> Option<Rect> {
        self.bounds
    }

    /// Its values over `rect`, row after row: 0 where nothing was laid.
    pub(super) fn plane(&self, rect: Rect) -> Plane<f32> {
        let (width, height) = size_of(rect);
        let mut plane = Plane::new(width, height, 0.0_f32);
        for (key, part) in tiles_of(rect) {
            let Some(tile) = self.tiles.get(&key) else {
                continue;
            };
            for y in part.y0..part.y1 {
                for x in part.x0..part.x1 {
                    if let Some(at) = index_in(rect, x, y) {
                        plane.data[at] = tile[in_tile(x, y)];
                    }
                }
            }
        }
        plane
    }

    /// Its values over `rect` as a mask: 255 for 1.
    pub(super) fn mask(&self, rect: Rect) -> Plane<u8> {
        let plane = self.plane(rect);
        Plane {
            width: plane.width,
            height: plane.height,
            data: plane.data.iter().map(|value| byte(*value)).collect(),
        }
    }
}

// --- The Retouch layer -----------------------------------------------------------------------

/// The Retouch layer of a stroke (§7.7) in the stack as it is: a layer there, by its id and its
/// place; or the new one that the stroke makes, by the place it would be put at (§3.11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Layer { id: String, index: usize },
    New { index: usize },
}

impl Target {
    /// The Retouch layer of `look` as §7.7 finds it, where the page chose the layer `chosen`
    /// (`photo.tool`'s `layer`): that layer where it is an unlocked pixel layer; else the topmost
    /// pixel layer marked `retouch` below the grade layer; else a new one, directly below the
    /// lowest warp below the grade layer, or directly below the grade layer where there is none.
    #[must_use]
    pub(super) fn of(look: &Look, chosen: Option<&str>) -> Target {
        let stack = &look.layers;
        let picked = chosen
            .and_then(|id| layers::find(stack, id))
            .filter(|(_, layer)| {
                matches!(layer.content, LayerContent::Pixel { .. }) && !layer.locked
            });
        if let Some((index, layer)) = picked {
            return Target::Layer {
                id: layer.id.clone(),
                index,
            };
        }
        let grade = layers::grade_index(stack).unwrap_or(stack.len());
        let below_grade = &stack[..grade];
        let marked = below_grade
            .iter()
            .rposition(|layer| matches!(layer.content, LayerContent::Pixel { retouch: true, .. }));
        if let Some(index) = marked {
            return Target::Layer {
                id: below_grade[index].id.clone(),
                index,
            };
        }
        Target::New {
            index: placed(stack),
        }
    }

    /// How many layers of the stack lie below what is sampled "current and below": the layers
    /// up to and including the Retouch layer, or those below where the new one goes.
    fn below(&self) -> usize {
        match self {
            Target::Layer { index, .. } => index + 1,
            Target::New { index } => *index,
        }
    }

    /// Whether it is the layer that `other` is: of the same id, or both new.
    fn same(&self, other: &Target) -> bool {
        match (self, other) {
            (Target::Layer { id, .. }, Target::Layer { id: theirs, .. }) => id == theirs,
            (Target::New { .. }, Target::New { .. }) => true,
            _ => false,
        }
    }
}

/// Whether a content warps what is below it: a liquify or a reshape layer.
fn is_warp(content: &LayerContent) -> bool {
    matches!(
        content,
        LayerContent::Liquify { .. } | LayerContent::Reshape(_)
    )
}

/// Where a new Retouch layer goes in `stack` (§3.11): directly below the lowest warp layer below
/// the grade layer, else directly below the grade layer (at 0 of an empty stack).
fn placed(stack: &[Layer]) -> usize {
    let grade = layers::grade_index(stack).unwrap_or(stack.len());
    stack[..grade]
        .iter()
        .position(|layer| is_warp(&layer.content))
        .unwrap_or(grade)
}

/// The layers of `look` that `sample` composites over the background for `target`: those of
/// `look.layers[..until]` (`stack::composite_until` leaves the grade layer out); none where it
/// is the Retouch layer alone.
fn until(look: &Look, target: &Target, sample: Sample) -> Option<usize> {
    let below = target.below();
    match sample {
        Sample::CurrentAndBelow => Some(below),
        Sample::Current => None,
        Sample::All => Some(below.max(layers::grade_index(&look.layers).unwrap_or(0))),
    }
}

/// A layer of `content` with nothing else set: no mask, opaque, Normal, shown, not locked.
fn plain_layer(id: &str, name: &str, content: LayerContent) -> Layer {
    Layer {
        id: id.to_owned(),
        name: name.to_owned(),
        content,
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked: false,
        mask: None,
    }
}

/// `look` with the content of its Retouch layer as `write` made it: that layer's own replaced;
/// or a new layer `name` (of the id [`PENDING_LAYER`], in no step) put where §3.11 puts it, the
/// grade layer made above it where the stack was empty. What a stroke shows while it is drawn.
#[must_use]
pub(super) fn with_write(look: &Look, write: &RetouchWrite, name: &str) -> Look {
    let mut look = look.clone();
    if let Some(id) = write.layer.as_deref() {
        if let Some(found) = look.layers.iter_mut().find(|layer| layer.id == id) {
            found.content = write.content.clone();
        }
        return look;
    }
    if look.layers.is_empty() {
        look.layers
            .push(plain_layer(GRADE_LAYER, "", LayerContent::Grade));
    }
    let at = placed(&look.layers);
    look.layers
        .insert(at, plain_layer(PENDING_LAYER, name, write.content.clone()));
    look
}

/// The set of the pixels of a layer's content, where it is a pixel layer.
pub(super) fn pixels_of(content: &LayerContent) -> Option<&Hash> {
    match content {
        LayerContent::Pixel { pixels, .. } => Some(pixels),
        _ => None,
    }
}

// --- What is staged --------------------------------------------------------------------------

/// The provisional digests that `hash` names (§5.3): its set's, where it is staged, and those of
/// the staged tiles of that set.
pub(super) fn provisional(store: &Store, hash: &Hash) -> Vec<Digest> {
    let Some(digest) = Digest::parse(&hash.0).filter(Digest::is_provisional) else {
        return vec![];
    };
    let mut found = vec![digest];
    if let Ok(set) = store.set(&digest) {
        found.extend(
            set.tiles
                .iter()
                .map(|placed| placed.2)
                .filter(Digest::is_provisional),
        );
    }
    found
}

/// What a stroke staged in the store (§5.3): what its pending look names now, and what it named
/// at the update before, which is let go of one update later (the monitor draws each pending
/// look after the tool has made it, and never one before it again).
#[derive(Debug, Default)]
pub(super) struct Staged {
    live: Vec<Digest>,
    retired: Vec<Digest>,
}

impl Staged {
    /// `now` is what the pending look names: what was named before and is not now is retired,
    /// and what was retired before is let go of.
    pub(super) fn update(&mut self, store: &Store, now: Vec<Digest>) {
        store.unstage(&self.retired);
        let before = std::mem::take(&mut self.live);
        self.retired = before
            .into_iter()
            .filter(|digest| !now.contains(digest))
            .collect();
        self.live = now;
    }

    /// All that it holds staged, which a commit lets go of once it is applied or refused.
    pub(super) fn into_all(self) -> Vec<Digest> {
        let mut all = self.live;
        all.extend(self.retired);
        all
    }

    /// Let go of all that it holds staged: a stroke cancelled.
    pub(super) fn release(self, store: &Store) {
        store.unstage(&self.live);
        store.unstage(&self.retired);
    }
}

// --- Reading the picture ---------------------------------------------------------------------

/// What a retouching tool reads the picture by (§9.1).
pub(super) trait Pixels {
    /// The size of the picture (as stored), in its pixels.
    fn picture(&self) -> (u32, u32);

    /// The pixels of `rect` of the picture at pyramid level `level` (in the pixels of that
    /// level), premultiplied linear Rec.2020, as the tool samples them.
    ///
    /// # Errors
    /// They cannot be drawn or read.
    fn level(&mut self, rect: Rect, level: u32) -> Result<Plane<[f32; 4]>, Fault>;

    /// The pixels of `rect` of the picture itself.
    ///
    /// # Errors
    /// They cannot be drawn or read.
    fn at(&mut self, rect: Rect) -> Result<Plane<[f32; 4]>, Fault> {
        self.level(rect, 0)
    }

    /// Each pixel of `rect` read at itself less `offset` (whole pixels: the destination less
    /// the source), the nearest pixel of the picture where that lies beyond it.
    ///
    /// # Errors
    /// They cannot be drawn or read.
    fn shifted(&mut self, rect: Rect, offset: (i64, i64)) -> Result<Plane<[f32; 4]>, Fault> {
        let read = held(moved(rect, (-offset.0, -offset.1)), self.picture());
        let plane = self.at(read)?;
        Ok(columbina_retouch::heal::shifted(
            &plane,
            offset,
            [
                rect.x0 - read.x0,
                rect.y0 - read.y0,
                rect.x1 - read.x0,
                rect.y1 - read.y0,
            ],
        ))
    }
}

/// The pixels of a version's stack as a retouching tool samples them (§9.1):
/// `stack::composite_until` of the layers up to and including its Retouch layer, or of zone L
/// whole; or that layer alone (`stack::apply_layers` over nothing; nothing of a new one).
pub(super) struct Stacked<'s, 'p> {
    pub(super) parts: &'s mut StackParts<'p>,
    pub(super) target: &'s Target,
    pub(super) sample: Sample,
    pub(super) picture: (u32, u32),
}

impl Pixels for Stacked<'_, '_> {
    fn picture(&self) -> (u32, u32) {
        self.picture
    }

    fn level(&mut self, rect: Rect, level: u32) -> Result<Plane<[f32; 4]>, Fault> {
        let look: &Look = self.parts.look;
        if let Some(count) = until(look, self.target, self.sample) {
            return stack::composite_until(self.parts, count, rect, level);
        }
        let (width, height) = size_of(rect);
        let nothing = Plane::new(width, height, [0.0_f32; 4]);
        let alone = match self.target {
            Target::Layer { index, .. } => look.layers.get(*index),
            Target::New { .. } => None,
        };
        if let Some(layer) = alone {
            stack::apply_layers(self.parts, nothing, &[layer], rect, level)
        } else {
            Ok(nothing)
        }
    }
}

/// The current look of photo `photo` of `project`, and its place among the photo's versions.
///
/// # Errors
/// There is no such photo, or it has no current version.
pub(super) fn current<'p>(project: &'p Project, photo: &str) -> Result<(&'p Look, usize), Fault> {
    let (found, _) = draw::photo_of(project, photo)?;
    let look = found
        .current()
        .ok_or_else(|| Fault::params(format!("photo {photo} has no current version")))?;
    Ok((look, found.version))
}

/// The size of the picture of the current version of photo `photo` (§2: of the still that it
/// starts from, as stored), read through `library` where it is not kept.
///
/// # Errors
/// There is no such photo, or its picture cannot be read.
pub(super) fn picture_of(
    library: &Library,
    project: &Project,
    photo: &str,
) -> Result<(u32, u32), Fault> {
    let (found, media) = draw::photo_of(project, photo)?;
    let raw = found.current().and_then(|look| look.raw.as_ref());
    Ok(library.picture(&Wanted::any(media, raw))?.still.size())
}

// --- What is written -------------------------------------------------------------------------

/// What a retouching stroke writes into the Retouch layer (§9.1): the pixels of a rectangle of
/// the picture as they are to be seen (premultiplied linear Rec.2020, opaque where written), the
/// top left corner of that rectangle, and where they are written (255; 0 keeps the layer's own).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Patch {
    pub(super) origin: (i64, i64),
    pub(super) pixels: Plane<[f32; 4]>,
    pub(super) mask: Plane<u8>,
}

/// `dest` with `source` laid over it by `weight` (0 to 1) at each pixel: `source` itself where
/// the weight is 1, `dest` itself where it is 0.
#[must_use]
pub(super) fn mixed(
    dest: &Plane<[f32; 4]>,
    source: &Plane<[f32; 4]>,
    weight: &Plane<f32>,
) -> Plane<[f32; 4]> {
    let data = dest
        .data
        .iter()
        .zip(&source.data)
        .zip(&weight.data)
        .map(|((under, over), &by)| {
            if by <= 0.0 {
                *under
            } else if by >= 1.0 {
                *over
            } else {
                std::array::from_fn(|channel| {
                    under[channel] + by * (over[channel] - under[channel])
                })
            }
        })
        .collect();
    Plane {
        width: dest.width,
        height: dest.height,
        data,
    }
}

/// Where a patch is written: 255 where `mask` is not 0, else 0.
#[must_use]
pub(super) fn written(mask: &Plane<u8>) -> Plane<u8> {
    Plane {
        width: mask.width,
        height: mask.height,
        data: mask
            .data
            .iter()
            .map(|value| if *value == 0 { 0 } else { 255 })
            .collect(),
    }
}

/// A mask as shares from 0 to 1.
#[must_use]
pub(super) fn shares(mask: &Plane<u8>) -> Plane<f32> {
    Plane {
        width: mask.width,
        height: mask.height,
        data: mask.data.iter().map(|value| share(*value)).collect(),
    }
}

/// What the Laplace correction of a stroke is made of (§9.2), over `rect` of the picture: D, the
/// destination; S, the source shifted; and M, the stroke's mask (soft).
pub(super) struct Healing {
    pub(super) rect: Rect,
    pub(super) dest: Plane<[f32; 4]>,
    pub(super) source: Plane<[f32; 4]>,
    pub(super) mask: Plane<u8>,
}

impl Healing {
    /// D and S read over `rect` for a stroke whose mask over it is `mask` and whose offset (the
    /// destination less the source) is `offset`.
    ///
    /// # Errors
    /// The pixels cannot be drawn or read.
    pub(super) fn read(
        pixels: &mut dyn Pixels,
        rect: Rect,
        mask: Plane<u8>,
        offset: (i64, i64),
    ) -> Result<Healing, Fault> {
        let dest = pixels.at(rect)?;
        let source = pixels.shifted(rect, offset)?;
        Ok(Healing {
            rect,
            dest,
            source,
            mask,
        })
    }

    /// S corrected by g (harmonic in M, D − S on its edge) and laid into D by M's soft edge,
    /// written where M is: what the stroke leaves (§9.2). On `gpu`, else on the processor.
    #[must_use]
    pub(super) fn healed(&self, gpu: Option<&Arc<Gpu>>) -> Patch {
        Patch {
            origin: (self.rect.x0, self.rect.y0),
            pixels: retouch::seam_corrected(gpu, &self.dest, &self.source, &self.mask),
            mask: written(&self.mask),
        }
    }

    /// S laid into D by M, uncorrected: what a stroke shows while it is drawn.
    #[must_use]
    pub(super) fn previewed(&self) -> Patch {
        Patch {
            origin: (self.rect.x0, self.rect.y0),
            pixels: mixed(&self.dest, &self.source, &shares(&self.mask)),
            mask: written(&self.mask),
        }
    }
}

// --- The commit ------------------------------------------------------------------------------

/// The lock of `mutex`, taken also where a thread that held it panicked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the work of a commit read of the photo, which its check holds the project to (§7.6 step
/// 3): the version current, which layer was the Retouch layer, and that layer's content.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Read {
    version: usize,
    target: Target,
    content: Option<LayerContent>,
}

impl Read {
    /// What is read of `look`, version `version`, whose Retouch layer is `target`.
    #[must_use]
    pub(super) fn of(look: &Look, version: usize, target: &Target) -> Read {
        let content = match target {
            Target::Layer { id, .. } => {
                layers::find(&look.layers, id).map(|(_, layer)| layer.content.clone())
            }
            Target::New { .. } => None,
        };
        Read {
            version,
            target: target.clone(),
            content,
        }
    }

    /// Whether photo `photo` of `project` is as it was read (the page having chosen `chosen`):
    /// the same version current, the same Retouch layer, of the same content (or still none).
    #[must_use]
    pub(super) fn holds(&self, project: &Project, photo: &str, chosen: Option<&str>) -> bool {
        let Ok((look, version)) = current(project, photo) else {
            return false;
        };
        let target = Target::of(look, chosen);
        version == self.version
            && target.same(&self.target)
            && Read::of(look, version, &target).content == self.content
    }
}

/// A read shared between a commit's work, which fills it in, and its check, which runs after it.
pub(super) type Reading = Arc<Mutex<Option<Read>>>;

/// What a stroke's commit needs to do its work off the monitor's thread.
pub(super) struct Job {
    pub(super) photo: String,
    /// The version that the stroke was drawn on.
    pub(super) version: usize,
    /// The layer that the page chose (`photo.tool`'s `layer`).
    pub(super) chosen: Option<String>,
    /// The name of a Retouch layer that the stroke makes.
    pub(super) name: String,
    pub(super) sample: Sample,
    /// The card of the monitor's drawer, which the Laplace correction runs on.
    pub(super) gpu: Arc<Gpu>,
}

/// The commit of a stroke (§7.6 step 3). Its work, on a blocking task, reads the project as it
/// is then (so that a stroke lays its pixels over one committed before it), `read` samples what
/// the stroke needs through the prober's drawer, `make` makes what is written of it (on the
/// processor, or on the card it is given), and that is written into the Retouch layer, its tiles
/// persisted: one `set_layer` or `add_layer`, one step. Its check holds the project to what the
/// work read; `staged` is what the stroke's preview staged.
pub(super) fn commit<T: Send + 'static>(
    job: Job,
    staged: Vec<Digest>,
    read: impl FnOnce(&mut dyn Pixels) -> Result<T, Fault> + Send + 'static,
    make: impl FnOnce(T, Option<&Arc<Gpu>>) -> Result<Patch, ToolRefusal> + Send + 'static,
) -> Commit {
    let reading = Reading::default();
    let held = Arc::clone(&reading);
    let (photo, chosen) = (job.photo.clone(), job.chosen.clone());
    let check = Box::new(move |project: &Project| {
        lock(&held)
            .as_ref()
            .is_some_and(|read| read.holds(project, &photo, chosen.as_deref()))
    });
    let finish = Box::new(move |parts: &EngineParts| finished(parts, &job, &reading, read, make));
    Commit {
        finish,
        check,
        staged,
    }
}

/// The work of a stroke's commit: see [`commit`].
fn finished<T>(
    parts: &EngineParts,
    job: &Job,
    reading: &Reading,
    read: impl FnOnce(&mut dyn Pixels) -> Result<T, Fault>,
    make: impl FnOnce(T, Option<&Arc<Gpu>>) -> Result<Patch, ToolRefusal>,
) -> Result<Vec<Value>, ToolRefusal> {
    let project = parts.state.blocking_lock().snapshot();
    let (look, version) = current(&project, &job.photo).map_err(|fault| refusal(&fault))?;
    if version != job.version {
        return Err(stale());
    }
    let target = Target::of(look, job.chosen.as_deref());
    *lock(reading) = Some(Read::of(look, version, &target));
    let picture = picture_of(parts.prober.library(), &project, &job.photo)
        .map_err(|fault| refusal(&fault))?;
    let got = parts
        .prober
        .with(|drawer| {
            let mut stack = StackParts {
                store: parts.pixels.as_ref(),
                drawer,
                project: &project,
                photo: &job.photo,
                look,
            };
            read(&mut Stacked {
                parts: &mut stack,
                target: &target,
                sample: job.sample,
                picture,
            })
        })
        .map_err(|fault| refusal(&fault))?;
    let patch = make(got, Some(&job.gpu))?;
    let write = retouch::write_patch(
        parts.pixels.as_ref(),
        look,
        job.chosen.as_deref(),
        &job.name,
        patch.origin,
        &patch.pixels,
        &patch.mask,
        false,
        true,
    )
    .map_err(|fault| refusal(&fault))?;
    Ok(vec![write.op])
}

/// A stroke's preview `patch` written, staged, into the Retouch layer of `pending` (the look that
/// the stroke shows, whose Retouch layer `retouch::write_patch` finds as it finds it in the
/// project): the look to show now, its staged digests handed to `staged`.
///
/// # Errors
/// The pixels cannot be written.
pub(super) fn previewed_in(
    store: &Store,
    pending: &Look,
    chosen: Option<&str>,
    name: &str,
    patch: &Patch,
    staged: &mut Staged,
) -> Result<Look, ToolRefusal> {
    let write = retouch::write_patch(
        store,
        pending,
        chosen,
        name,
        patch.origin,
        &patch.pixels,
        &patch.mask,
        false,
        false,
    )
    .map_err(|fault| refusal(&fault))?;
    let now = pixels_of(&write.content).map_or_else(Vec::new, |hash| provisional(store, hash));
    staged.update(store, now);
    Ok(with_write(pending, &write, name))
}

// --- The healing brush and the clone stamp ---------------------------------------------------

/// How a tool of a source lays what it samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Laying {
    /// Healed (§9.2): the union of the dabs, corrected on up.
    Healed,
    /// Copied with no correction (§7.7 `clone`): the dabs accumulated by `flow`, the stroke's
    /// total held to `opacity`.
    Copied { opacity: f32, flow: f32 },
}

/// The offset of a stroke begun at `at` of a tool whose source is `source` (§9.2): the one kept
/// where the tool is aligned and has one, else `at` less `source`; and what the tool keeps for
/// the strokes after it.
#[must_use]
pub(super) fn stroke_offset(
    source: [f64; 2],
    at: [f64; 2],
    kept: Option<(i64, i64)>,
    aligned: bool,
) -> ((i64, i64), Option<(i64, i64)>) {
    let offset = kept
        .filter(|_| aligned)
        .unwrap_or_else(|| offset_between(source, at));
    (offset, aligned.then_some(offset))
}

/// A stroke of the healing brush or of the clone stamp, under way.
struct Stroke {
    /// The project's current look at the down, which the preview is drawn over.
    base: Look,
    version: usize,
    picture: (u32, u32),
    target: Target,
    offset: (i64, i64),
    path: Path,
    coverage: Coverage,
    /// The look shown while it is drawn, and what that stages.
    pending: Look,
    staged: Staged,
    /// What it covered that is not shown yet, and when it was shown last.
    unshown: Option<Rect>,
    shown_at: Option<Instant>,
}

impl Stroke {
    /// `dab` laid into its coverage as `laying` lays it.
    fn lay(&mut self, dab: Dab, hardness: f64, laying: Laying) {
        let lay = match laying {
            Laying::Healed => Lay::Union,
            Laying::Copied { flow, .. } => Lay::Flow(flow),
        };
        if let Some(rect) = self.coverage.lay(dab, hardness, lay, self.picture) {
            self.unshown = Some(self.unshown.map_or(rect, |unshown| union(unshown, rect)));
        }
    }
}

/// The healing brush and the clone stamp: a source set by Alt+click and sampled along a stroke,
/// shifted by its offset (§7.7, §9.2).
pub(super) struct Sourced {
    laying: Laying,
    size: f64,
    hardness: f64,
    aligned: bool,
    sample: Sample,
    photo: String,
    chosen: Option<String>,
    name: String,
    store: Arc<Store>,
    /// The source point, at the Retouch layer's place (`ToolEvent::at_target`).
    source: Option<[f64; 2]>,
    /// The offset kept for the strokes after the first, where aligned.
    kept: Option<(i64, i64)>,
    stroke: Option<Stroke>,
    /// Where the pointer is shown (`ToolEvent::at`), for its ring.
    pointer: Option<[f64; 2]>,
}

impl Sourced {
    /// The tool of `spec` laying as `laying` says, with the options that `spec` gives (§7.7).
    ///
    /// # Errors
    /// `spec` asks for a mask, or an option is not what it may be.
    pub(super) fn new(
        laying: Laying,
        spec: &ToolSpec,
        context: &ToolContext<'_>,
    ) -> Result<Sourced, ToolRefusal> {
        pixels_only(spec)?;
        let mut tool = Sourced {
            laying,
            size: SIZE,
            hardness: HARDNESS,
            aligned: true,
            sample: Sample::CurrentAndBelow,
            photo: context.photo.to_owned(),
            chosen: spec.layer.clone(),
            name: name_of(spec),
            store: Arc::clone(context.store),
            source: None,
            kept: None,
            stroke: None,
            pointer: None,
        };
        tool.set(&spec.options)?;
        Ok(tool)
    }

    /// Its options changed by those that `options` gives, every one read before any is changed.
    fn set(&mut self, options: &Value) -> Result<(), ToolRefusal> {
        let size = number(options, "size", SIZES.0, SIZES.1)?;
        let hardness = number(options, "hardness", 0.0, 1.0)?;
        let aligned = flag(options, "aligned")?;
        let sample = Sample::of(options)?;
        let laying = match self.laying {
            Laying::Healed => Laying::Healed,
            Laying::Copied { opacity, flow } => Laying::Copied {
                opacity: share_of(options, "opacity")?.unwrap_or(opacity),
                flow: share_of(options, "flow")?.unwrap_or(flow),
            },
        };
        self.size = size.unwrap_or(self.size);
        self.hardness = hardness.unwrap_or(self.hardness);
        self.sample = sample.unwrap_or(self.sample);
        self.laying = laying;
        if let Some(aligned) = aligned {
            if aligned != self.aligned {
                self.kept = None;
            }
            self.aligned = aligned;
        }
        Ok(())
    }

    /// A down: Alt sets the source; else a stroke begins, from the source shifted by its offset.
    fn down(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        if event.alt {
            self.source = Some(event.at_target);
            self.kept = None;
            return Ok(Changed::Marks);
        }
        if self.stroke.is_some() {
            return Ok(Changed::Nothing);
        }
        let source = self.source.ok_or_else(no_source)?;
        let (offset, kept) = stroke_offset(source, event.at_target, self.kept, self.aligned);
        let project: &Project = context.project;
        let (look, version) = current(project, &self.photo).map_err(|fault| refusal(&fault))?;
        let picture = picture_of(context.drawer.library(), project, &self.photo)
            .map_err(|fault| refusal(&fault))?;
        self.kept = kept;
        let (path, dab) = Path::start(event.at_target, self.size, SPACING, SMOOTHING);
        let mut stroke = Stroke {
            base: look.clone(),
            version,
            picture,
            target: Target::of(look, self.chosen.as_deref()),
            offset,
            path,
            coverage: Coverage::default(),
            pending: look.clone(),
            staged: Staged::default(),
            unshown: None,
            shown_at: None,
        };
        stroke.lay(dab, self.hardness, self.laying);
        self.stroke = Some(stroke);
        self.show(context, true)
    }

    /// A move: the stroke goes on to `at` and is shown, at most every [`PREVIEW_EVERY`].
    fn moved(
        &mut self,
        context: &mut ToolContext<'_>,
        at: [f64; 2],
    ) -> Result<Changed, ToolRefusal> {
        let (hardness, laying) = (self.hardness, self.laying);
        let Some(stroke) = self.stroke.as_mut() else {
            return Ok(Changed::Marks);
        };
        for dab in stroke.path.to(at) {
            stroke.lay(dab, hardness, laying);
        }
        self.show(context, false)
    }

    /// The stroke's preview drawn where it covered what is not shown yet: now where `now`, else
    /// at most every [`PREVIEW_EVERY`].
    fn show(&mut self, context: &mut ToolContext<'_>, now: bool) -> Result<Changed, ToolRefusal> {
        let (laying, sample) = (self.laying, self.sample);
        let Some(stroke) = self.stroke.as_mut() else {
            return Ok(Changed::Marks);
        };
        let due = now
            || stroke
                .shown_at
                .is_none_or(|shown| shown.elapsed() >= PREVIEW_EVERY);
        let Some(unshown) = stroke.unshown.filter(|_| due) else {
            return Ok(Changed::Marks);
        };
        let rect = grown(unshown, 1, stroke.picture);
        let patch = {
            let mut parts = StackParts {
                store: context.store.as_ref(),
                drawer: &mut *context.drawer,
                project: context.project.as_ref(),
                photo: context.photo,
                look: &stroke.base,
            };
            let mut pixels = Stacked {
                parts: &mut parts,
                target: &stroke.target,
                sample,
                picture: stroke.picture,
            };
            shown_patch(&mut pixels, &stroke.coverage, stroke.offset, laying, rect)
        }
        .map_err(|fault| refusal(&fault))?;
        stroke.pending = previewed_in(
            context.store.as_ref(),
            &stroke.pending,
            self.chosen.as_deref(),
            &self.name,
            &patch,
            &mut stroke.staged,
        )?;
        stroke.unshown = None;
        stroke.shown_at = Some(Instant::now());
        *context.serial += 1;
        Ok(Changed::Pending {
            look: stroke.pending.clone(),
            dirty: vec![xywh(rect)],
            tint: None,
        })
    }

    /// An up: the stroke ends at `at` and is committed.
    fn up(&mut self, context: &ToolContext<'_>, at: [f64; 2]) -> Changed {
        let (hardness, laying) = (self.hardness, self.laying);
        let Some(mut stroke) = self.stroke.take() else {
            return Changed::Marks;
        };
        for dab in stroke.path.to(at) {
            stroke.lay(dab, hardness, laying);
        }
        self.committed(context, stroke)
    }

    /// The commit of `stroke` (§7.6 step 3): healed or copied over what it covered.
    fn committed(&self, context: &ToolContext<'_>, stroke: Stroke) -> Changed {
        let Some(bounds) = stroke.coverage.bounds() else {
            stroke.staged.release(&self.store);
            return Changed::Marks;
        };
        let rect = grown(bounds, MARGIN, stroke.picture);
        let job = Job {
            photo: self.photo.clone(),
            version: stroke.version,
            chosen: self.chosen.clone(),
            name: self.name.clone(),
            sample: self.sample,
            gpu: Arc::clone(context.drawer.gpu()),
        };
        let staged = stroke.staged.into_all();
        let (coverage, offset) = (stroke.coverage, stroke.offset);
        let made = match self.laying {
            Laying::Healed => commit(
                job,
                staged,
                move |pixels| Healing::read(pixels, rect, coverage.mask(rect), offset),
                |healing, gpu| Ok(healing.healed(gpu)),
            ),
            Laying::Copied { opacity, .. } => commit(
                job,
                staged,
                move |pixels| super::clone::copied(pixels, &coverage, offset, opacity, rect),
                |patch, _| Ok(patch),
            ),
        };
        Changed::Commit(made)
    }

    /// The stroke under way dropped and what it staged let go of (§7.6 step 4).
    fn cancel(&mut self) -> Changed {
        if let Some(stroke) = self.stroke.take() {
            stroke.staged.release(&self.store);
        }
        Changed::Marks
    }
}

/// What a stroke of a source shows over `rect` while it is drawn: the source inside its mask
/// (healing), or the source laid by its coverage (the clone stamp, which is what it leaves).
fn shown_patch(
    pixels: &mut dyn Pixels,
    coverage: &Coverage,
    offset: (i64, i64),
    laying: Laying,
    rect: Rect,
) -> Result<Patch, Fault> {
    match laying {
        Laying::Healed => Ok(Healing::read(pixels, rect, coverage.mask(rect), offset)?.previewed()),
        Laying::Copied { opacity, .. } => {
            super::clone::copied(pixels, coverage, offset, opacity, rect)
        }
    }
}

/// The refusal of a stroke of a tool that has no source yet.
fn no_source() -> ToolRefusal {
    ToolRefusal {
        reason: "source",
        message: "Alt+click the picture first to set where this tool samples from".to_owned(),
    }
}

impl Tool for Sourced {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        self.pointer = Some(event.at);
        match event.kind {
            PointerKind::Down if event.button == Some(Button::Left) => self.down(context, event),
            PointerKind::Move => self.moved(context, event.at_target),
            PointerKind::Up => Ok(self.up(context, event.at_target)),
            PointerKind::Cancel => Ok(self.cancel()),
            PointerKind::Down | PointerKind::Wheel => Ok(Changed::Marks),
        }
    }

    fn options(
        &mut self,
        _context: &mut ToolContext<'_>,
        options: &Value,
    ) -> Result<Changed, ToolRefusal> {
        self.set(options)?;
        Ok(Changed::Marks)
    }

    fn action(
        &mut self,
        context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        Ok(match action {
            Action::Cancel => self.cancel(),
            Action::Commit => {
                if let Some(stroke) = self.stroke.take() {
                    self.committed(context, stroke)
                } else {
                    Changed::Nothing
                }
            }
            Action::ClearSource => {
                self.source = None;
                self.kept = None;
                Changed::Marks
            }
            Action::Reset => {
                self.source = None;
                self.kept = None;
                self.cancel()
            }
        })
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        let radius = 0.5 * self.size;
        let mut marks = ToolMarks::default();
        let offset = self
            .stroke
            .as_ref()
            .map(|stroke| stroke.offset)
            .or(self.kept);
        if let Some(at) = self.pointer {
            marks.rings.push((at, radius));
            if self.hardness > 0.0 && self.hardness < 1.0 {
                marks.rings.push((at, self.hardness * radius));
            }
            if let Some(offset) = offset {
                marks
                    .dots
                    .push([at[0] - float(offset.0), at[1] - float(offset.1)]);
            }
        }
        if let (Some(source), None) = (self.source, offset) {
            marks.rings.push((source, radius));
            marks.dots.push(source);
        }
        marks
    }

    fn cursor(&self) -> Cursor {
        Cursor::None
    }
}

impl Drop for Sourced {
    /// A tool unbound in a stroke lets go of what the stroke staged.
    fn drop(&mut self) {
        if let Some(stroke) = self.stroke.take() {
            stroke.staged.release(&self.store);
        }
    }
}

/// The healing brush of `spec` (§7.7 `heal`).
///
/// # Errors
/// `spec` asks for a mask, or an option is not what it may be.
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    Ok(Box::new(Sourced::new(Laying::Healed, spec, context)?))
}

#[cfg(test)]
pub(super) mod tests {
    //! The bounds that these tests hold pixels to, guessed before they were first run:
    //!
    //! | bound | what | guessed |
    //! |---|---|---|
    //! | `SEAM` | a healed pixel from the picture without the planted spot, through the processor's Poisson pass | 1e-3 |

    use columbina_pixels::{Format, Kind, Tile};

    use super::*;

    /// How far a healed pixel may be from the picture without the spot (a guess).
    const SEAM: f32 = 1e-3;

    /// A picture made by a function of the centre of each pixel, read as the tools read the
    /// stack: at a level, each pixel the function at the centre of the pixels under it.
    pub(in crate::photo::tools) struct Painted<F: Fn(f64, f64) -> [f32; 4]> {
        pub(in crate::photo::tools) picture: (u32, u32),
        pub(in crate::photo::tools) colour: F,
    }

    impl<F: Fn(f64, f64) -> [f32; 4]> Pixels for Painted<F> {
        fn picture(&self) -> (u32, u32) {
            self.picture
        }

        fn level(&mut self, rect: Rect, level: u32) -> Result<Plane<[f32; 4]>, Fault> {
            let scale = f64::from(1_u32 << level);
            let (width, height) = size_of(rect);
            let mut data = Vec::with_capacity(width as usize * height as usize);
            for y in rect.y0..rect.y1 {
                for x in rect.x0..rect.x1 {
                    data.push((self.colour)(
                        (float(x) + 0.5) * scale,
                        (float(y) + 0.5) * scale,
                    ));
                }
            }
            Ok(Plane {
                width,
                height,
                data,
            })
        }
    }

    /// A rectangle from (x0, y0) to (x1, y1).
    pub(in crate::photo::tools) fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    /// A smooth picture: its red grows with the square of x, so that a source shifted along x
    /// differs from it by a ramp, which the Laplace correction makes up exactly.
    fn smooth(x: f64, y: f64) -> [f32; 4] {
        [
            single(0.2 + 2.0e-5 * x * x),
            single(0.3 + 1.0e-3 * y),
            0.4,
            1.0,
        ]
    }

    #[test]
    fn healing_a_planted_spot_leaves_no_seam() {
        let picture = (96, 64);
        let mut pixels = Painted {
            picture,
            colour: |x: f64, y: f64| {
                if (x - 60.0).hypot(y - 30.0) < 5.0 {
                    [0.02, 0.02, 0.02, 1.0]
                } else {
                    smooth(x, y)
                }
            },
        };
        let mut coverage = Coverage::default();
        coverage.lay(
            Dab {
                centre: [60.0, 30.0],
                radius: 14.0,
            },
            0.5,
            Lay::Union,
            picture,
        );
        let rect = grown(coverage.bounds().unwrap(), MARGIN, picture);
        let healing = Healing::read(&mut pixels, rect, coverage.mask(rect), (20, 0)).unwrap();
        let patch = healing.healed(None);
        assert_eq!(patch.origin, (rect.x0, rect.y0));
        let mut written_pixels = 0;
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                let at = index_in(rect, x, y).unwrap();
                let clean = smooth(float(x) + 0.5, float(y) + 0.5);
                if patch.mask.data[at] == 0 {
                    assert_eq!(patch.pixels.data[at], healing.dest.data[at], "({x}, {y})");
                    continue;
                }
                written_pixels += 1;
                for channel in 0..4 {
                    let off = (patch.pixels.data[at][channel] - clean[channel]).abs();
                    assert!(off < SEAM, "({x}, {y}) channel {channel}: {off}");
                }
            }
        }
        assert!(written_pixels > 400, "{written_pixels}");
    }

    #[test]
    fn a_healing_preview_shows_the_source_inside_the_mask_and_the_destination_about_it() {
        let picture = (64, 64);
        let mut pixels = Painted {
            picture,
            colour: |x: f64, _: f64| {
                if x < 32.0 {
                    [1.0, 0.0, 0.0, 1.0]
                } else {
                    [0.0, 0.0, 1.0, 1.0]
                }
            },
        };
        let mut coverage = Coverage::default();
        coverage.lay(
            Dab {
                centre: [48.0, 32.0],
                radius: 6.0,
            },
            1.0,
            Lay::Union,
            picture,
        );
        let rect = grown(coverage.bounds().unwrap(), 1, picture);
        let patch = Healing::read(&mut pixels, rect, coverage.mask(rect), (32, 0))
            .unwrap()
            .previewed();
        let centre = index_in(rect, 48, 32).unwrap();
        let corner = index_in(rect, rect.x0, rect.y0).unwrap();
        assert_eq!(patch.pixels.data[centre], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(patch.mask.data[centre], 255);
        assert_eq!(patch.pixels.data[corner], [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(patch.mask.data[corner], 0);
    }

    #[test]
    fn a_source_beyond_the_picture_reads_its_nearest_edge() {
        let picture = (10, 10);
        let mut pixels = Painted {
            picture,
            colour: |x: f64, y: f64| [single(x), single(y), 0.0, 1.0],
        };
        let plane = pixels.shifted(rect(0, 0, 2, 1), (5, 0)).unwrap();
        assert_eq!(plane.data, vec![[0.5, 0.5, 0.0, 1.0], [0.5, 0.5, 0.0, 1.0]]);
        let inside = pixels.shifted(rect(6, 2, 7, 3), (5, 0)).unwrap();
        assert_eq!(inside.data, vec![[1.5, 2.5, 0.0, 1.0]]);
    }

    #[test]
    fn an_aligned_source_keeps_its_offset_from_stroke_to_stroke() {
        let source = [10.0, 10.0];
        let (first, kept) = stroke_offset(source, [50.0, 50.0], None, true);
        assert_eq!((first, kept), ((40, 40), Some((40, 40))));
        let (second, kept) = stroke_offset(source, [80.0, 30.0], kept, true);
        assert_eq!((second, kept), ((40, 40), Some((40, 40))));
    }

    #[test]
    fn a_source_not_aligned_is_sampled_again_from_its_point_at_each_stroke() {
        let source = [10.0, 10.0];
        let (first, kept) = stroke_offset(source, [50.0, 50.0], None, false);
        assert_eq!((first, kept), ((40, 40), None));
        let (second, _) = stroke_offset(source, [80.0, 30.0], kept, false);
        assert_eq!(second, (70, 20));
    }

    #[test]
    fn dabs_are_laid_every_spacing_of_the_size_along_a_stroke_the_first_at_the_down() {
        let (mut path, first) = Path::start([0.0, 0.0], 40.0, 0.25, 0.0);
        assert_eq!(first.centre, [0.0, 0.0]);
        assert_eq!(first.radius, 20.0);
        let dabs = path.to([25.0, 0.0]);
        let centres: Vec<[f64; 2]> = dabs.iter().map(|dab| dab.centre).collect();
        assert_eq!(centres, vec![[10.0, 0.0], [20.0, 0.0]]);
        let more = path.to([31.0, 0.0]);
        assert_eq!(
            more.iter().map(|dab| dab.centre).collect::<Vec<_>>(),
            vec![[30.0, 0.0]]
        );
        assert_eq!(path.to([31.0, 0.0]), [] as [Dab; 0]);
    }

    #[test]
    fn the_mask_of_a_stroke_is_the_union_of_its_dabs_soft_by_its_hardness() {
        let picture = (100, 100);
        let mut coverage = Coverage::default();
        let dab = |x: f64| Dab {
            centre: [x, 50.0],
            radius: 10.0,
        };
        coverage.lay(dab(40.0), 0.5, Lay::Union, picture);
        coverage.lay(dab(46.0), 0.5, Lay::Union, picture);
        let plane = coverage.plane(rect(0, 0, 100, 100));
        let at = |x: i64, y: i64| plane.data[index_in(rect(0, 0, 100, 100), x, y).unwrap()];
        assert_eq!(at(40, 50), 1.0);
        assert_eq!(at(46, 50), 1.0);
        assert_eq!(at(70, 50), 0.0);
        // Between the hard core and the rim the coverage falls, the larger of the two dabs kept.
        let soft = at(54, 50);
        assert!(soft > 0.0 && soft < 1.0, "{soft}");
        assert_eq!(coverage.bounds(), Some(rect(30, 40, 56, 60)));
    }

    #[test]
    fn a_dab_beyond_the_picture_covers_nothing() {
        let mut coverage = Coverage::default();
        let reached = coverage.lay(
            Dab {
                centre: [-50.0, -50.0],
                radius: 10.0,
            },
            0.5,
            Lay::Union,
            (100, 100),
        );
        assert_eq!(reached, None);
        assert_eq!(coverage.bounds(), None);
    }

    /// A layer of `content`, `id`.
    pub(in crate::photo::tools) fn layer(id: &str, content: LayerContent) -> Layer {
        plain_layer(id, "", content)
    }

    /// A pixel layer, marked `retouch` where `retouch`.
    pub(in crate::photo::tools) fn pixel_layer(id: &str, retouch: bool) -> Layer {
        layer(
            id,
            LayerContent::Pixel {
                pixels: Hash("ab".repeat(32)),
                transform: layers::Affine::IDENTITY,
                retouch,
                generated: false,
            },
        )
    }

    /// A liquify layer.
    pub(in crate::photo::tools) fn liquify_layer(id: &str) -> Layer {
        layer(
            id,
            LayerContent::Liquify {
                field: Hash("cd".repeat(32)),
                freeze: None,
            },
        )
    }

    /// A look of `stack`.
    pub(in crate::photo::tools) fn look_of(stack: Vec<Layer>) -> Look {
        Look {
            layers: stack,
            ..Look::new("v1")
        }
    }

    fn grade_layer() -> Layer {
        layer(GRADE_LAYER, LayerContent::Grade)
    }

    #[test]
    fn the_retouch_layer_is_the_chosen_pixel_layer_else_the_topmost_marked_one_else_a_new_one() {
        let stack = vec![
            pixel_layer("y1", true),
            pixel_layer("y2", false),
            pixel_layer("y3", true),
            grade_layer(),
            pixel_layer("y4", false),
        ];
        let look = look_of(stack);
        assert_eq!(
            Target::of(&look, Some("y2")),
            Target::Layer {
                id: "y2".into(),
                index: 1
            }
        );
        assert_eq!(
            Target::of(&look, Some("y4")),
            Target::Layer {
                id: "y4".into(),
                index: 4
            }
        );
        assert_eq!(
            Target::of(&look, None),
            Target::Layer {
                id: "y3".into(),
                index: 2
            }
        );
        let mut locked = look.clone();
        locked.layers[1].locked = true;
        assert_eq!(
            Target::of(&locked, Some("y2")),
            Target::Layer {
                id: "y3".into(),
                index: 2
            }
        );
    }

    #[test]
    fn a_new_retouch_layer_is_planned_below_the_lowest_warp_below_the_grade_layer() {
        let look = look_of(vec![
            pixel_layer("y1", false),
            liquify_layer("y2"),
            liquify_layer("y3"),
            grade_layer(),
        ]);
        assert_eq!(Target::of(&look, None), Target::New { index: 1 });
        let plain = look_of(vec![pixel_layer("y1", false), grade_layer()]);
        assert_eq!(Target::of(&plain, None), Target::New { index: 1 });
        assert_eq!(Target::of(&Look::new("v1"), None), Target::New { index: 0 });
    }

    #[test]
    fn current_and_below_samples_up_to_the_retouch_layer_and_all_samples_zone_l_whole() {
        let look = look_of(vec![
            pixel_layer("y1", true),
            liquify_layer("y2"),
            grade_layer(),
            pixel_layer("y3", false),
        ]);
        let target = Target::of(&look, None);
        assert_eq!(until(&look, &target, Sample::CurrentAndBelow), Some(1));
        assert_eq!(until(&look, &target, Sample::All), Some(2));
        assert_eq!(until(&look, &target, Sample::Current), None);
        let above = Target::of(&look, Some("y3"));
        assert_eq!(until(&look, &above, Sample::CurrentAndBelow), Some(4));
        let new = Target::New { index: 1 };
        assert_eq!(until(&look, &new, Sample::CurrentAndBelow), Some(1));
    }

    #[test]
    fn a_strokes_pending_look_puts_a_new_retouch_layer_below_the_lowest_warp() {
        let content = LayerContent::Pixel {
            pixels: Hash("ef".repeat(32)),
            transform: layers::Affine::IDENTITY,
            retouch: true,
            generated: false,
        };
        let write = RetouchWrite {
            layer: None,
            content: content.clone(),
            op: Value::Null,
        };
        let look = look_of(vec![liquify_layer("y2"), grade_layer()]);
        let shown = with_write(&look, &write, "Retouch");
        let ids: Vec<&str> = shown.layers.iter().map(|layer| layer.id.as_str()).collect();
        assert_eq!(ids, ["pending", "y2", "grade"]);
        assert_eq!(shown.layers[0].content, content);
        assert_eq!(shown.layers[0].name, "Retouch");
        let empty = with_write(&Look::new("v1"), &write, "Retouch");
        let ids: Vec<&str> = empty.layers.iter().map(|layer| layer.id.as_str()).collect();
        assert_eq!(ids, ["pending", "grade"]);
        // The next update finds the pending layer as the Retouch layer and replaces its content.
        assert_eq!(
            Target::of(&shown, None),
            Target::Layer {
                id: "pending".into(),
                index: 0
            }
        );
        let again = with_write(
            &shown,
            &RetouchWrite {
                layer: Some("pending".into()),
                content: LayerContent::Pixel {
                    pixels: Hash("01".repeat(32)),
                    transform: layers::Affine::IDENTITY,
                    retouch: true,
                    generated: false,
                },
                op: Value::Null,
            },
            "Retouch",
        );
        assert_eq!(again.layers.len(), 3);
        assert_eq!(
            pixels_of(&again.layers[0].content),
            Some(&Hash("01".repeat(32)))
        );
    }

    #[test]
    fn what_a_commit_read_holds_while_the_version_and_the_retouch_layer_are_as_they_were() {
        let mut project = Project::sample();
        let media_id = project.media[0].id.clone();
        let mut photo = columbina_model::Photo::new("p1", media_id);
        photo.versions[0] = look_of(vec![pixel_layer("y1", true), grade_layer()]);
        project.photos.push(photo.into());
        let (look, version) = current(&project, "p1").unwrap();
        let read = Read::of(look, version, &Target::of(look, None));
        assert!(read.holds(&project, "p1", None));
        let mut painted = project.clone();
        if let LayerContent::Pixel { pixels, .. } =
            &mut painted.photos[0].current_mut().unwrap().layers[0].content
        {
            *pixels = Hash("99".repeat(32));
        }
        assert!(!read.holds(&painted, "p1", None));
        let mut other = project.clone();
        let copy = other.photos[0].versions[0].clone();
        other.photos[0].versions.push(copy);
        other.photos[0].version = 1;
        assert!(!read.holds(&other, "p1", None));
    }

    #[test]
    fn a_staged_digest_is_let_go_of_one_update_after_the_pending_look_stops_naming_it() {
        let store = Store::in_memory();
        let first = store.stage_tile(Tile::zeroed(Format::Rgba16f));
        let second = store.stage_tile(Tile::zeroed(Format::Rgba16f));
        let mut staged = Staged::default();
        staged.update(&store, vec![first]);
        staged.update(&store, vec![second]);
        assert!(store.has(Kind::Tile, &first));
        staged.update(&store, vec![second]);
        assert!(!store.has(Kind::Tile, &first));
        assert!(store.has(Kind::Tile, &second));
        assert_eq!(staged.into_all(), vec![second]);
    }

    #[test]
    fn options_out_of_their_bounds_are_refused_and_those_left_out_keep_their_values() {
        let options = serde_json::json!({"size": 12.0, "sample": "all", "aligned": false});
        assert_eq!(number(&options, "size", 1.0, 5000.0), Ok(Some(12.0)));
        assert_eq!(number(&options, "hardness", 0.0, 1.0), Ok(None));
        assert_eq!(Sample::of(&options), Ok(Some(Sample::All)));
        assert_eq!(flag(&options, "aligned"), Ok(Some(false)));
        let bad = serde_json::json!({"size": 0.0, "sample": "below", "aligned": 1});
        assert_eq!(
            number(&bad, "size", 1.0, 5000.0).unwrap_err().reason,
            "options"
        );
        assert_eq!(Sample::of(&bad).unwrap_err().reason, "options");
        assert_eq!(flag(&bad, "aligned").unwrap_err().reason, "options");
    }
}
