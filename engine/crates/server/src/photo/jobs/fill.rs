//! The content-aware fill of the selection (photo spec §9.5, §11 `fill`): a job, one step.
//!
//! The hole is the selection of the photo's current version thresholded at 128 and dilated by 2
//! pixels (`clavilux_pixels::raster::grow`). It is filled by exemplars after Criminisi
//! (`clavilux_retouch::inpaint::criminisi`, patches of 9 × 9 sought within 3 × the longer side of
//! the hole's bounding box) from the picture about it, sampled "current and below" (§9.1: the
//! zone-L composite of the background and the layers up to and including the Retouch layer,
//! `tools::sample::sampled_in`), at the pyramid level that makes the longer side of the hole's
//! bounding box at most [`LONGEST`] pixels; the fill is resampled bicubically to the picture's
//! pixels, its seam corrected by the Laplace equation (`retouch::seam_corrected`, on the prober's
//! card), and laid by the hole's soft edge into the Retouch layer (`retouch::write_patch`, which
//! finds it as `tools::target::retouch_layer_of` does, or plans a new one below the lowest warp:
//! §3.11, §7.7), its tiles persisted. The outcome is that one `set_layer` or `add_layer`, applied
//! as one transaction: one step. A new layer is added as `$retouch`, which the result names, so
//! that the result tells the id that the engine gave it.
//!
//! Before it is applied, the job's check holds the project to what it read: the same version
//! current, the same selection, and the same Retouch layer of the same content (or still none);
//! else it fails as stale. Its progress is told by stages (`reading`, `filling`, `writing`), the fill's
//! share as its patches are laid; `photo.job.cancel` stops the fill between two patches.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use clavilux_compose::Gpu;
use clavilux_model::layers::{Hash, LayerContent};
use clavilux_model::{Look, Project};
use clavilux_pixels::{raster, Digest, Plane, Rect, Store, TileSet, TILE};
use clavilux_retouch::{filter, inpaint};
use serde_json::{json, Value};

use super::{JobContext, JobFailure, JobOutcome};
use crate::photo::retouch::{self, RetouchWrite};
use crate::photo::stack::StackParts;
use crate::photo::still::Wanted;
use crate::photo::tools::sample::{sampled_in, Sample};
use crate::photo::tools::target::{retouch_layer_of, TargetLayer};
use crate::photo::tools::ToolRefusal;
use crate::photo::{draw, Library};
use crate::rpc::Fault;

/// The longest side, in pixels of the level it is filled at, of the bounding box of a hole that
/// is filled (§9.5): a longer one is filled at the pyramid level that makes it so.
const LONGEST: i64 = 512;

/// The side of the patches of Criminisi's filling.
const PATCH: u32 = 9;

/// How far the selection is grown to make the hole, in pixels (§9.5).
const GROW: f64 = 2.0;

/// How many pixels about the hole are read and written: the edge that the Laplace correction is
/// held to, and a pixel more.
const MARGIN: i64 = 2;

/// The name of a Retouch layer that the fill makes where the asker gives none.
const RETOUCH_NAME: &str = "Retouch";

/// The id that a new Retouch layer is added with: a name of the transaction (`$` and a word),
/// which the engine gives an id of its own and the result of the job then tells.
const NEW_LAYER: &str = "$retouch";

/// How often the fill's share is told, in patches laid, and about how many pixels of a hole a
/// patch fills (a third of the patch: what the share is reckoned by).
const TELL_EVERY: u32 = 64;
const FILLED_EACH: u32 = PATCH * PATCH / 3;

/// The shares of the job at which its stages begin.
const FILL_SHARE: f64 = 0.2;
const WRITE_SHARE: f64 = 0.85;

// --- Rectangles ------------------------------------------------------------------------------

/// A rectangle that holds no pixel.
const NOTHING: Rect = Rect {
    x0: 0,
    y0: 0,
    x1: 0,
    y1: 0,
};

/// Whether `rect` holds no pixel.
fn is_empty(rect: Rect) -> bool {
    rect.x1 <= rect.x0 || rect.y1 <= rect.y0
}

/// How many pixels `rect` holds across and down.
fn size_of(rect: Rect) -> (u32, u32) {
    (
        u32::try_from(rect.x1 - rect.x0).unwrap_or(0),
        u32::try_from(rect.y1 - rect.y0).unwrap_or(0),
    )
}

