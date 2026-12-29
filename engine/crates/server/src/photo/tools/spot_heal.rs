//! Spot healing (photo spec §7.7 `spot_heal`, §9.3): a stroke paints the spot, and on up the spot
//! is filled from what lies about it, with no source to set.
//!
//! The stroke lays round dabs as the healing brush does (`heal`); their union is the hole M,
//! shown while it is drawn as a dark tint (the pending look's `tint`, an `r8` set staged in the
//! store). On up, off the monitor's thread:
//!
//! - `content_aware` (the default): the hole is filled by exemplars after Criminisi (patches of
//!   9 × 9, sought within a window of 3 × the longer side of the hole's bounding box, by priority
//!   of confidence times the data term: `clavilux_retouch::inpaint::criminisi`) from the
//!   picture about it, sampled "current and below" (§9.1); where the hole's bounding box is longer
//!   than [`LONGEST`] pixels it is filled at the pyramid level that makes it so, read there by the
//!   stack, and resampled bicubically to the picture's pixels. Then the Laplace correction about
//!   its edge, as healing makes it (§9.2).
//! - `proximity`: the offset of a ring of 1.5 to 3 times the hole's radius whose band about the
//!   hole fits best (`clavilux_retouch::heal::proximity_offset`), then healed from there as the
//!   healing brush heals.
//!
//! The result is laid into the Retouch layer by the hole's soft edge: one `set_layer` (or the
//! `add_layer` of a new one, below the lowest warp), one step.

use std::f64::consts::PI;
use std::sync::Arc;
use std::time::Instant;

use clavilux_compose::Gpu;
use clavilux_model::layers::Hash;
use clavilux_model::{Look, Project};
use clavilux_pixels::{Format, Plane, Rect, Store, TileSet};
use clavilux_retouch::{filter, inpaint};
use clavilux_view::{Cursor, PointerKind};
use serde_json::Value;

use super::heal::{
    above, at_retouch, clipped, commit, common, cropped, current, ends, grown, index_in, name_of,
    number, picture_of, pixels_only, pixels_refusal, pressed, provisional, refusal, size_of, union,
    word, xywh, Coverage, Dab, Dabs, Healing, Job, Lay, Patch, Pixels, Staged, MARGIN,
    PREVIEW_EVERY, SIZES,
};
use super::sample::Sample;
use super::{Action, Changed, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec};
use crate::photo::pending::Tint;

/// The size and the hardness of the brush unless set (§7.7).
const SIZE: f64 = 30.0;
const HARDNESS: f64 = 0.5;

/// The longest side, in pixels, of a hole that is filled by content at the picture's own size
/// (§9.3): a longer one is filled at the pyramid level that makes it at most this.
const LONGEST: i64 = 384;

/// The side of the patches of Criminisi's filling (§9.3).
const PATCH: u32 = 9;

/// How far the proximity match reaches about the hole: the outer radius of its ring of offsets,
/// in the hole's radius, and the widest band about the hole that it compares, in pixels.
const RING_MOST: f64 = 3.0;
const BAND_MOST: f64 = 8.0;

/// What a stroke shows while it is drawn: a dark tint over what it covers.
const TINT: [f32; 3] = [0.1, 0.1, 0.1];
const TINT_ALPHA: f32 = 0.5;

/// How a spot is filled (§7.7's `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filling {
    ContentAware,
    Proximity,
}

