//! The job `merge` (photo spec §11): a layer merged down into the pixel layer below it, as
//! Photoshop's Merge Down. The lower layer's pixels become what the upper layer does to them
//! alone (`stack::apply_complete` of the lower's pixels and the upper): a pixel layer laid
//! over them by its mask, opacity and blend; an adjustment, smoothing or beauty layer done to them;
//! a liquify or reshape layer warping them. What lies below the lower layer is no longer done by
//! the upper. The lower layer keeps its name, mask, opacity and blend, and is marked `generated`
//! where either layer was; the upper is taken away. Both lie on the same side of the grade layer,
//! the lower is a pixel layer, and neither is locked. The upper is done whether or not it is
//! shown, as `stack::apply_complete` does it. A draw leaves out what cannot be read of a layer;
//! here it would be lost, so the job fails (`missing_pixels`, `pixels`) and changes nothing.
//!
//! The work is done over the part of the picture that the upper changes, by squares of 4096 of
//! its pixels (`SQUARE`), each read with as many pixels about it as the upper reads about each
//! pixel, so that a square merged is that square of the whole. A lower layer moved by whole pixels
//! keeps its own pixels where they lie, its set grown (by whole tiles where it grows left or up)
//! where the upper reaches beyond it; one placed by any other transform is resampled into the
//! picture and placed by the identity. The tiles are stored as each square is done; the outcome
//! is one `set_layer` of the lower's content and one `remove_layer` of the upper, as one
//! transaction: one step. Before it is applied its check holds the project to what was read: the
//! same version current, the same upper layer right above the lower layer of the same content,
//! neither locked; else the job fails as stale.
//!
//! The helpers that this job and `flatten` both put layers together with are here: the squares,
//! the planes made fit to be kept, the failures, the reading of the version, and what lends a
//! drawer (`Lend`).

use std::sync::Arc;

use clavilux_model::grade::Composite;
use clavilux_model::layers::{self, Affine, Hash, Layer, LayerContent, GRADE_LAYER};
use clavilux_model::{Look, Project};
use clavilux_pixels::{Digest, Format, PixelsError, Placed, Plane, Rect, Store, TileSet, TILE};
use serde_json::{json, Value};

use super::{JobContext, JobFailure, JobOutcome};
use crate::photo::draw;
use crate::photo::geometry;
use crate::photo::stack::{self, StackParts};
use crate::photo::still::Wanted;
use crate::photo::{Drawer, Library, Prober};
use crate::rpc::Fault;

/// The side of the squares of the picture that the jobs that put layers together work on at a
/// time, in its pixels (§11: by tiles of 4096), as an export draws a photo a square at a time.
pub(super) const SQUARE: u32 = geometry::TILE;

/// The rows of the frame that the reach of a neighbourhood is said in (`Framing::units`).
const REFERENCE: f64 = 1080.0;

/// The share of a job at which its squares begin to be done.
pub(super) const SQUARES_SHARE: f64 = 0.05;

/// The share of a job at which the set that it made is written.
pub(super) const WRITING_SHARE: f64 = 0.95;

/// The largest value of a half float: what a colour is held to, so that a set keeps it finite.
const MOST_HALF: f32 = 65_504.0;

// --- Rectangles ------------------------------------------------------------------------------

/// The rectangle from (x0, y0) to (x1, y1), exclusive at the end.
pub(super) const fn rect_of(x0: i64, y0: i64, x1: i64, y1: i64) -> Rect {
    Rect { x0, y0, x1, y1 }
}

/// A rectangle that holds no pixel.
const NOTHING: Rect = rect_of(0, 0, 0, 0);

/// Whether `rect` holds no pixel.
pub(super) fn is_empty(rect: Rect) -> bool {
    rect.x1 <= rect.x0 || rect.y1 <= rect.y0
}

/// How many pixels `rect` holds across and down (none of a side that ends before it starts).
pub(super) fn size_of(rect: Rect) -> (u32, u32) {
    let side =
        |from: i64, to: i64| u32::try_from(to.saturating_sub(from).max(0)).unwrap_or(u32::MAX);
    (side(rect.x0, rect.x1), side(rect.y0, rect.y1))
}

/// The rectangle of all of a picture of `size` pixels.
pub(super) fn whole(size: (u32, u32)) -> Rect {
    rect_of(0, 0, i64::from(size.0), i64::from(size.1))
}

/// What `a` and `b` have in common: maybe nothing.
pub(super) fn common(a: Rect, b: Rect) -> Rect {
    rect_of(
        a.x0.max(b.x0),
        a.y0.max(b.y0),
        a.x1.min(b.x1),
        a.y1.min(b.y1),
    )
}

/// The smallest rectangle that holds both `a` and `b`.
fn both(a: Rect, b: Rect) -> Rect {
    rect_of(
        a.x0.min(b.x0),
        a.y0.min(b.y0),
        a.x1.max(b.x1),
        a.y1.max(b.y1),
    )
}

/// `rect` moved by `by`.
fn moved(rect: Rect, by: (i64, i64)) -> Rect {
    rect_of(
        rect.x0 + by.0,
        rect.y0 + by.1,
        rect.x1 + by.0,
        rect.y1 + by.1,
    )
}

/// `rect` grown by `by` pixels each way.
fn grown(rect: Rect, by: i64) -> Rect {
    rect_of(rect.x0 - by, rect.y0 - by, rect.x1 + by, rect.y1 + by)
}

/// The squares of `SQUARE` pixels, on whole multiples of it, that `area` lies across, each cut
/// to it: row after row from its top left.
pub(super) fn squares(area: Rect) -> Vec<Rect> {
    let side = i64::from(SQUARE);
    let mut made = Vec::new();
    if is_empty(area) {
        return made;
    }
    let mut y = area.y0.div_euclid(side) * side;
    while y < area.y1 {
        let mut x = area.x0.div_euclid(side) * side;
        while x < area.x1 {
            let square = common(rect_of(x, y, x + side, y + side), area);
            if !is_empty(square) {
                made.push(square);
            }
            x += side;
        }
        y += side;
    }
    made
}

/// The share of a job done once `done` of its `count` squares are done.
pub(super) fn share_of(done: usize, count: usize) -> f64 {
    let number = |value: usize| f64::from(u32::try_from(value).unwrap_or(u32::MAX));
    SQUARES_SHARE + (WRITING_SHARE - SQUARES_SHARE) * number(done) / number(count.max(1))
}

// --- Planes ----------------------------------------------------------------------------------

/// The pixels of `to` of `plane`, which holds `from` (`to` lies within it).
pub(super) fn cut(plane: &Plane<[f32; 4]>, from: Rect, to: Rect) -> Plane<[f32; 4]> {
    let (width, height) = size_of(to);
    let mut out = Plane::new(width, height, [0.0_f32; 4]);
    let across = width as usize;
    if across == 0 {
        return out;
    }
    let stride = plane.width as usize;
    let left = usize::try_from(to.x0 - from.x0).unwrap_or(0);
    let top = usize::try_from(to.y0 - from.y0).unwrap_or(0);
    for (row, line) in out.data.chunks_mut(across).enumerate() {
        let start = (top + row) * stride + left;
        if let Some(read) = plane.data.get(start..start + across) {
            line.copy_from_slice(read);
        }
    }
    out
}

/// `plane` (premultiplied) as a set of a pixel layer keeps it: a sample of no alpha, or with a
/// value that is not a number, is nothing; its alpha is held to 1 and its colours to what a half
/// float holds.
pub(super) fn cleaned(mut plane: Plane<[f32; 4]>) -> Plane<[f32; 4]> {
    for sample in &mut plane.data {
        if sample[3] <= 0.0 || sample.iter().any(|value| !value.is_finite()) {
            *sample = [0.0; 4];
        } else {
            sample[3] = sample[3].min(1.0);
            for value in &mut sample[..3] {
                *value = value.clamp(-MOST_HALF, MOST_HALF);
            }
        }
    }
    plane
}