/// What `a` and `b` have in common (maybe nothing).
fn common(a: Rect, b: Rect) -> Rect {
    Rect {
        x0: a.x0.max(b.x0),
        y0: a.y0.max(b.y0),
        x1: a.x1.min(b.x1),
        y1: a.y1.min(b.y1),
    }
}

/// The rectangle of all of a picture of `size` pixels.
fn whole(size: (u32, u32)) -> Rect {
    Rect {
        x0: 0,
        y0: 0,
        x1: i64::from(size.0),
        y1: i64::from(size.1),
    }
}

/// `rect` grown by `by` pixels each way and clipped to the picture.
fn grown(rect: Rect, by: i64, picture: (u32, u32)) -> Rect {
    common(
        Rect {
            x0: rect.x0 - by,
            y0: rect.y0 - by,
            x1: rect.x1 + by,
            y1: rect.y1 + by,
        },
        whole(picture),
    )
}

/// The place of pixel (x, y) of the picture in a plane over `rect`, where it lies within it.
fn index_in(rect: Rect, x: i64, y: i64) -> Option<usize> {
    if x < rect.x0 || y < rect.y0 || x >= rect.x1 || y >= rect.y1 {
        return None;
    }
    usize::try_from((y - rect.y0) * (rect.x1 - rect.x0) + (x - rect.x0)).ok()
}

/// The pixels of `rect` of `plane`, which holds `region` of the same picture: the default (0)
/// where `rect` reaches beyond `region`.
fn cropped<T: Copy + Default>(plane: &Plane<T>, region: Rect, rect: Rect) -> Plane<T> {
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

// --- Levels ----------------------------------------------------------------------------------

/// The pyramid level at which a hole whose bounding box is `long` pixels on its longer side is
/// filled: the least that makes that side at most [`LONGEST`] pixels of the level.
fn level_for(long: i64) -> u32 {
    let mut level = 0;
    while level < 16 && long > LONGEST << level {
        level += 1;
    }
    level
}

/// The size of the picture at pyramid level `level`: each side halved `level` times, rounded up.
fn level_size(picture: (u32, u32), level: u32) -> (u32, u32) {
    let step = 1_u32.checked_shl(level).unwrap_or(u32::MAX);
    (picture.0.div_ceil(step), picture.1.div_ceil(step))
}

/// The rectangle of level `level` whose pixels cover `rect` of the picture.
fn at_level(rect: Rect, level: u32) -> Rect {
    let reach = (1_i64 << level) - 1;
    Rect {
        x0: rect.x0 >> level,
        y0: rect.y0 >> level,
        x1: (rect.x1 + reach) >> level,
        y1: (rect.y1 + reach) >> level,
    }
}

/// The pixels of the picture that `region` of level `level` covers, within the picture.
fn under(region: Rect, level: u32, picture: (u32, u32)) -> Rect {
    common(
        Rect {
            x0: region.x0 << level,
            y0: region.y0 << level,
            x1: region.x1 << level,
            y1: region.y1 << level,
        },
        whole(picture),
    )
}

/// `mask`, of the pixels of `footprint` of the picture, taken to `region` of level `level`: a
/// pixel of the level is in the hole (255) where any pixel of the picture under it is.
fn pooled(mask: &Plane<u8>, footprint: Rect, region: Rect, level: u32) -> Plane<u8> {
    let (width, height) = size_of(region);
    let mut out = Plane::new(width, height, 0_u8);
    let stride = (mask.width as usize).max(1);
    for (y, row) in (footprint.y0..footprint.y1).zip(mask.data.chunks(stride)) {
        for (x, value) in (footprint.x0..).zip(row) {
            if *value == 0 {
                continue;
            }
            if let Some(at) = index_in(region, x >> level, y >> level) {
                out.data[at] = 255;
            }
        }
    }
    out
}

/// The pixels of `rect` of the picture made of `plane`, which holds `region` of level `level`:
/// itself at level 0, else resampled bicubically (with two pixels of the level about it, so that
/// the cubic reads no edge) to the picture's pixels.
fn upsampled(plane: &Plane<[f32; 4]>, region: Rect, level: u32, rect: Rect) -> Plane<[f32; 4]> {
    if level == 0 {
        return cropped(plane, region, rect);
    }
    let part = common(
        Rect {
            x0: (rect.x0 >> level) - 2,
            y0: (rect.y0 >> level) - 2,
            x1: ((rect.x1 - 1) >> level) + 3,
            y1: ((rect.y1 - 1) >> level) + 3,
        },
        region,
    );
    let small = cropped(plane, region, part);
    let (width, height) = size_of(part);
    let large = filter::bicubic(&small, width << level, height << level);
    let full = Rect {
        x0: part.x0 << level,
        y0: part.y0 << level,
        x1: part.x1 << level,
        y1: part.y1 << level,
    };
    cropped(&large, full, rect)
}

// --- Failures --------------------------------------------------------------------------------

/// The failure of `reason`, saying `message`.
fn failed(reason: &'static str, message: String) -> JobFailure {
    JobFailure {
        reason,
        message,
        result: None,
    }
}

/// A fault of drawing or of the pixel store, as the job's failure: its reason where it is one
/// that the page knows, else `failed`.
fn failure(fault: &Fault) -> JobFailure {
    let reason = fault
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str);
    let reason = match reason {
        Some("missing_pixels") => "missing_pixels",
        Some("pixels_format") => "pixels_format",
        Some("draw") => "draw",
        Some("missing") => "missing",
        _ => "failed",
    };
    failed(reason, fault.message.clone())
}