/// The pyramid level at which a hole whose bounding box is `long` pixels on its longer side is
/// filled: the least that makes that side at most `longest` pixels of the level.
#[must_use]
fn level_for(long: i64, longest: i64) -> u32 {
    let mut level = 0;
    while level < 16 && long > longest << level {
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
    clipped(
        Rect {
            x0: region.x0 << level,
            y0: region.y0 << level,
            x1: region.x1 << level,
            y1: region.y1 << level,
        },
        picture,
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

/// What filling a hole by content reads (§9.3): the picture about the hole at the level it is
/// filled at and the hole there; and, at the picture's own size, the destination about the hole
/// with the hole's mask.
struct Around {
    level: u32,
    /// The rectangle of the level that `plane` and `hole` hold.
    region: Rect,
    plane: Plane<[f32; 4]>,
    hole: Plane<u8>,
    /// The side of the window that exemplars are sought in, in the level's pixels.
    window: u32,
    /// The rectangle of the picture about the hole, the destination there and the hole's mask.
    rect: Rect,
    dest: Plane<[f32; 4]>,
    mask: Plane<u8>,
}

/// What filling the hole of bounding box `bounds` (whose mask over a rectangle of the picture
/// `mask_of` gives) reads, filled at a level whose pixels make that box at most `longest` on its
/// longer side.
///
/// # Errors
/// The pixels cannot be drawn or read.
fn around(
    pixels: &mut dyn Pixels,
    mask_of: &dyn Fn(Rect) -> Plane<u8>,
    bounds: Rect,
    longest: i64,
) -> Result<Around, ToolRefusal> {
    let picture = pixels.picture();
    let long = (bounds.x1 - bounds.x0).max(bounds.y1 - bounds.y0).max(1);
    let level = level_for(long, longest);
    // The window about the patch being filled is 3 × the longer side: 1.5 × it each way, and
    // half a patch.
    let reach = (3 * long + 1) / 2 + i64::from(PATCH);
    let level_picture = level_size(picture, level);
    let region = clipped(
        at_level(grown(bounds, reach, picture), level),
        level_picture,
    );
    let footprint = under(region, level, picture);
    let plane = pixels.level(region, level)?;
    let hole = pooled(&mask_of(footprint), footprint, region, level);
    let rect = grown(bounds, MARGIN, picture);
    let dest = if level == 0 {
        cropped(&plane, region, rect)
    } else {
        pixels.at(rect)?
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
        mask: mask_of(rect),
    })
}

/// The hole of `around` filled by exemplars at its level, resampled to the picture's pixels
/// about the hole, and corrected about its edge (on `gpu`, else on the processor): what is
/// written. None where `cancel` said so.
#[must_use]
fn filled(around: Around, cancel: &dyn Fn() -> bool, gpu: Option<&Arc<Gpu>>) -> Option<Patch> {
    let plane = inpaint::criminisi(&around.plane, &around.hole, PATCH, around.window, cancel)?;
    let source = upsampled(&plane, around.region, around.level, around.rect);
    let healing = Healing {
        rect: around.rect,
        dest: around.dest,
        source,
        mask: around.mask,
    };
    Some(healing.healed(gpu))
}

/// What proximity spot healing reads (§9.3): the picture about the hole as far as its ring of
/// offsets and the band it compares reach, the hole's mask there, and the rectangle about the
/// hole that is written.
struct Near {
    region: Rect,
    plane: Plane<[f32; 4]>,
    mask: Plane<u8>,
    rect: Rect,
}

/// The pixels and the mask that proximity spot healing compares, of the hole that `coverage`
/// holds within `bounds`.
fn near(pixels: &mut dyn Pixels, coverage: &Coverage, bounds: Rect) -> Result<Near, ToolRefusal> {
    let picture = pixels.picture();
    let area = coverage
        .mask(bounds)
        .data
        .iter()
        .filter(|value| **value != 0)
        .count();
    let radius = (f64::from(u32::try_from(area).unwrap_or(u32::MAX)) / PI).sqrt();
    let reach = above(RING_MOST * radius + BAND_MOST) + MARGIN + 1;
    let region = grown(bounds, reach, picture);
    let plane = pixels.at(region)?;
    Ok(Near {
        region,
        plane,
        mask: coverage.mask(region),
        rect: grown(bounds, MARGIN, picture),
    })
}

impl Near {
    /// The hole healed from the offset of the ring that fits best: what is written.
    fn healed(self, gpu: Option<&Arc<Gpu>>) -> Result<Patch, ToolRefusal> {
        let offset = clavilux_retouch::heal::proximity_offset(&self.plane, &self.mask);
        if offset == (0, 0) {
            return Err(ToolRefusal {
                reason: "no_source",
                message: "No matching source fits around this spot. Try a smaller spot.".to_owned(),
            });
        }
        let local = [
            self.rect.x0 - self.region.x0,
            self.rect.y0 - self.region.y0,
            self.rect.x1 - self.region.x0,
            self.rect.y1 - self.region.y0,
        ];
        let healing = Healing {
            rect: self.rect,
            dest: cropped(&self.plane, self.region, self.rect),
            source: clavilux_retouch::heal::shifted(&self.plane, offset, local),
            mask: cropped(&self.mask, self.region, self.rect),
        };
        Ok(healing.healed(gpu))
    }
}

/// A stroke of spot healing under way.
struct Spot {
    version: usize,
    picture: (u32, u32),
    dabs: Dabs,
    coverage: Coverage,
    /// The project's current look at the down, which the tint is shown over.
    base: Look,
    /// The tint as it is shown, and what it stages.
    tint: Arc<TileSet>,
    staged: Staged,
    /// What it covered that is not shown yet, and when it was shown last.
    unshown: Option<Rect>,
    shown_at: Option<Instant>,
}

impl Spot {
    /// The dabs that the stroke lays as it goes on to `point`, laid into the hole.
    fn go(&mut self, point: [f64; 2], hardness: f64) {
        for dab in self.dabs.to(point) {
            self.lay(dab, hardness);
        }
    }

    /// `dab` laid into the hole.
    fn lay(&mut self, dab: Dab, hardness: f64) {
        if let Some(rect) = self.coverage.lay(dab, hardness, Lay::Union, self.picture) {
            self.unshown = Some(self.unshown.map_or(rect, |unshown| union(unshown, rect)));
        }
    }
}

/// The spot healing brush.
struct Spotting {
    size: f64,
    hardness: f64,
    filling: Filling,
    photo: String,
    chosen: Option<String>,
    name: String,
    store: Arc<Store>,
    stroke: Option<Spot>,
    cancelling: clavilux_infer::Cancel,
    /// Where the pointer is shown, for its ring.
    pointer: Option<[f64; 2]>,
}

impl Spotting {
    /// Its options changed by those that `options` gives, every one read before any is changed.
    fn set(&mut self, options: &Value) -> Result<(), ToolRefusal> {
        let size = number(options, "size", SIZES.0, SIZES.1)?;
        let hardness = number(options, "hardness", 0.0, 1.0)?;
        let filling = word(options, "kind", &["content_aware", "proximity"])?;
        self.size = size.unwrap_or(self.size);
        self.hardness = hardness.unwrap_or(self.hardness);
        if let Some(filling) = filling {
            self.filling = if filling == "proximity" {
                Filling::Proximity
            } else {
                Filling::ContentAware
            };
        }
        Ok(())
    }

    /// A down: a stroke begins at `at`.
    fn down(
        &mut self,
        context: &mut ToolContext<'_>,
        at: [f64; 2],
    ) -> Result<Changed, ToolRefusal> {
        if self.stroke.is_some() {
            return Ok(Changed::Nothing);
        }
        let project: &Project = context.project;
        let (look, version) = current(project, &self.photo).map_err(|fault| refusal(&fault))?;
        let picture = picture_of(context.drawer.library(), project, &self.photo)
            .map_err(|fault| refusal(&fault))?;
        let mut spot = Spot {
            version,
            picture,
            dabs: Dabs::new(self.size),
            coverage: Coverage::default(),
            base: look.clone(),
            tint: Arc::new(TileSet::new(Format::R8, picture.0, picture.1, 1)),
            staged: Staged::default(),
            unshown: None,
            shown_at: None,
        };
        spot.go(at, self.hardness);
        self.stroke = Some(spot);
        self.show(context.serial, true)
    }

    /// A move: the stroke goes on to `at`.
    fn moved(
        &mut self,
        context: &mut ToolContext<'_>,
        at: [f64; 2],
    ) -> Result<Changed, ToolRefusal> {
        let hardness = self.hardness;
        let Some(spot) = self.stroke.as_mut() else {
            return Ok(Changed::Marks);
        };
        spot.go(at, hardness);
        self.show(context.serial, false)
    }

    /// The tint of the stroke drawn where it covered what is not shown yet: now where `now`,
    /// else at most every [`PREVIEW_EVERY`].
    fn show(&mut self, serial: &mut u64, now: bool) -> Result<Changed, ToolRefusal> {
        let store: &Store = &self.store;
        let Some(spot) = self.stroke.as_mut() else {
            return Ok(Changed::Marks);
        };
        let due = now
            || spot
                .shown_at
                .is_none_or(|shown| shown.elapsed() >= PREVIEW_EVERY);
        let Some(rect) = spot.unshown.filter(|_| due) else {
            return Ok(Changed::Marks);
        };
        let tint = clavilux_pixels::write_r8(
            store,
            &spot.tint,
            (rect.x0, rect.y0),
            &spot.coverage.mask(rect),
            false,
        )
        .map_err(|error| pixels_refusal(&error))?;
        let digest = store.stage_set(tint);
        spot.tint = store.set(&digest).map_err(|error| pixels_refusal(&error))?;
        let mask = Hash(digest.hex());
        spot.staged.update(store, provisional(store, &mask));
        spot.unshown = None;
        spot.shown_at = Some(Instant::now());
        *serial += 1;
        Ok(Changed::Pending {
            look: spot.base.clone(),
            dirty: vec![xywh(rect)],
            tint: Some(Tint {
                mask,
                colour: TINT,
                alpha: TINT_ALPHA,
            }),
        })
    }

    /// An up: the stroke ends at `at` and is committed.
    fn up(&mut self, context: &ToolContext<'_>, at: [f64; 2]) -> Changed {
        let hardness = self.hardness;
        let Some(mut spot) = self.stroke.take() else {
            return Changed::Marks;
        };
        spot.go(at, hardness);
        self.committed(context, spot)
    }

    /// The commit of `spot`: filled by content or by proximity, then written (§9.3).
    fn committed(&mut self, context: &ToolContext<'_>, spot: Spot) -> Changed {
        let Some(bounds) = spot.coverage.bounds() else {
            spot.staged.release(&self.store);
            return Changed::Marks;
        };
        let job = Job {
            photo: self.photo.clone(),
            version: spot.version,
            chosen: self.chosen.clone(),
            name: self.name.clone(),
            sample: Sample::CurrentAndBelow,
            gpu: Arc::clone(context.drawer.gpu()),
        };
        let staged = spot.staged.into_all();
        let coverage = spot.coverage;
        self.cancelling = clavilux_infer::Cancel::new();
        let cancelling = self.cancelling.clone();
        let made = match self.filling {
            Filling::ContentAware => commit(
                job,
                staged,
                move |pixels| around(pixels, &|rect| coverage.mask(rect), bounds, LONGEST),
                move |read, gpu| {
                    filled(read, &|| cancelling.is_cancelled(), gpu).ok_or_else(cancelled)
                },
            ),
            Filling::Proximity => commit(
                job,
                staged,
                move |pixels| near(pixels, &coverage, bounds),
                Near::healed,
            ),
        };
        Changed::Commit(made)
    }

    /// The stroke under way dropped and what it staged let go of (§7.6 step 4).
    fn cancel(&mut self) -> Changed {
        self.cancelling.cancel();
        if let Some(spot) = self.stroke.take() {
            spot.staged.release(&self.store);
        }
        Changed::Marks
    }
}

/// The refusal of a fill that was cancelled.
fn cancelled() -> ToolRefusal {
    ToolRefusal {
        reason: "cancelled",
        message: "the spot was not filled".to_owned(),
    }
}

impl Tool for Spotting {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        self.pointer = Some(event.at);
        let at = at_retouch(context, self.chosen.as_deref(), event);
        match event.kind {
            PointerKind::Down if pressed(event) => self.down(context, at),
            PointerKind::Move => self.moved(context, at),
            PointerKind::Up | PointerKind::Cancel if ends(event) => Ok(self.up(context, at)),
            PointerKind::Down
            | PointerKind::Up
            | PointerKind::Cancel
            | PointerKind::Wheel
            | PointerKind::Leave
            | PointerKind::Discard => Ok(Changed::Marks),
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
            Action::Cancel | Action::Reset => self.cancel(),
            Action::Commit => {
                if let Some(spot) = self.stroke.take() {
                    self.committed(context, spot)
                } else {
                    Changed::Nothing
                }
            }
            Action::ClearSource => Changed::Nothing,
        })
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        let radius = 0.5 * self.size;
        let mut marks = ToolMarks::default();
        if let Some(at) = self.pointer {
            marks.rings.push((at, radius));
            if self.hardness > 0.0 && self.hardness < 1.0 {
                marks.rings.push((at, self.hardness * radius));
            }
        }
        marks
    }

    fn cursor(&self) -> Cursor {
        Cursor::None
    }
}