// --- Failures --------------------------------------------------------------------------------

/// The failure of `reason`, saying `message`.
pub(super) fn failed(reason: &'static str, message: impl Into<String>) -> JobFailure {
    JobFailure {
        reason,
        message: message.into(),
        result: None,
    }
}

/// A fault of a photo, of drawing or of the pixel store as a job's failure: by the reason that
/// it gives where the page knows it, else `failed`.
pub(super) fn failure(fault: &Fault) -> JobFailure {
    let reason = fault
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str);
    let reason = match reason {
        Some("missing_pixels") => "missing_pixels",
        Some("missing") => "missing",
        Some("draw") => "draw",
        _ => "failed",
    };
    failed(reason, fault.message.clone())
}

/// What the pixel store could not do, as a job's failure: `missing_pixels` of a tile or a set
/// that is not there, else `pixels`.
pub(super) fn pixels_failure(error: &PixelsError) -> JobFailure {
    let reason = if matches!(error, PixelsError::Missing(_)) {
        "missing_pixels"
    } else {
        "pixels"
    };
    failed(
        reason,
        format!("the pixels of the layers cannot be read or written: {error}"),
    )
}

/// The failure of the job `kind` that was cancelled.
pub(super) fn cancelled(kind: &str) -> JobFailure {
    failed("cancelled", format!("the job {kind} was cancelled"))
}

// --- What the jobs read ----------------------------------------------------------------------

/// The current version of photo `photo` of `project`: its look, and its place among the photo's
/// versions.
///
/// # Errors
/// There is no such photo (`missing`), or it has no current version.
pub(super) fn current<'p>(
    project: &'p Project,
    photo: &str,
) -> Result<(&'p Look, usize), JobFailure> {
    let (found, _) = draw::photo_of(project, photo).map_err(|fault| failure(&fault))?;
    let look = found
        .current()
        .ok_or_else(|| failed("missing", format!("photo {photo} has no current version")))?;
    Ok((look, found.version))
}

/// The size of the picture of the current version of photo `photo` of `project` (§2: of the
/// still that it starts from, as it is stored), which every bitmap of its stack is of. This
/// reads its picture where it is not kept.
///
/// # Errors
/// There is no such photo, or its picture cannot be read.
pub(super) fn picture_of(
    library: &Library,
    project: &Project,
    photo: &str,
) -> Result<(u32, u32), JobFailure> {
    let (found, media) = draw::photo_of(project, photo).map_err(|fault| failure(&fault))?;
    let raw = found.current().and_then(|look| look.raw.as_ref());
    library
        .picture(&Wanted::any(media, raw))
        .map(|picture| picture.still.size())
        .map_err(|fault| failure(&fault))
}

/// The set of a pixel layer that `hash` names, read from `store`.
///
/// # Errors
/// It is not there (`missing_pixels`), cannot be read (`pixels`), or is not of the pixels of a
/// layer (`pixels_format`).
fn pixel_set(store: &Store, hash: &Hash) -> Result<Arc<TileSet>, JobFailure> {
    let digest = Digest::parse(&hash.0).ok_or_else(|| {
        failed(
            "missing_pixels",
            format!("{} names no set of the pixel store", hash.0),
        )
    })?;
    let set = store.set(&digest).map_err(|error| pixels_failure(&error))?;
    if set.format == Format::Rgba16f && set.cell == 1 {
        Ok(set)
    } else {
        Err(failed(
            "pixels_format",
            format!("the set {} is not of the pixels of a layer", hash.0),
        ))
    }
}

// --- Drawers ---------------------------------------------------------------------------------

/// What lends a drawer for a while, which the stack reads with (§7.9c): the prober of the engine,
/// one draw at a time; or, in the tests, a drawer of their own.
pub(super) trait Lend {
    /// Do `work` with the drawer.
    ///
    /// # Errors
    /// There is no card, or `work` fails.
    fn lend<T>(&mut self, work: impl FnOnce(&mut Drawer) -> Result<T, Fault>) -> Result<T, Fault>;
}

impl Lend for &Prober {
    fn lend<T>(&mut self, work: impl FnOnce(&mut Drawer) -> Result<T, Fault>) -> Result<T, Fault> {
        self.with(work)
    }
}

#[cfg(test)]
impl Lend for &mut Drawer {
    fn lend<T>(&mut self, work: impl FnOnce(&mut Drawer) -> Result<T, Fault>) -> Result<T, Fault> {
        work(self)
    }
}

// --- The merge -------------------------------------------------------------------------------

/// How the pixels of a pixel layer lie on the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placing {
    /// Moved by whole pixels: its pixel (x, y) is the picture's (x + by.0, y + by.1).
    Moved((i64, i64)),
    /// Turned, scaled, sheared or moved by a part of a pixel: resampled into the picture to be
    /// merged.
    Resampled,
}

/// How the pixels of a pixel layer placed by `transform` lie on the picture.
#[allow(
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::cast_possible_truncation,
    reason = "a move by whole pixels is told exactly, by the names of the six coefficients"
)]
fn placing(transform: &Affine) -> Placing {
    let [a, b, c, d, e, f] = transform.0;
    let whole_pixels =
        |value: f64| value.is_finite() && value.fract() == 0.0 && value.abs() < 1.0e12;
    if a == 1.0 && b == 0.0 && c == 0.0 && d == 1.0 && whole_pixels(e) && whole_pixels(f) {
        Placing::Moved((e as i64, f as i64))
    } else {
        Placing::Resampled
    }
}

/// The transform that moves a layer's pixels by `by` whole pixels: the identity of none.
#[allow(
    clippy::cast_precision_loss,
    reason = "a pixel of a layer, far below 2^52"
)]
fn translation(by: (i64, i64)) -> Affine {
    Affine([1.0, 0.0, 0.0, 1.0, by.0 as f64, by.1 as f64])
}

/// The rectangle of its own samples that the tiles of `set` cover, within it: none where it has
/// no tile.
fn tiles_rect(set: &TileSet) -> Option<Rect> {
    let side = i64::from(TILE);
    set.tiles
        .iter()
        .map(|Placed(column, row, _)| {
            let (x, y) = (i64::from(*column) * side, i64::from(*row) * side);
            rect_of(x, y, x + side, y + side)
        })
        .reduce(both)
        .map(|tiles| common(tiles, whole((set.width, set.height))))
}

/// The rectangle of the picture's pixels that `own`, a rectangle of a layer's own pixels, covers
/// once `transform` places it: the bounds of its corners, out to whole pixels; none where they
/// are not numbers.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "pixels of a picture, far below 2^52"
)]
fn placed_rect(own: Rect, transform: &Affine) -> Option<Rect> {
    let corners = [
        (own.x0, own.y0),
        (own.x1, own.y0),
        (own.x0, own.y1),
        (own.x1, own.y1),
    ]
    .map(|(x, y)| transform.apply((x as f64, y as f64)));
    let mut low = (f64::INFINITY, f64::INFINITY);
    let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (x, y) in corners {
        low = (low.0.min(x), low.1.min(y));
        high = (high.0.max(x), high.1.max(y));
    }
    let finite = [low.0, low.1, high.0, high.1]
        .iter()
        .all(|value| value.is_finite() && value.abs() < 1.0e12);
    finite.then(|| {
        rect_of(
            low.0.floor() as i64,
            low.1.floor() as i64,
            high.0.ceil() as i64,
            high.1.ceil() as i64,
        )
    })
}