/// What the stack could not draw for the fill, as its failure.
fn refused(refusal: ToolRefusal) -> JobFailure {
    failed(refusal.reason, refusal.message)
}

/// The failure of a photo with nothing selected to fill.
fn nothing_selected() -> JobFailure {
    failed(
        "selection",
        "there is nothing selected of the photo to fill".to_owned(),
    )
}

/// What the pixel store could not do, as the job's failure (`pixels`).
fn pixels_failure(error: &clavilux_pixels::PixelsError) -> JobFailure {
    failed(
        "pixels",
        format!("the selection of the photo cannot be read: {error}"),
    )
}

// --- What the fill reads ---------------------------------------------------------------------

/// The current look of photo `photo` of `project`, and its place among the photo's versions.
fn current<'p>(project: &'p Project, photo: &str) -> Result<(&'p Look, usize), Fault> {
    let (found, _) = draw::photo_of(project, photo)?;
    let look = found
        .current()
        .ok_or_else(|| Fault::params(format!("photo {photo} has no current version")))?;
    Ok((look, found.version))
}

/// The size of the picture of the current version of photo `photo` (§2: of the still that it
/// starts from, as stored).
fn picture_of(library: &Library, project: &Project, photo: &str) -> Result<(u32, u32), Fault> {
    let (found, media) = draw::photo_of(project, photo)?;
    let raw = found.current().and_then(|look| look.raw.as_ref());
    Ok(library.picture(&Wanted::any(media, raw))?.still.size())
}

/// The content of the Retouch layer `target`, where it is a layer there is.
fn content_of(target: &TargetLayer) -> Option<&LayerContent> {
    target.layer.as_ref().map(|layer| &layer.content)
}

/// The rectangle of the picture that the tiles of `set` cover (all of it where the set's fill is
/// not 0), within the picture.
fn tiles_area(set: &TileSet, picture: (u32, u32)) -> Rect {
    if set.fill != 0 {
        return whole(picture);
    }
    let side = i64::from(TILE);
    let mut area: Option<Rect> = None;
    for placed in &set.tiles {
        let (column, row) = (i64::from(placed.0), i64::from(placed.1));
        let tile = Rect {
            x0: column * side,
            y0: row * side,
            x1: (column + 1) * side,
            y1: (row + 1) * side,
        };
        area = Some(area.map_or(tile, |area| Rect {
            x0: area.x0.min(tile.x0),
            y0: area.y0.min(tile.y0),
            x1: area.x1.max(tile.x1),
            y1: area.y1.max(tile.y1),
        }));
    }
    area.map_or(NOTHING, |area| common(area, whole(picture)))
}

/// What the fill reads of the project (§9.5): the photo's current version, its selection and its
/// Retouch layer, and the hole that the selection makes.
struct Planned<'p> {
    look: &'p Look,
    version: usize,
    selection: Hash,
    /// The Retouch layer as `retouch::write_patch` finds it (none of the page's choosing).
    target: TargetLayer,
    picture: (u32, u32),
    /// The bounding box of the hole.
    bounds: Rect,
    /// The hole, over `area`: the selection grown by [`GROW`] pixels, its edge soft.
    area: Rect,
    mask: Plane<u8>,
}