impl Drop for Spotting {
    /// A tool unbound in a stroke lets go of what the stroke staged.
    fn drop(&mut self) {
        if let Some(spot) = self.stroke.take() {
            spot.staged.release(&self.store);
        }
    }
}

/// The spot healing brush of `spec` (§7.7 `spot_heal`).
///
/// # Errors
/// `spec` asks for a mask, or an option is not what it may be.
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    pixels_only(spec)?;
    let mut tool = Spotting {
        size: SIZE,
        hardness: HARDNESS,
        filling: Filling::ContentAware,
        photo: context.photo.to_owned(),
        chosen: spec.layer.clone(),
        name: name_of(spec),
        store: Arc::clone(context.store),
        stroke: None,
        cancelling: clavilux_infer::Cancel::new(),
        pointer: None,
    };
    tool.set(&spec.options)?;
    Ok(Box::new(tool))
}

#[cfg(test)]
mod tests {
    //! The bounds that these tests hold pixels to, guessed before they were first run:
    //!
    //! | bound | what | guessed |
    //! |---|---|---|
    //! | `SEAM` | a filled pixel from what it should be, through the processor's Poisson pass | 1e-3 |
    //! | `CONTINUED` | the share of the pixels filled by content that continue the stripes as they were | 0.9 |
    //! | `RAMP` | a pixel resampled from a level from the ramp it lies on | 1e-4 |