/// `layer` as it is laid alone over nothing to give its own pixels on the picture: opaque,
/// Normal, shown and unmasked.
fn plain(layer: &Layer) -> Layer {
    Layer {
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked: false,
        mask: None,
        ..layer.clone()
    }
}

/// The grade layer, shown.
fn grade_layer() -> Layer {
    Layer {
        id: GRADE_LAYER.to_owned(),
        name: String::new(),
        content: LayerContent::Grade,
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked: false,
        mask: None,
    }
}

/// What a merge reads of the stack of the current version, and merges: the layer merged down,
/// the pixel layer below it, and the lower's content.
#[derive(Clone, Debug)]
struct Plan {
    /// The place of the version among the photo's versions.
    version: usize,
    upper: Layer,
    lower: Layer,
    /// The set of the lower layer, where it lies, and its marks.
    pixels: Hash,
    transform: Affine,
    retouch: bool,
    generated: bool,
}

impl Plan {
    /// What merging layer `layer` of `look` (version `version`) down reads.
    ///
    /// # Errors
    /// `look` has no layer `layer` (`missing`); it is the grade layer, there is none below it, it
    /// lies right above the grade layer, or the layer below it is not a pixel layer
    /// (`layer_kind`); or either is locked (`layer_locked`).
    fn of(look: &Look, version: usize, layer: &str) -> Result<Plan, JobFailure> {
        let (at, upper) = layers::find(&look.layers, layer).ok_or_else(|| {
            failed(
                "missing",
                format!("the current version of the photo has no layer {layer}"),
            )
        })?;
        if matches!(upper.content, LayerContent::Grade) {
            return Err(failed(
                "layer_kind",
                "the grade layer is merged into no other layer",
            ));
        }
        let lower = at
            .checked_sub(1)
            .and_then(|below| look.layers.get(below))
            .ok_or_else(|| {
                failed(
                    "layer_kind",
                    format!("there is no layer below layer {layer} to merge it into"),
                )
            })?;
        let LayerContent::Pixel {
            pixels,
            transform,
            retouch,
            generated,
        } = &lower.content
        else {
            let why = if matches!(lower.content, LayerContent::Grade) {
                format!(
                    "layer {layer} lies right above the grade layer, and is merged only into a \
                     pixel layer on its side of it"
                )
            } else {
                format!("the layer below layer {layer} is not a pixel layer")
            };
            return Err(failed("layer_kind", why));
        };
        if !lower.visible || !upper.visible {
            return Err(failed("layer_hidden", "show both layers before merging"));
        }
        if let Some(locked) = [lower, upper].into_iter().find(|one| one.locked) {
            return Err(failed(
                "layer_locked",
                format!("layer {} is locked", locked.id),
            ));
        }
        Ok(Plan {
            version,
            upper: upper.clone(),
            lower: lower.clone(),
            pixels: pixels.clone(),
            transform: *transform,
            retouch: *retouch,
            generated: *generated,
        })
    }

    /// How the lower layer's pixels lie on the picture.
    fn placing(&self) -> Placing {
        placing(&self.transform)
    }

    /// Whether the merged layer is marked as painted into by a generative model: where either
    /// layer was.
    fn generated(&self) -> bool {
        self.generated
            || matches!(
                self.upper.content,
                LayerContent::Pixel {
                    generated: true,
                    ..
                }
            )
    }
}

/// The rectangle of a picture of `picture` pixels that the merge of `plan` changes: where the
/// upper's pixels lie, of a pixel layer; all of the picture, of a warp, which moves the lower's
/// pixels about; else where the lower's pixels lie. All of the picture where the lower is
/// resampled into it.
///
/// # Errors
/// A set that it reads is not there or cannot be read.
fn area_of(store: &Store, plan: &Plan, picture: (u32, u32)) -> Result<Rect, JobFailure> {
    let all = whole(picture);
    if plan.placing() == Placing::Resampled {
        return Ok(all);
    }
    let (pixels, transform) = match &plan.upper.content {
        LayerContent::Pixel {
            pixels, transform, ..
        } => (pixels, transform),
        LayerContent::Liquify { .. } | LayerContent::Reshape(_) => return Ok(all),
        _ => (&plan.pixels, &plan.transform),
    };
    let set = pixel_set(store, pixels)?;
    Ok(tiles_rect(&set)
        .and_then(|own| placed_rect(own, transform))
        .map_or(NOTHING, |placed| common(placed, all)))
}

/// How far the first sample of a set moves for it to hold its own sample `low` (left of it or
/// above it, where `low` is below 0): by whole tiles, so that its tiles keep their samples; 0
/// where `low` is not below 0.
fn shift_for(low: i64) -> i64 {
    let below = u64::try_from(low.saturating_neg()).unwrap_or(0);
    let tile = u64::from(TILE);
    i64::try_from(below.div_ceil(tile) * tile).unwrap_or(i64::MAX)
}

/// `set` grown to hold `own`, a rectangle of its own samples that may lie beyond it: its tiles
/// where they were, moved by whole tiles where it grows left or up; and how far its first sample
/// moved, across and down.
///
/// # Errors
/// It would be larger than a set can be.
fn grown_to(set: &TileSet, own: Rect) -> Result<(TileSet, (i64, i64)), JobFailure> {
    let (dx, dy) = (shift_for(own.x0), shift_for(own.y0));
    let side =
        |from: u32, shift: i64, end: i64| u32::try_from((i64::from(from) + shift).max(end + shift));
    let (Ok(width), Ok(height)) = (side(set.width, dx, own.x1), side(set.height, dy, own.y1))
    else {
        return Err(failed(
            "failed",
            "the merged layer would be larger than a layer can be",
        ));
    };
    let tile = i64::from(TILE);
    let columns = u32::try_from(dx / tile).unwrap_or(0);
    let rows = u32::try_from(dy / tile).unwrap_or(0);
    let tiles = set
        .tiles
        .iter()
        .map(|Placed(column, row, digest)| Placed(column + columns, row + rows, *digest))
        .collect();
    let made = TileSet {
        width,
        height,
        tiles,
        ..set.clone()
    };
    made.check().map_err(|error| pixels_failure(&error))?;
    Ok((made, (dx, dy)))
}

/// The set that the merged pixels of `plan` are written into, and where its pixel (0, 0) lies on
/// the picture: the lower's own set grown to hold `area` where its transform moves it by whole
/// pixels; else an empty set of the picture's size, which lies on it as it is.
///
/// # Errors
/// The lower's set cannot be read, or would be larger than a set can be.
fn target(
    store: &Store,
    plan: &Plan,
    area: Rect,
    picture: (u32, u32),
) -> Result<(TileSet, (i64, i64)), JobFailure> {
    match plan.placing() {
        Placing::Resampled => Ok((
            TileSet::new(Format::Rgba16f, picture.0, picture.1, 1),
            (0, 0),
        )),
        Placing::Moved(by) => {
            let set = pixel_set(store, &plan.pixels)?;
            let (larger, shift) = grown_to(&set, moved(area, (-by.0, -by.1)))?;
            Ok((larger, (by.0 - shift.0, by.1 - shift.1)))
        }
    }
}

/// What a merge does to the lower layer's pixels: by the stack through a lent drawer
/// (`OnStack`), or by the tests' own.
trait Doer {
    /// The lower layer's pixels resampled into the picture over `rect` (its pixels at level 0),
    /// premultiplied, of its size.
    ///
    /// # Errors
    /// The picture cannot be read or drawn, or the lower cannot be read whole.
    fn resampled(&mut self, rect: Rect) -> Result<Plane<[f32; 4]>, Fault>;

    /// The upper layer done to `base`, the lower's pixels over `rect`.
    ///
    /// # Errors
    /// The picture cannot be read or drawn, or the upper cannot be read whole or done.
    fn applied(&mut self, base: Plane<[f32; 4]>, rect: Rect) -> Result<Plane<[f32; 4]>, Fault>;
}