impl<'p> Planned<'p> {
    /// What the fill of photo `photo` of `project` reads, its selection read from `store`, its
    /// picture of `picture` pixels.
    fn of(
        project: &'p Project,
        photo: &str,
        store: &Store,
        picture: (u32, u32),
    ) -> Result<Planned<'p>, JobFailure> {
        let (look, version) = current(project, photo).map_err(|fault| failure(&fault))?;
        let selection = look
            .selection
            .as_ref()
            .ok_or_else(nothing_selected)?
            .mask
            .clone();
        let digest = Digest::parse(&selection.0).ok_or_else(nothing_selected)?;
        let set = store.set(&digest).map_err(|error| pixels_failure(&error))?;
        let tiles = tiles_area(&set, picture);
        if is_empty(tiles) {
            return Err(nothing_selected());
        }
        let area = grown(tiles, MARGIN + 2, picture);
        let read = clavilux_pixels::read_r8(store, &set, area, 0)
            .map_err(|error| pixels_failure(&error))?;
        let mask = raster::grow(&read, GROW);
        let [x, y, width, height] = raster::bounds(&mask).ok_or_else(nothing_selected)?;
        let bounds = Rect {
            x0: area.x0 + i64::from(x),
            y0: area.y0 + i64::from(y),
            x1: area.x0 + i64::from(x) + i64::from(width),
            y1: area.y0 + i64::from(y) + i64::from(height),
        };
        Ok(Planned {
            look,
            version,
            selection,
            target: retouch_layer_of(look, None),
            picture,
            bounds,
            area,
            mask,
        })
    }

    /// The hole's mask over `rect` of the picture (0 beyond what was read of it).
    // Separate distant islands at wide empty rows or columns. Limit the number
    // of regions for sparse, regularly dotted masks.
    fn regions(&self) -> Vec<Rect> {
        let mut regions = vec![self.bounds];
        let mut i = 0;
        while i < regions.len() && regions.len() < 64 {
            let bounds = regions[i];
            let (width, height) = size_of(bounds);
            if level_for(i64::from(width.max(height))) == 0 {
                i += 1;
                continue;
            }
            let mut columns = vec![false; width as usize];
            let mut rows = vec![false; height as usize];
            for (y, row) in (0..height).zip(&mut rows) {
                let Some(start) = index_in(self.area, bounds.x0, bounds.y0 + i64::from(y)) else {
                    continue;
                };
                for (x, selected) in self.mask.data[start..start + width as usize]
                    .iter()
                    .enumerate()
                {
                    if *selected != 0 {
                        columns[x] = true;
                        *row = true;
                    }
                }
            }
            let mut gap = 31;
            let mut halves = None;
            for (horizontal, occupied) in [(true, columns), (false, rows)] {
                let mut start = 0;
                for (pos, filled) in (0_i64..).zip(&occupied) {
                    if !filled {
                        continue;
                    }
                    if start > 0 && pos - start > gap {
                        gap = pos - start;
                        let (mut first, mut second) = (bounds, bounds);
                        if horizontal {
                            first.x1 = bounds.x0 + start;
                            second.x0 = bounds.x0 + pos;
                        } else {
                            first.y1 = bounds.y0 + start;
                            second.y0 = bounds.y0 + pos;
                        }
                        halves = Some([first, second]);
                    }
                    start = pos + 1;
                }
            }
            if let Some(halves) = halves {
                regions.swap_remove(i);
                for rect in halves {
                    let mask = self.mask_over(rect);
                    if let Some([x, y, width, height]) = raster::bounds(&mask) {
                        let (x0, y0) = (rect.x0 + i64::from(x), rect.y0 + i64::from(y));
                        regions.push(Rect {
                            x0,
                            y0,
                            x1: x0 + i64::from(width),
                            y1: y0 + i64::from(height),
                        });
                    }
                }
            } else {
                i += 1;
            }
        }
        regions
    }

    fn mask_over(&self, rect: Rect) -> Plane<u8> {
        cropped(&self.mask, self.area, rect)
    }
}

/// What the fill reads of the picture: about the hole at the level it is filled at, and the hole
/// there; at the picture's own size, the destination about the hole and the hole's mask.
struct Around {
    level: u32,
    /// The rectangle of the level that `plane` and `hole` hold.
    region: Rect,
    plane: Plane<[f32; 4]>,
    hole: Plane<u8>,
    /// The side of the window that exemplars are sought in, in the level's pixels.
    window: u32,
    rect: Rect,
    dest: Plane<[f32; 4]>,
    mask: Plane<u8>,
}