    use super::super::heal::tests::{rect, Painted};
    use super::super::heal::{below, float, single};
    use super::*;

    const SEAM: f32 = 1e-3;
    const CONTINUED: f64 = 0.9;
    const RAMP: f32 = 1e-4;

    /// Upright stripes two pixels wide, of a dark and a light grey.
    fn stripes(x: f64) -> [f32; 4] {
        if below(x / 2.0).rem_euclid(2) == 0 {
            [0.2, 0.2, 0.2, 1.0]
        } else {
            [0.8, 0.8, 0.8, 1.0]
        }
    }

    #[test]
    fn spot_healing_a_small_hole_fills_it_with_the_texture_about_it() {
        let picture = (64, 64);
        let mut pixels = Painted {
            picture,
            colour: |x: f64, y: f64| {
                if (x - 32.0).hypot(y - 32.0) < 3.0 {
                    [0.0, 0.0, 0.0, 1.0]
                } else {
                    stripes(x)
                }
            },
        };
        let mut coverage = Coverage::default();
        coverage.lay(
            Dab {
                centre: [32.0, 32.0],
                radius: 5.0,
            },
            1.0,
            Lay::Union,
            picture,
        );
        let bounds = coverage.bounds().unwrap();
        let hole = around(&mut pixels, &|rect| coverage.mask(rect), bounds, LONGEST).unwrap();
        assert_eq!(hole.level, 0);
        let written = hole.rect;
        let patch = filled(hole, &|| false, None).unwrap();
        let (mut filled_pixels, mut continued) = (0_u32, 0_u32);
        for y in written.y0..written.y1 {
            for x in written.x0..written.x1 {
                let at = index_in(written, x, y).unwrap();
                if patch.mask.data[at] == 0 {
                    continue;
                }
                filled_pixels += 1;
                let red = patch.pixels.data[at][0];
                let shade = (red - 0.2).abs() < SEAM || (red - 0.8).abs() < SEAM;
                assert!(shade, "({x}, {y}): {red}");
                if (red - stripes(float(x) + 0.5)[0]).abs() < SEAM {
                    continued += 1;
                }
            }
        }
        assert!(filled_pixels > 50, "{filled_pixels}");
        let share = f64::from(continued) / f64::from(filled_pixels);
        assert!(share >= CONTINUED, "{continued} of {filled_pixels}");
    }