/// The merge of two layers of a version done by its stack (`stack::apply_complete`), with a
/// drawer lent.
struct OnStack<'a, L: Lend> {
    lend: L,
    store: &'a Store,
    project: &'a Project,
    photo: &'a str,
    look: &'a Look,
    /// The lower layer as it is laid alone over nothing: its own pixels on the picture.
    lower: Layer,
    upper: &'a Layer,
}

impl<L: Lend> Doer for OnStack<'_, L> {
    fn resampled(&mut self, rect: Rect) -> Result<Plane<[f32; 4]>, Fault> {
        let (width, height) = size_of(rect);
        let (store, project, photo, look) = (self.store, self.project, self.photo, self.look);
        let lower = &self.lower;
        self.lend.lend(move |drawer| {
            let mut parts = StackParts {
                store,
                drawer,
                project,
                photo,
                look,
            };
            let nothing = Plane::new(width, height, [0.0_f32; 4]);
            stack::apply_complete(&mut parts, nothing, &[lower], rect, 0)
        })
    }

    fn applied(&mut self, base: Plane<[f32; 4]>, rect: Rect) -> Result<Plane<[f32; 4]>, Fault> {
        let lower = &self.lower;
        let (store, project, photo, look, upper) =
            (self.store, self.project, self.photo, self.look, self.upper);
        self.lend.lend(move |drawer| {
            let mut parts = StackParts {
                store,
                drawer,
                project,
                photo,
                look,
            };
            stack::merge_complete(&mut parts, lower, upper, base, rect)
        })
    }
}

/// How far about each pixel the upper layer `upper` of a version of `look` reads what is below
/// it, in pixels of a picture of `picture` pixels: `stack::reach` of it alone, shown, in a look of
/// its own; none of a pixel layer, which reads only its own pixels. The field of a warp is read
/// first (one pixel of it done by `doer`), so that the reach of its largest displacement is known.
///
/// # Errors
/// The field of a warp cannot be read.
fn margin_of(
    doer: &mut dyn Doer,
    look: &Look,
    upper: &Layer,
    picture: (u32, u32),
) -> Result<i64, JobFailure> {
    match &upper.content {
        LayerContent::Grade | LayerContent::Pixel { .. } => return Ok(0),
        LayerContent::Liquify { .. } | LayerContent::Reshape(_) => {
            doer.applied(Plane::new(1, 1, [0.0_f32; 4]), rect_of(0, 0, 1, 1))
                .map_err(|fault| failure(&fault))?;
        }
        LayerContent::Adjust { .. } | LayerContent::Smooth(_) | LayerContent::Beauty(_) => {}
    }
    let alone = Look {
        layers: vec![
            Layer {
                visible: true,
                ..upper.clone()
            },
            grade_layer(),
        ],
        ..look.clone()
    };
    #[allow(clippy::cast_possible_truncation, reason = "a ratio of sizes")]
    let units = (f64::from(picture.0.min(picture.1).max(1)) / REFERENCE) as f32;
    Ok(i64::from(stack::reach(&alone, 0, units)))
}

/// The lower layer's pixels of `plan` with the upper done to them by `doer` over `area` of a
/// picture of `picture` pixels, square by square, each read `margin` pixels further each way
/// within the picture, and their tiles stored in `store`: the set, and the transform that places
/// it; none where `area` is empty. `told` is told the share done before each square, and says
/// whether the job was cancelled.
///
/// # Errors
/// The lower's pixels cannot be read or the merged ones written, the upper cannot be done, or
/// the job was cancelled.
fn merged(
    store: &Store,
    plan: &Plan,
    area: Rect,
    picture: (u32, u32),
    margin: i64,
    doer: &mut dyn Doer,
    told: &mut dyn FnMut(f64) -> bool,
) -> Result<Option<(TileSet, Affine)>, JobFailure> {
    if is_empty(area) {
        return Ok(None);
    }
    let (mut set, by) = target(store, plan, area, picture)?;
    let own = match plan.placing() {
        Placing::Moved(at) => Some((pixel_set(store, &plan.pixels)?, at)),
        Placing::Resampled => None,
    };
    let all = whole(picture);
    let each = squares(moved(area, (-by.0, -by.1)));
    let count = each.len();
    for (done, square) in each.into_iter().enumerate() {
        if told(share_of(done, count)) {
            return Err(cancelled("merge"));
        }
        let on = moved(square, by);
        let read = common(grown(on, margin), all);
        let base = match &own {
            Some((lower, at)) => {
                clavilux_pixels::read_rgba(store, lower, moved(read, (-at.0, -at.1)), 0)
                    .map_err(|error| pixels_failure(&error))?
            }
            None => doer.resampled(read).map_err(|fault| failure(&fault))?,
        };
        let made = doer.applied(base, read).map_err(|fault| failure(&fault))?;
        let kept = cleaned(cut(&made, read, on));
        set = clavilux_pixels::write_rgba(store, &set, (square.x0, square.y0), &kept, true)
            .map_err(|error| pixels_failure(&error))?;
    }
    Ok(Some((set, translation(by))))
}

/// Whether photo `photo` of `project` is as the merge of `plan` read it: the same version
/// current, the upper layer as it was, right above the lower layer of the same content, which is
/// not locked.
fn holds(project: &Project, photo: &str, plan: &Plan) -> bool {
    let Ok((look, version)) = current(project, photo) else {
        return false;
    };
    let Some((at, upper)) = layers::find(&look.layers, &plan.upper.id) else {
        return false;
    };
    let below = at.checked_sub(1).and_then(|below| look.layers.get(below));
    version == plan.version
        && *upper == plan.upper
        && below.is_some_and(|lower| {
            lower.id == plan.lower.id
                && lower.content == plan.lower.content
                && lower.visible
                && !lower.locked
        })
}

/// The outcome of the merge of `plan` into photo `photo`, the lower's content made `content`:
/// the lower layer set to it where that changes it and the upper taken away, as one transaction;
/// its check; and the layer merged into.
///
/// # Errors
/// The content cannot be written as JSON.
fn outcome(photo: &str, plan: &Plan, content: &LayerContent) -> Result<JobOutcome, JobFailure> {
    let mut changes = Vec::with_capacity(2);
    if *content != plan.lower.content {
        let written =
            serde_json::to_value(content).map_err(|error| failed("failed", error.to_string()))?;
        changes.push(json!({
            "op": "set_layer",
            "photo": photo,
            "layer": plan.lower.id,
            "content": written,
        }));
    }
    changes.push(json!({"op": "remove_layer", "photo": photo, "layer": plan.upper.id}));
    let (photo, held) = (photo.to_owned(), plan.clone());
    Ok(JobOutcome {
        changes,
        check: Box::new(move |project: &Project| holds(project, &photo, &held)),
        result: json!({ "layer": plan.lower.id }),
        unrecorded: false,
    })
}