/// What the fill of `planned` reads, by `read` (a rectangle of the picture at a pyramid level, in
/// that level's pixels).
fn read_around(
    planned: &Planned<'_>,
    read: &mut dyn FnMut(Rect, u32) -> Result<Plane<[f32; 4]>, ToolRefusal>,
) -> Result<Around, ToolRefusal> {
    let (picture, bounds) = (planned.picture, planned.bounds);
    let long = (bounds.x1 - bounds.x0).max(bounds.y1 - bounds.y0).max(1);
    let level = level_for(long);
    // Exemplars are sought within 3 × the longer side: 1.5 × it each way, and half a patch.
    let reach = (3 * long + 1) / 2 + i64::from(PATCH);
    let region = common(
        at_level(grown(bounds, reach, picture), level),
        whole(level_size(picture, level)),
    );
    let footprint = under(region, level, picture);
    let plane = read(region, level)?;
    let hole = pooled(&planned.mask_over(footprint), footprint, region, level);
    let rect = grown(bounds, MARGIN, picture);
    let dest = if level == 0 {
        cropped(&plane, region, rect)
    } else {
        read(rect, 0)?
    };
    let long_there = (long + (1_i64 << level) - 1) >> level;
    Ok(Around {
        level,
        region,
        plane,
        hole,
        window: u32::try_from(3 * long_there).unwrap_or(u32::MAX),
        rect,
        dest,
        mask: planned.mask_over(rect),
    })
}

/// What the fill lays into the Retouch layer: the pixels of a rectangle of the picture, the top
/// left corner of it, and the mask that lays them (the hole, its edge soft).
struct Patch {
    origin: (i64, i64),
    pixels: Plane<[f32; 4]>,
    mask: Plane<u8>,
}

/// The hole of `around` filled (`filled`, at its level) resampled to the picture's pixels and
/// corrected about its seam (on `gpu`, else on the processor): what is laid, by the hole's mask.
fn corrected(around: &Around, filled: &Plane<[f32; 4]>, gpu: Option<&Arc<Gpu>>) -> Patch {
    let source = upsampled(filled, around.region, around.level, around.rect);
    Patch {
        origin: (around.rect.x0, around.rect.y0),
        pixels: retouch::seam_corrected(gpu, &around.dest, &source, &around.mask),
        mask: around.mask.clone(),
    }
}

/// Whether photo `photo` of `project` is as the fill read it: version `version` current, the
/// selection `selection`, and the Retouch layer `target` (its id and content; or still none).
fn holds(
    project: &Project,
    photo: &str,
    version: usize,
    selection: &Hash,
    target: &TargetLayer,
) -> bool {
    let Ok((look, now)) = current(project, photo) else {
        return false;
    };
    let selected = look.selection.as_ref().map(|chosen| &chosen.mask);
    let found = retouch_layer_of(look, None);
    now == version
        && selected == Some(selection)
        && found.id() == target.id()
        && content_of(&found) == content_of(target)
}

/// The outcome of the fill of photo `photo`: `patch` laid, its tiles persisted in `store`, into
/// the Retouch layer (or a new one named `name`, added as [`NEW_LAYER`]), as one change; its
/// check; and the layer it laid it into, as its result.
fn outcome(
    photo: &str,
    planned: &Planned<'_>,
    patch: &Patch,
    store: &Store,
    name: &str,
) -> Result<JobOutcome, JobFailure> {
    let RetouchWrite { layer, mut op, .. } = retouch::write_patch(
        store,
        photo,
        planned.look,
        None,
        name,
        patch.origin,
        &patch.pixels,
        &patch.mask,
        false,
        true,
    )
    .map_err(|fault| failure(&fault))?;
    let layer = layer.unwrap_or_else(|| {
        op["layer"]["id"] = json!(NEW_LAYER);
        NEW_LAYER.to_owned()
    });
    let (photo, version, selection, target) = (
        photo.to_owned(),
        planned.version,
        planned.selection.clone(),
        planned.target.clone(),
    );
    let read = planned.look.clone();
    let until = target.index + usize::from(target.layer.is_some());
    let check = Box::new(move |project: &Project| {
        holds(project, &photo, version, &selection, &target)
            && current(project, &photo).is_ok_and(|(look, _)| {
                look.media == read.media
                    && look.raw == read.raw
                    && look.lens == read.lens
                    && look.layers.get(..until) == read.layers.get(..until)
            })
    });
    Ok(JobOutcome {
        changes: vec![op],
        check,
        result: json!({ "layer": layer }),
        unrecorded: false,
    })
}