    #[test]
    fn proximity_spot_healing_takes_the_texture_of_a_ring_about_the_hole() {
        let picture = (96, 96);
        let clean = |x: f64, y: f64| [single(0.3 + 0.002 * x), single(0.4 + 0.001 * y), 0.5, 1.0];
        let mut pixels = Painted {
            picture,
            colour: move |x: f64, y: f64| {
                if (x - 48.0).hypot(y - 48.0) < 3.0 {
                    [0.9, 0.0, 0.0, 1.0]
                } else {
                    clean(x, y)
                }
            },
        };
        let mut coverage = Coverage::default();
        coverage.lay(
            Dab {
                centre: [48.0, 48.0],
                radius: 6.0,
            },
            1.0,
            Lay::Union,
            picture,
        );
        let bounds = coverage.bounds().unwrap();
        let read = near(&mut pixels, &coverage, bounds).unwrap();
        let written = read.rect;
        let patch = read.healed(None).unwrap();
        for y in written.y0..written.y1 {
            for x in written.x0..written.x1 {
                let at = index_in(written, x, y).unwrap();
                if patch.mask.data[at] == 0 {
                    continue;
                }
                let want = clean(float(x) + 0.5, float(y) + 0.5);
                for (channel, wanted) in want.into_iter().enumerate() {
                    let off = (patch.pixels.data[at][channel] - wanted).abs();
                    assert!(off < SEAM, "({x}, {y}) channel {channel}: {off}");
                }
            }
        }
    }