/// The job `merge` of photo `photo` (§11): the layer that `params` name (`layer`) merged down
/// into the pixel layer below it.
///
/// # Errors
/// No layer is named (`params`); the layer cannot be merged down (`missing`, `layer_kind`,
/// `layer_locked`); the photo's picture or the layers' pixels cannot be read, drawn or written
/// (`missing`, `draw`, `missing_pixels`, `pixels`, `failed`); or the job was cancelled.
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    if !params.as_object().is_some_and(|object| {
        object
            .keys()
            .all(|name| matches!(name.as_str(), "kind" | "layer"))
    }) {
        return Err(failed("params", "merge accepts only kind and layer"));
    }
    let layer = params.get("layer").and_then(Value::as_str).ok_or_else(|| {
        failed(
            "params",
            r#"the job merge names the layer merged down: {"kind": "merge", "layer": "y3"}"#,
        )
    })?;
    let parts = Arc::clone(&context.parts);
    (context.progress)("reading", 0.0);
    let snapshot = parts.state.blocking_lock().snapshot();
    let project: &Project = &snapshot;
    let (look, version) = current(project, photo)?;
    let plan = Plan::of(look, version, layer)?;
    let store = parts.pixels.as_ref();
    let picture = picture_of(parts.prober.library(), project, photo)?;
    let area = area_of(store, &plan, picture)?;
    let mut doer = OnStack {
        lend: parts.prober.as_ref(),
        store,
        project,
        photo,
        look,
        lower: plain(&plan.lower),
        upper: &plan.upper,
    };
    let margin = margin_of(&mut doer, look, &plan.upper, picture)?;
    let made = {
        let cancel = &context.cancel;
        let progress = &mut *context.progress;
        let mut told = |share: f64| {
            progress("reading", share);
            cancel.is_cancelled()
        };
        merged(store, &plan, area, picture, margin, &mut doer, &mut told)?
    };
    (context.progress)("writing", WRITING_SHARE);
    let (pixels, transform) = match made {
        Some((set, transform)) => {
            let digest = store
                .put_set(&set)
                .map_err(|error| pixels_failure(&error))?;
            (Hash(digest.hex()), transform)
        }
        None => (plan.pixels.clone(), plan.transform),
    };
    let lower_content = LayerContent::Pixel {
        pixels,
        transform,
        retouch: plan.retouch,
        generated: plan.generated(),
    };
    outcome(photo, &plan, &lower_content)
}

#[cfg(test)]
mod tests {
    //! The bounds that these tests hold pixels to, guessed before they were first run:
    //!
    //! | bound | what | guessed |
    //! |---|---|---|
    //! | `SAME` | a sample against what it should be: zone L of the layers merged against that of the two layers (drawn on the card), merged pixels against their formula (half floats) | 1e-3 |
    //! | `GREY` | how far apart the channels of a colour taken for a grey are | 0.02 |
    //! | `0.01` | the least red of the grey that the adjustment makes of the red of sRGB (some 0.037 by the sums: 0.2126 of the codes of sRGB, made linear); of the red of Rec.2020, beyond the gamut of sRGB, it made −0.0698 at the first run | 0.01 |
    //! | `0.1` | how much bluer than red the background left blue is | 0.1 |

    use clavilux_model::beauty::{Beauty, Spot};
    use clavilux_model::grade::{Grade, Kind, Link, Node, NodeKind, Param};
    use clavilux_model::layers::Mask;
    use clavilux_model::photo_analysis::Analysis;
    use clavilux_model::{History, Media, Op, Photo};
    use clavilux_pixels::{read_rgba, write_field, write_rgba};

    use super::*;
    use crate::photo::stack::beauty::samples;
    use crate::photo::store::analysis_key;

    const SAME: f32 = 1e-3;
    const GREY: f32 = 0.02;

    /// Premultiplied green at half its alpha, red at half its alpha and blue at half its alpha:
    /// each a half float exactly, and so are what they make laid over each other.
    const GREEN: [f32; 4] = [0.0, 0.5, 0.0, 0.5];
    const RED: [f32; 4] = [0.25, 0.0, 0.0, 0.5];
    const BLUE: [f32; 4] = [0.0, 0.0, 0.5, 0.5];

    /// The size of the picture of the photo of the tests that read no picture.
    const PICTURE: (u32, u32) = (64, 48);

    /// A layer `id` of `content`, opaque, Normal, shown, with no mask.
    fn layer(id: &str, content: LayerContent) -> Layer {
        Layer {
            id: id.to_owned(),
            name: String::new(),
            content,
            opacity: 1.0,
            blend: Composite::Normal,
            visible: true,
            locked: false,
            mask: None,
        }
    }

    /// A pixel layer `id` of the set `pixels`, placed by `transform`.
    fn pixel_layer(id: &str, pixels: Hash, transform: Affine) -> Layer {
        layer(
            id,
            LayerContent::Pixel {
                pixels,
                transform,
                retouch: false,
                generated: false,
            },
        )
    }

    /// The set of `plane` (cell 1) put in `store`.
    fn stored(store: &Store, plane: &Plane<[f32; 4]>) -> Hash {
        let base = TileSet::new(Format::Rgba16f, plane.width, plane.height, 1);
        let set = write_rgba(store, &base, (0, 0), plane, true).unwrap();
        Hash(store.put_set(&set).unwrap().hex())
    }

    /// A project with a still of [`PICTURE`] pixels, its media `m9`, and a photo `p1` of it
    /// whose current version is `look`.
    fn project_with(look: Look) -> Project {
        let mut project = Project::sample();
        let mut media = Media::clone(&project.media[0]);
        media.id = "m9".into();
        media.path = "still.png".into();
        media.name = "still.png".into();
        let video = media.facts.video.as_mut().unwrap();
        video.still = true;
        video.width = PICTURE.0;
        video.height = PICTURE.1;
        video.rotation = 0;
        video.mirror = false;
        video.color = None;
        project.media.push(media.into());
        let mut photo = Photo::new("p1", "m9");
        photo.versions[0] = look;
        project.photos.push(photo.into());
        project
    }

    /// A look of `stack`.
    fn look_of(stack: Vec<Layer>) -> Look {
        Look {
            layers: stack,
            ..Look::new("v1")
        }
    }

    /// `project` with the layers of the current version of photo `p1` set to `stack`.
    fn with_layers(project: &Project, stack: Vec<Layer>) -> Project {
        let mut project = project.clone();
        project.photos[0].current_mut().unwrap().layers = stack;
        project
    }

    /// `top` (premultiplied) laid over `below` by the plain over.
    fn over(top: [f32; 4], below: [f32; 4]) -> [f32; 4] {
        let rest = 1.0 - top[3];
        std::array::from_fn(|channel| top[channel] + rest * below[channel])
    }

    /// Whether `x`, `y` lies within `rect`.
    fn inside(rect: Rect, x: i64, y: i64) -> bool {
        (rect.x0..rect.x1).contains(&x) && (rect.y0..rect.y1).contains(&y)
    }