/// The hole of `around` filled by exemplars at its level, asking `cancel` before every patch;
/// none where it said so.
fn inpainted(around: &Around, cancel: &dyn Fn() -> bool) -> Option<Plane<[f32; 4]>> {
    inpaint::criminisi(&around.plane, &around.hole, PATCH, around.window, cancel)
}

/// The share of the fill done once `asked` patches of a hole of `pixels` pixels are laid.
fn fill_share(asked: u32, pixels: u32) -> f64 {
    let expected = (pixels / FILLED_EACH).max(1);
    let done = (f64::from(asked) / f64::from(expected)).min(1.0);
    FILL_SHARE + (WRITE_SHARE - FILL_SHARE) * done
}

/// The `fill` job of photo `photo` (§11): the selection filled by content into the Retouch layer.
///
/// # Errors
/// The photo has nothing selected (`selection`), its pixels cannot be read (`pixels`, `draw`),
/// the fill was cancelled (`cancelled`), or the Retouch layer cannot be written (`failed`).
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let parts = Arc::clone(&context.parts);
    (context.progress)("reading", 0.0);
    let project = parts.state.blocking_lock().snapshot();
    let picture =
        picture_of(parts.prober.library(), &project, photo).map_err(|fault| failure(&fault))?;
    let mut planned = Planned::of(&project, photo, parts.pixels.as_ref(), picture)?;
    let regions = planned.regions();
    let whole = grown(planned.bounds, MARGIN, picture);
    let (width, height) = size_of(whole);
    let mut patch = Patch {
        origin: (whole.x0, whole.y0),
        pixels: Plane::new(width, height, [0.0; 4]),
        mask: planned.mask_over(whole),
    };
    let count = f64::from(u32::try_from(regions.len()).expect("at most 64 regions"));
    for (i, bounds) in (0_u32..).zip(&regions) {
        if context.cancel.is_cancelled() {
            return Err(failed("cancelled", "the fill was cancelled".to_owned()));
        }
        planned.bounds = *bounds;
        let report_at = |share: f64| (WRITE_SHARE * f64::from(i) + share) / count;
        let around = parts
            .prober
            .with(|drawer| {
                let mut stack = StackParts {
                    store: parts.pixels.as_ref(),
                    drawer,
                    project: &project,
                    photo,
                    look: planned.look,
                };
                Ok(read_around(&planned, &mut |rect, level| {
                    sampled_in(
                        &mut stack,
                        Sample::CurrentAndBelow,
                        &planned.target,
                        rect,
                        level,
                    )
                }))
            })
            .map_err(|fault| failure(&fault))?
            .map_err(refused)?;
        (context.progress)("filling", report_at(FILL_SHARE));
        let hole = around.hole.data.iter().filter(|value| **value != 0).count();
        if hole == around.hole.data.len() {
            return Err(failed(
                "no_source",
                "No unselected pixels remain to sample. Shrink the selection.".to_owned(),
            ));
        }
        let hole = u32::try_from(hole).unwrap_or(u32::MAX);
        let filled = {
            let cancel = context.cancel.clone();
            let report = RefCell::new(&mut *context.progress);
            let asked = Cell::new(0_u32);
            let stop = || {
                let count = asked.get().saturating_add(1);
                asked.set(count);
                if count.is_multiple_of(TELL_EVERY) {
                    let mut tell = report.borrow_mut();
                    (**tell)("filling", report_at(fill_share(count, hole)));
                }
                cancel.is_cancelled()
            };
            inpainted(&around, &stop)
        };
        let Some(filled) = filled else {
            return Err(failed("cancelled", "the fill was cancelled".to_owned()));
        };
        let piece = parts
            .prober
            .with(|drawer| Ok(corrected(&around, &filled, Some(drawer.gpu()))))
            .map_err(|fault| failure(&fault))?;
        let span = piece.pixels.width as usize;
        for (y, row) in (0_i64..).zip(piece.pixels.data.chunks_exact(span)) {
            if let Some(start) = index_in(whole, piece.origin.0, piece.origin.1 + y) {
                patch.pixels.data[start..start + span].copy_from_slice(row);
            }
        }
    }
    (context.progress)("writing", WRITE_SHARE);
    let name = context
        .name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| RETOUCH_NAME.to_owned());
    outcome(photo, &planned, &patch, parts.pixels.as_ref(), &name)
}