    #[test]
    fn a_hole_is_filled_at_the_level_that_makes_its_longer_side_at_most_384_pixels() {
        assert_eq!(level_for(1, LONGEST), 0);
        assert_eq!(level_for(384, LONGEST), 0);
        assert_eq!(level_for(385, LONGEST), 1);
        assert_eq!(level_for(768, LONGEST), 1);
        assert_eq!(level_for(1000, LONGEST), 2);
    }

    #[test]
    fn a_hole_is_taken_to_its_level_wherever_a_pixel_of_it_lies_under_a_pixel_of_the_level() {
        let mut mask = Plane::new(8, 4, 0_u8);
        mask.data[8 + 5] = 255;
        let pooled_mask = pooled(&mask, rect(0, 0, 8, 4), rect(0, 0, 4, 2), 1);
        assert_eq!(pooled_mask.data, vec![0, 0, 255, 0, 0, 0, 0, 0]);
        assert_eq!(at_level(rect(3, 3, 9, 9), 1), rect(1, 1, 5, 5));
        assert_eq!(level_size((9, 4), 1), (5, 2));
    }

    #[test]
    fn a_level_filled_is_resampled_back_to_the_pixels_of_the_picture_in_place() {
        let region = rect(0, 0, 16, 4);
        let (width, height) = size_of(region);
        let mut plane = Plane::new(width, height, [0.0_f32; 4]);
        for (at, pixel) in plane.data.iter_mut().enumerate() {
            let column = u32::try_from(at % 16).unwrap();
            *pixel = [(single(f64::from(column)) + 0.5) * 2.0, 0.25, 0.5, 1.0];
        }
        let wanted = rect(8, 2, 20, 6);
        let large = upsampled(&plane, region, 1, wanted);
        assert_eq!(size_of(wanted), (large.width, large.height));
        for y in wanted.y0..wanted.y1 {
            for x in wanted.x0..wanted.x1 {
                let pixel = large.data[index_in(wanted, x, y).unwrap()];
                let off = (pixel[0] - (single(float(x)) + 0.5)).abs();
                assert!(off < RAMP, "({x}, {y}): {pixel:?}");
                assert!((pixel[1] - 0.25).abs() < RAMP, "{pixel:?}");
            }
        }
    }
}