    /// Whether two samples are within [`SAME`] of each other in every channel.
    fn close(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < SAME)
    }

    /// That `got` is within [`SAME`] of `wanted` in every channel.
    #[track_caller]
    fn near(got: [f32; 4], wanted: [f32; 4]) {
        assert!(close(got, wanted), "{got:?} is not {wanted:?}");
    }

    /// The largest difference of any channel of two planes of one size.
    fn worst(a: &Plane<[f32; 4]>, b: &Plane<[f32; 4]>) -> f32 {
        assert_eq!((a.width, a.height), (b.width, b.height));
        a.data
            .iter()
            .zip(&b.data)
            .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()))
            .fold(0.0, f32::max)
    }

    /// What the tests merge with, without a card: the upper layer is `colour` (premultiplied)
    /// laid by the plain over onto the pixels below it within `within` of the picture, and the
    /// lower's pixels resampled into the picture are `beneath` everywhere; the rectangles that it
    /// is asked to do are kept.
    struct Painted {
        colour: [f32; 4],
        within: Rect,
        beneath: [f32; 4],
        asked: Vec<Rect>,
    }

    impl Painted {
        fn new(colour: [f32; 4], within: Rect) -> Painted {
            Painted {
                colour,
                within,
                beneath: BLUE,
                asked: Vec::new(),
            }
        }
    }

    impl Doer for Painted {
        fn resampled(&mut self, rect: Rect) -> Result<Plane<[f32; 4]>, Fault> {
            let (width, height) = size_of(rect);
            Ok(Plane::new(width, height, self.beneath))
        }

        fn applied(
            &mut self,
            mut base: Plane<[f32; 4]>,
            rect: Rect,
        ) -> Result<Plane<[f32; 4]>, Fault> {
            self.asked.push(rect);
            for y in 0..base.height {
                for x in 0..base.width {
                    if inside(self.within, rect.x0 + i64::from(x), rect.y0 + i64::from(y)) {
                        let below = base.at(x, y);
                        *base.at_mut(x, y) = over(self.colour, below);
                    }
                }
            }
            Ok(base)
        }
    }

    /// The pixels of `set` over `rect` of its own samples.
    fn pixels_of(store: &Store, set: &TileSet, rect: Rect) -> Plane<[f32; 4]> {
        read_rgba(store, set, rect, 0).unwrap()
    }

    /// What merging the layer `upper` of `look` down into a picture of `picture` pixels makes, by
    /// `doer`, nothing cancelled.
    fn merge_of(
        store: &Store,
        look: &Look,
        upper: &str,
        picture: (u32, u32),
        doer: &mut dyn Doer,
    ) -> (TileSet, Affine) {
        let plan = Plan::of(look, 0, upper).unwrap();
        let area = area_of(store, &plan, picture).unwrap();
        merged(store, &plan, area, picture, 0, doer, &mut |_| false)
            .unwrap()
            .unwrap()
    }

    #[test]
    fn the_squares_of_an_area_are_of_4096_pixels_on_whole_multiples_of_it_cut_to_it() {
        let squares = squares(rect_of(-10, 0, 5000, 10));
        assert_eq!(
            squares,
            vec![
                rect_of(-10, 0, 0, 10),
                rect_of(0, 0, 4096, 10),
                rect_of(4096, 0, 5000, 10),
            ]
        );
        assert_eq!(super::squares(NOTHING), Vec::<Rect>::new());
    }

    #[test]
    fn a_merge_lays_the_upper_over_the_lowers_pixels_where_it_lies_and_leaves_them_elsewhere() {
        let store = Store::in_memory();
        let lower = stored(&store, &Plane::new(64, 48, GREEN));
        let upper = stored(&store, &Plane::new(64, 48, [0.1, 0.0, 0.0, 0.1]));
        let look = look_of(vec![
            pixel_layer("y1", lower, Affine::IDENTITY),
            pixel_layer("y2", upper, Affine::IDENTITY),
            grade_layer(),
        ]);
        let mut doer = Painted::new(RED, rect_of(16, 16, 48, 40));
        let (set, transform) = merge_of(&store, &look, "y2", PICTURE, &mut doer);
        assert_eq!(transform, Affine::IDENTITY);
        assert_eq!((set.width, set.height), (64, 48));
        // One square of the picture, read with nothing about it: a pixel layer reads its own.
        assert_eq!(doer.asked, vec![whole(PICTURE)]);
        let merged = pixels_of(&store, &set, whole(PICTURE));
        near(merged.at(20, 20), over(RED, GREEN));
        near(merged.at(5, 5), GREEN);
        near(merged.at(60, 44), GREEN);
    }

    #[test]
    fn a_lower_layer_moved_by_whole_pixels_keeps_its_pixels_and_grows_by_whole_tiles() {
        let store = Store::in_memory();
        let picture = (600, 64);
        let lower = stored(&store, &Plane::new(64, 64, GREEN));
        let upper = stored(&store, &Plane::new(600, 64, [0.1, 0.0, 0.0, 0.1]));
        let look = look_of(vec![
            pixel_layer("y1", lower, Affine([1.0, 0.0, 0.0, 1.0, 300.0, 0.0])),
            pixel_layer("y2", upper, Affine::IDENTITY),
            grade_layer(),
        ]);
        let mut doer = Painted::new(RED, whole(picture));
        let (set, transform) = merge_of(&store, &look, "y2", picture, &mut doer);
        // The upper reaches 300 pixels left of the lower: it grows left by two whole tiles.
        assert_eq!(transform, Affine([1.0, 0.0, 0.0, 1.0, -212.0, 0.0]));
        assert_eq!((set.width, set.height), (812, 64));
        let merged = pixels_of(&store, &set, rect_of(0, 0, 812, 64));
        // The lower's own pixel 5 lies at 305 of the picture, as it did.
        near(merged.at(512 + 5, 5), over(RED, GREEN));
        // At 88 of the picture there was nothing of the lower.
        near(merged.at(300, 5), RED);
        // Left of the picture nothing is merged.
        near(merged.at(100, 5), [0.0; 4]);
    }

    #[test]
    fn a_lower_layer_turned_by_its_transform_is_resampled_into_a_layer_of_the_picture() {
        let store = Store::in_memory();
        let upper = stored(&store, &Plane::new(64, 48, [0.1, 0.0, 0.0, 0.1]));
        let look = look_of(vec![
            pixel_layer(
                "y1",
                Hash("ab".repeat(32)),
                Affine([0.0, 1.0, -1.0, 0.0, 48.0, 0.0]),
            ),
            pixel_layer("y2", upper, Affine::IDENTITY),
            grade_layer(),
        ]);
        let mut doer = Painted::new(RED, rect_of(0, 0, 32, 48));
        let (set, transform) = merge_of(&store, &look, "y2", PICTURE, &mut doer);
        assert_eq!(transform, Affine::IDENTITY);
        assert_eq!((set.width, set.height), PICTURE);
        let merged = pixels_of(&store, &set, whole(PICTURE));
        near(merged.at(5, 5), over(RED, BLUE));
        near(merged.at(40, 5), BLUE);
    }

    #[test]
    fn a_merge_that_is_cancelled_stops_before_its_next_square() {
        let store = Store::in_memory();
        let lower = stored(&store, &Plane::new(64, 48, GREEN));
        let upper = stored(&store, &Plane::new(64, 48, RED));
        let look = look_of(vec![
            pixel_layer("y1", lower, Affine::IDENTITY),
            pixel_layer("y2", upper, Affine::IDENTITY),
            grade_layer(),
        ]);
        let plan = Plan::of(&look, 0, "y2").unwrap();
        let area = area_of(&store, &plan, PICTURE).unwrap();
        let mut doer = Painted::new(RED, whole(PICTURE));
        let refused =
            merged(&store, &plan, area, PICTURE, 0, &mut doer, &mut |_| true).unwrap_err();
        assert_eq!(refused.reason, "cancelled");
        assert_eq!(doer.asked, Vec::<Rect>::new());
    }

    #[test]
    fn a_layer_is_merged_only_down_into_an_unlocked_pixel_layer_on_its_side_of_the_grade_layer() {
        let pixel = |id: &str| pixel_layer(id, Hash("ab".repeat(32)), Affine::IDENTITY);
        let locked = |id: &str| Layer {
            locked: true,
            ..pixel(id)
        };
        let adjust = layer(
            "y1",
            LayerContent::Adjust {
                grade: Grade::default(),
            },
        );
        let reason = |stack: Vec<Layer>, upper: &str| {
            Plan::of(&look_of(stack), 0, upper).unwrap_err().reason
        };
        let above = vec![pixel("y1"), grade_layer(), pixel("y2")];
        assert_eq!(reason(above.clone(), "y2"), "layer_kind");
        assert_eq!(reason(above.clone(), "y1"), "layer_kind");
        assert_eq!(reason(above.clone(), GRADE_LAYER), "layer_kind");
        assert_eq!(reason(above, "y9"), "missing");
        assert_eq!(
            reason(vec![adjust, pixel("y2"), grade_layer()], "y2"),
            "layer_kind"
        );
        assert_eq!(
            reason(vec![locked("y1"), pixel("y2"), grade_layer()], "y2"),
            "layer_locked"
        );
        assert_eq!(
            reason(vec![pixel("y1"), locked("y2"), grade_layer()], "y2"),
            "layer_locked"
        );
        // Two pixel layers above the grade layer merge as two below it do.
        let plan = Plan::of(
            &look_of(vec![grade_layer(), pixel("y1"), pixel("y2")]),
            0,
            "y2",
        )
        .unwrap();
        assert_eq!(plan.lower.id, "y1");
    }

    #[test]
    fn the_merged_layer_is_generated_where_either_layer_was() {
        let pixel = |id: &str, generated: bool| {
            layer(
                id,
                LayerContent::Pixel {
                    pixels: Hash("ab".repeat(32)),
                    transform: Affine::IDENTITY,
                    retouch: id == "y1",
                    generated,
                },
            )
        };
        let smooth = layer(
            "y2",
            LayerContent::Smooth(clavilux_model::layers::Smooth {
                strength: 0.5,
                texture: 1.0,
                radius: 10.0,
            }),
        );
        let generated = |stack: Vec<Layer>| {
            let plan = Plan::of(&look_of(stack), 0, "y2").unwrap();
            plan.generated()
        };
        assert!(generated(vec![
            pixel("y1", false),
            pixel("y2", true),
            grade_layer()
        ]));
        assert!(generated(vec![pixel("y1", true), smooth, grade_layer()]));
        assert!(!generated(vec![
            pixel("y1", false),
            pixel("y2", false),
            grade_layer()
        ]));
        // The content made keeps the lower's marks, and is generated where either was.
        let look = look_of(vec![pixel("y1", false), pixel("y2", true), grade_layer()]);
        let plan = Plan::of(&look, 0, "y2").unwrap();
        let content = LayerContent::Pixel {
            pixels: Hash("cd".repeat(32)),
            transform: Affine::IDENTITY,
            retouch: plan.retouch,
            generated: plan.generated(),
        };
        let made = outcome("p1", &plan, &content).unwrap();
        assert_eq!(made.changes[0]["content"]["generated"], json!(true));
        assert_eq!(made.changes[0]["content"]["retouch"], json!(true));
    }

    #[test]
    fn a_merge_is_one_step_and_refuses_stale() {
        let stack = vec![
            pixel_layer("y1", Hash("ab".repeat(32)), Affine::IDENTITY),
            pixel_layer("y2", Hash("cd".repeat(32)), Affine::IDENTITY),
            grade_layer(),
        ];
        let project = project_with(look_of(stack.clone()));
        let (look, version) = current(&project, "p1").unwrap();
        let plan = Plan::of(look, version, "y2").unwrap();
        let content = LayerContent::Pixel {
            pixels: Hash("ef".repeat(32)),
            transform: Affine::IDENTITY,
            retouch: false,
            generated: false,
        };
        let made = outcome("p1", &plan, &content).unwrap();
        assert!(!made.unrecorded);
        assert_eq!(made.result, json!({ "layer": "y1" }));
        assert!((made.check)(&project));
        // Applied as one transaction: one step, which one undo takes back.
        let ops: Vec<Op> = made
            .changes
            .iter()
            .map(|change| serde_json::from_value(change.clone()).unwrap())
            .collect();
        let mut history = History::new(project.clone());
        history.apply(ops, "desktop").unwrap();
        let after = &history.project().photos[0].current().unwrap().layers;
        assert_eq!(after.len(), 2);
        assert_eq!((after[0].id.as_str(), &after[0].content), ("y1", &content));
        history.undo("desktop").unwrap().unwrap();
        assert_eq!(history.project().photos[0].current().unwrap().layers, stack);
        // What it read changed: stale.
        let changed = |at: usize, layer: Layer| {
            let mut stack = stack.clone();
            stack[at] = layer;
            with_layers(&project, stack)
        };
        let upper = changed(
            1,
            Layer {
                opacity: 0.5,
                ..stack[1].clone()
            },
        );
        assert!(!(made.check)(&upper));
        let lower = changed(
            0,
            pixel_layer("y1", Hash("12".repeat(32)), Affine::IDENTITY),
        );
        assert!(!(made.check)(&lower));
        let locked = changed(
            0,
            Layer {
                locked: true,
                ..stack[0].clone()
            },
        );
        assert!(!(made.check)(&locked));
        let mut chosen = project.clone();
        let photo = &mut chosen.photos[0];
        let again = photo.versions[0].clone();
        photo.versions.push(again);
        photo.version = 1;
        assert!(!(made.check)(&chosen));
    }

    /// A grade of one corrector that takes every colour out.
    fn greyed() -> Grade {
        let mut node = Node::new("n1", Kind::Corrector);
        let NodeKind::Corrector(settings) = &mut node.kind else {
            unreachable!("a corrector")
        };
        settings.primaries.saturation = Param::Fixed(0.0);
        Grade {
            nodes: vec![node],
            links: vec![Link::rgb("source", "n1"), Link::rgb("n1", "output")],
        }
    }

    /// Zone L of `project`'s photo `p1` below its layer `until`, all of a picture of `picture`
    /// pixels, drawn with `drawer`.
    fn zone(
        store: &Store,
        drawer: &mut Drawer,
        project: &Project,
        until: usize,
        picture: (u32, u32),
    ) -> Plane<[f32; 4]> {
        let look = project.photos[0].current().unwrap();
        let mut parts = StackParts {
            store,
            drawer,
            project,
            photo: "p1",
            look,
        };
        stack::composite_until(&mut parts, until, whole(picture), 0).unwrap()
    }

    /// What the merge of `plan` of the current version of photo `p1` of `project` makes, by the
    /// stack drawn with `drawer`, as the job makes it.
    fn merged_on_stack(
        store: &Store,
        drawer: &mut Drawer,
        project: &Project,
        plan: &Plan,
        picture: (u32, u32),
    ) -> Result<Option<(TileSet, Affine)>, JobFailure> {
        let look = project.photos[0].current().unwrap();
        let area = area_of(store, plan, picture)?;
        let mut doer = OnStack {
            lend: drawer,
            store,
            project,
            photo: "p1",
            look,
            lower: plain(&plan.lower),
            upper: &plan.upper,
        };
        let margin = margin_of(&mut doer, look, &plan.upper, picture)?;
        merged(store, plan, area, picture, margin, &mut doer, &mut |_| {
            false
        })
    }

    /// The project of `project` with its layer `upper` merged down by the stack drawn with
    /// `drawer`, as the job merges it.
    fn merged_down(
        store: &Store,
        drawer: &mut Drawer,
        project: &Project,
        upper: &str,
        picture: (u32, u32),
    ) -> Project {
        let look = project.photos[0].current().unwrap();
        let plan = Plan::of(look, 0, upper).unwrap();
        let (set, transform) = merged_on_stack(store, drawer, project, &plan, picture)
            .unwrap()
            .unwrap();
        let content = LayerContent::Pixel {
            pixels: Hash(store.put_set(&set).unwrap().hex()),
            transform,
            retouch: plan.retouch,
            generated: plan.generated(),
        };
        let mut stack: Vec<Layer> = look
            .layers
            .iter()
            .filter(|layer| layer.id != plan.upper.id)
            .cloned()
            .collect();
        for layer in &mut stack {
            if layer.id == plan.lower.id {
                layer.content.clone_from(&content);
            }
        }
        with_layers(project, stack)
    }

    #[test]
    fn merging_two_half_opaque_layers_draws_what_the_two_drew() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        crate::photo::tests::png(&path, 40, 30, |_, _| [128, 128, 128]);
        let store = Store::in_memory();
        let red = stored(&store, &Plane::new(40, 30, [0.5, 0.0, 0.0, 0.5]));
        let blue = stored(&store, &Plane::new(20, 30, BLUE));
        let project = with_layers(
            &crate::photo::tests::project(&path, (40, 30), 0, false),
            vec![
                pixel_layer("y1", red, Affine::IDENTITY),
                pixel_layer("y2", blue, Affine::IDENTITY),
                grade_layer(),
            ],
        );
        let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
        let before = zone(&store, &mut drawer, &project, 2, (40, 30));
        let after_merge = merged_down(&store, &mut drawer, &project, "y2", (40, 30));
        let after = zone(&store, &mut drawer, &after_merge, 1, (40, 30));
        let difference = worst(&before, &after);
        assert!(difference < SAME, "{difference}");
        // The lower's pixels: the blue over the red where the blue lies, the red elsewhere.
        let LayerContent::Pixel { pixels, .. } =
            &after_merge.photos[0].current().unwrap().layers[0].content
        else {
            panic!("the merged layer is a pixel layer")
        };
        let set = store.set(&Digest::parse(&pixels.0).unwrap()).unwrap();
        let merged = pixels_of(&store, &set, whole((40, 30)));
        near(merged.at(5, 5), [0.25, 0.0, 0.5, 0.75]);
        near(merged.at(30, 5), [0.5, 0.0, 0.0, 0.5]);
    }

    #[test]
    fn merging_an_adjustment_layer_grades_the_lowers_pixels_alone() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        crate::photo::tests::png(&path, 40, 30, |_, _| [40, 80, 200]);
        let store = Store::in_memory();
        // The red of sRGB, in linear Rec.2020. A project of DaVinci YRGB grades in the codes of
        // sRGB (`managed::photo_input`), which keep a colour beyond its gamut beyond 0..1: the
        // red of Rec.2020 itself is such a colour, and its grey there is below 0.
        let red = stored(
            &store,
            &Plane::new(20, 30, [0.627_4, 0.069_1, 0.016_4, 1.0]),
        );
        let project = with_layers(
            &crate::photo::tests::project(&path, (40, 30), 0, false),
            vec![
                pixel_layer("y1", red, Affine::IDENTITY),
                layer("y2", LayerContent::Adjust { grade: greyed() }),
                grade_layer(),
            ],
        );
        let grey = |rgb: [f32; 4]| {
            (rgb[0] - rgb[1]).abs() < GREY && (rgb[1] - rgb[2]).abs() < GREY && rgb[0] > 0.01
        };
        let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
        let before = zone(&store, &mut drawer, &project, 2, (40, 30));
        assert!(grey(before.at(5, 5)), "{:?}", before.at(5, 5));
        assert!(grey(before.at(30, 5)), "{:?}", before.at(30, 5));
        let after_merge = merged_down(&store, &mut drawer, &project, "y2", (40, 30));
        let after = zone(&store, &mut drawer, &after_merge, 1, (40, 30));
        // The red layer is grey; the picture beside it is left as blue as it is.
        assert!(grey(after.at(5, 5)), "{:?}", after.at(5, 5));
        let beside = after.at(30, 5);
        assert!(beside[2] > beside[0] + 0.1, "{beside:?}");
    }

    #[test]
    fn a_merge_fails_as_missing_pixels_where_something_of_either_layer_cannot_be_read() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        crate::photo::tests::png(&path, 40, 30, |_, _| [128, 128, 128]);
        let still = crate::photo::tests::project(&path, (40, 30), 0, false);
        let store = Store::in_memory();
        let there = stored(&store, &Plane::new(40, 30, GREEN));
        let gone = Hash("ab".repeat(32));
        // A set that is there, of a tile that is not.
        let torn =
            TileSet::new(Format::Rgba16f, 40, 30, 1).with([(0, 0, Some(Digest::of(b"no tile")))]);
        let torn = Hash(store.stage_set(torn).hex());
        let lower = pixel_layer("y1", there.clone(), Affine::IDENTITY);
        let upper = pixel_layer("y2", there, Affine::IDENTITY);
        let masked = Layer {
            mask: Some(Mask {
                pixels: gone.clone(),
                enabled: true,
            }),
            ..upper.clone()
        };
        let warp = |field: Hash| {
            layer(
                "y2",
                LayerContent::Liquify {
                    field,
                    freeze: None,
                },
            )
        };
        // Turned by a quarter, a lower layer is resampled into the picture by the stack.
        let turned = Affine([0.0, 1.0, -1.0, 0.0, 40.0, 0.0]);
        let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
        let mut merge = |stack: &[Layer; 2]| {
            let project = with_layers(&still, [&stack[..], &[grade_layer()]].concat());
            let plan = Plan::of(project.photos[0].current().unwrap(), 0, "y2").unwrap();
            merged_on_stack(&store, &mut drawer, &project, &plan, (40, 30))
        };
        for stack in [
            [
                lower.clone(),
                pixel_layer("y2", torn.clone(), Affine::IDENTITY),
            ],
            [lower.clone(), masked],
            [lower.clone(), warp(gone.clone())],
            [pixel_layer("y1", gone, turned), upper.clone()],
            [pixel_layer("y1", torn, turned), upper],
        ] {
            let failed = merge(&stack).unwrap_err();
            assert_eq!(failed.reason, "missing_pixels", "{stack:?}");
        }
        // A tile that comes later is read by the drawer that did not find it.
        let elsewhere = Store::in_memory();
        let base = TileSet::over_picture(Format::Rg16f, (40, 30), 4);
        let right = Plane::new(base.width, base.height, [8.0_f32, 0.0]);
        let field = write_field(&elsewhere, &base, (0, 0), &right, true).unwrap();
        let tile = elsewhere.tile(&field.tiles[0].2).unwrap();
        let late = [lower, warp(Hash(store.stage_set(field).hex()))];
        let failed = merge(&late).unwrap_err();
        assert_eq!(failed.reason, "missing_pixels");
        store.put_tile(&tile).unwrap();
        assert!(merge(&late).unwrap().is_some());
    }

    #[test]
    fn a_beauty_merge_reads_only_the_target_layer_even_when_a_spot_reaches_past_it() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        crate::photo::tests::png(&path, 40, 30, |_, _| [128, 128, 128]);
        let still = crate::photo::tests::project(&path, (40, 30), 0, false);
        let store = Store::in_memory();
        let there = stored(&store, &Plane::new(40, 30, GREEN));
        // The spot overlaps the edge of the merge target. The extra samples must
        // stay transparent there even if another layer is visible underneath.
        let lower = stored(&store, &Plane::new(8, 8, BLUE));
        let analysis = Analysis {
            key: analysis_key(&still, "p1").unwrap(),
            ..samples::analysis((40, 30), vec![])
        };
        let json = serde_json::to_vec(&analysis).unwrap();
        let beauty = Beauty {
            spots: vec![Spot {
                x: 8.0,
                y: 8.0,
                radius: 2.0,
            }],
            ..samples::plain(Some(Hash(store.put_analysis(&json).unwrap().hex())))
        };
        let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
        let mut merge = |lowest: Hash, target: Hash| {
            let stack = vec![
                pixel_layer("y1", lowest, Affine::IDENTITY),
                pixel_layer("y2", target, Affine::IDENTITY),
                layer("y3", LayerContent::Beauty(Box::new(beauty.clone()))),
                grade_layer(),
            ];
            let project = with_layers(&still, stack);
            let plan = Plan::of(project.photos[0].current().unwrap(), 0, "y3").unwrap();
            merged_on_stack(&store, &mut drawer, &project, &plan, (40, 30))
        };
        let missing = Hash("ab".repeat(32));
        let expected = merge(there.clone(), lower.clone()).unwrap().unwrap();
        let actual = merge(missing.clone(), lower).unwrap().unwrap();
        assert_eq!(actual, expected);
        let failed = merge(there, missing).unwrap_err();
        assert_eq!(failed.reason, "missing_pixels");
    }
}