#[cfg(test)]
mod tests {
    //! The bounds that these tests hold pixels to, guessed before they were first run:
    //!
    //! | bound | what | guessed |
    //! |---|---|---|
    //! | `FLAT` | a pixel of a flat picture filled from it, through the processor's Poisson pass | 1e-3 |

    use clavilux_model::layers::{Affine, Layer, Selection, GRADE_LAYER};
    use clavilux_model::ops::{self as model_ops, Op};
    use clavilux_model::{Media, Photo};
    use clavilux_pixels::Format;

    use super::*;

    const FLAT: f32 = 1e-3;

    const PICTURE: (u32, u32) = (64, 48);

    /// A layer `id` of `content`, with nothing else set.
    fn layer(id: &str, content: LayerContent) -> Layer {
        Layer {
            id: id.to_owned(),
            name: String::new(),
            content,
            opacity: 1.0,
            blend: clavilux_model::grade::Composite::Normal,
            visible: true,
            locked: false,
            mask: None,
        }
    }

    /// A project with a still of [`PICTURE`] pixels, its media `m9`, and a photo `p1` of it whose
    /// current version is `look`.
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

    /// A selection of the rectangle `rect` (`[x, y, width, height]`) of the picture, stored.
    fn selection_of(store: &Store, rect: [f64; 4]) -> Hash {
        let mask = raster::rect(PICTURE.0, PICTURE.1, rect);
        let base = TileSet::new(Format::R8, PICTURE.0, PICTURE.1, 1);
        let set = clavilux_pixels::write_r8(store, &base, (0, 0), &mask, true).unwrap();
        Hash(store.put_set(&set).unwrap().hex())
    }

    /// A look of `stack` with the selection `selection`.
    fn look_of(stack: Vec<Layer>, selection: &Hash) -> Look {
        Look {
            layers: stack,
            selection: Some(Selection {
                mask: selection.clone(),
            }),
            ..Look::new("v1")
        }
    }

    /// What reads the picture flat, at any level.
    fn flat() -> impl FnMut(Rect, u32) -> Result<Plane<[f32; 4]>, ToolRefusal> {
        |rect, _| {
            let (width, height) = size_of(rect);
            Ok(Plane::new(width, height, [0.25, 0.5, 0.75, 1.0]))
        }
    }

    /// The outcome of the fill of `project`'s photo `p1`, its picture read flat.
    fn filled_outcome(project: &Project, store: &Store) -> JobOutcome {
        let planned = Planned::of(project, "p1", store, PICTURE).unwrap();
        let around = read_around(&planned, &mut flat()).unwrap();
        let filled = inpainted(&around, &|| false).unwrap();
        let patch = corrected(&around, &filled, None);
        outcome("p1", &planned, &patch, store, "Retouch").unwrap()
    }

    /// `project` with the change of the fill `made` applied by the model, its new layer given an
    /// id as the engine gives one to a `$` name.
    fn applied(project: &Project, made: &JobOutcome) -> Project {
        let mut change = made.changes[0].clone();
        if change["layer"]["id"] == json!(NEW_LAYER) {
            change["layer"]["id"] = json!("");
        }
        let op: Op = serde_json::from_value(change).unwrap();
        let mut applied = project.clone();
        model_ops::apply(&mut applied, op).unwrap();
        applied
    }

    #[test]
    fn the_fill_job_is_one_step_and_refuses_stale() {
        let store = Store::in_memory();
        let selection = selection_of(&store, [20.0, 16.0, 8.0, 8.0]);
        let project = project_with(look_of(
            vec![layer(GRADE_LAYER, LayerContent::Grade)],
            &selection,
        ));
        let made = filled_outcome(&project, &store);
        assert_eq!(made.changes.len(), 1);
        assert!(!made.unrecorded);
        assert!((made.check)(&project));
        // Another selection, or a Retouch layer made since it read the photo: stale.
        let mut reselected = project.clone();
        reselected.photos[0].current_mut().unwrap().selection = Some(Selection {
            mask: Hash("12".repeat(32)),
        });
        assert!(!(made.check)(&reselected));
        assert!(!(made.check)(&applied(&project, &made)));
    }

    #[test]
    fn a_new_retouch_layer_is_added_below_a_liquify_layer() {
        let store = Store::in_memory();
        let selection = selection_of(&store, [20.0, 16.0, 8.0, 8.0]);
        let liquify = LayerContent::Liquify {
            field: Hash("cd".repeat(32)),
            freeze: None,
        };
        let project = project_with(look_of(
            vec![
                layer("y1", liquify),
                layer(GRADE_LAYER, LayerContent::Grade),
            ],
            &selection,
        ));
        let planned = Planned::of(&project, "p1", &store, PICTURE).unwrap();
        assert_eq!(planned.target.layer, None);
        assert_eq!(planned.target.index, 0);
        let made = filled_outcome(&project, &store);
        assert_eq!(made.result, json!({ "layer": NEW_LAYER }));
        let after = applied(&project, &made);
        let stack = &after.photos[0].current().unwrap().layers;
        assert!(
            matches!(stack[0].content, LayerContent::Pixel { retouch: true, .. }),
            "{stack:?}"
        );
        assert_eq!(stack[1].id, "y1");
    }

    #[test]
    fn the_fill_lays_into_the_topmost_retouch_layer_below_the_grade_layer() {
        let store = Store::in_memory();
        let selection = selection_of(&store, [20.0, 16.0, 8.0, 8.0]);
        let pixel = |retouch: bool| LayerContent::Pixel {
            pixels: Hash("ab".repeat(32)),
            transform: Affine::IDENTITY,
            retouch,
            generated: false,
        };
        let project = project_with(look_of(
            vec![
                layer("y1", pixel(true)),
                layer("y2", pixel(false)),
                layer(GRADE_LAYER, LayerContent::Grade),
                layer("y3", pixel(true)),
            ],
            &selection,
        ));
        let planned = Planned::of(&project, "p1", &store, PICTURE).unwrap();
        assert_eq!(planned.target.id(), Some("y1"));
        assert_eq!(planned.target.index, 0);
    }

    #[test]
    fn the_hole_is_the_selection_grown_by_two_pixels() {
        let store = Store::in_memory();
        let selection = selection_of(&store, [20.0, 16.0, 8.0, 8.0]);
        let project = project_with(look_of(
            vec![layer(GRADE_LAYER, LayerContent::Grade)],
            &selection,
        ));
        let planned = Planned::of(&project, "p1", &store, PICTURE).unwrap();
        assert_eq!(
            planned.bounds,
            Rect {
                x0: 18,
                y0: 14,
                x1: 30,
                y1: 26
            }
        );
    }

    #[test]
    fn a_flat_picture_is_filled_flat_and_laid_only_in_the_hole() {
        let store = Store::in_memory();
        let selection = selection_of(&store, [20.0, 16.0, 8.0, 8.0]);
        let project = project_with(look_of(
            vec![layer(GRADE_LAYER, LayerContent::Grade)],
            &selection,
        ));
        let planned = Planned::of(&project, "p1", &store, PICTURE).unwrap();
        let around = read_around(&planned, &mut flat()).unwrap();
        assert_eq!(around.level, 0);
        let filled = inpainted(&around, &|| false).unwrap();
        let patch = corrected(&around, &filled, None);
        assert_eq!(patch.mask, around.mask);
        let mut laid = 0;
        for (pixel, share) in patch.pixels.data.iter().zip(&patch.mask.data) {
            if *share > 0 {
                laid += 1;
                for (got, want) in pixel.iter().zip([0.25, 0.5, 0.75, 1.0]) {
                    assert!((got - want).abs() < FLAT, "{pixel:?}");
                }
            }
        }
        assert!(laid >= 64, "{laid}");
    }

    #[test]
    fn a_photo_with_nothing_selected_has_nothing_to_fill() {
        let store = Store::in_memory();
        let project = project_with(Look::new("v1"));
        let refused = Planned::of(&project, "p1", &store, PICTURE).err().unwrap();
        assert_eq!(refused.reason, "selection");
    }

    #[test]
    fn a_hole_longer_than_512_pixels_is_filled_at_a_smaller_level() {
        assert_eq!(level_for(512), 0);
        assert_eq!(level_for(513), 1);
        assert_eq!(level_for(2048), 2);
        assert_eq!(level_for(2049), 3);
        assert!((fill_share(0, 900) - FILL_SHARE).abs() < 1e-9);
        assert!((fill_share(1000, 900) - WRITE_SHARE).abs() < 1e-9);
    }
}
