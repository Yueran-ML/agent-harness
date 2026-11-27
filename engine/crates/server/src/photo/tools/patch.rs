//! The patch tool (photo spec §7.7 `patch`, §9.4), as Photoshop's.
//!
//! A drag lassos a region, its outline shown as marks lines while it is drawn; a drag that
//! begins inside the region moves it. In `source` mode (the default) the region is what is to be
//! repaired: while it is dragged, what lies where it is dragged to is shown inside it (pending
//! pixels of the Retouch layer), and on up those pixels are healed into it as the healing brush
//! heals (§9.2), the offset being the drag. In `destination` mode the region is good content: it
//! is shown where it is dragged to, and on up it is copied there and healed there. The result is
//! written, opaque, into the Retouch layer: one `set_layer` (or the `add_layer` of a new one,
//! below the lowest warp), one step. A drag that begins outside the region lassos a new one; Esc
//! drops it.

use std::sync::Arc;
use std::time::Instant;

use columbina_model::{Look, Project};
use columbina_pixels::{raster, Plane, Rect, Store};
use columbina_view::{Cursor, PointerKind};
use serde_json::Value;

use super::heal::{
    above, at_retouch, below, clipped, commit, cropped, current, ends, float, grown, index_in,
    is_empty, moved, name_of, nothing, offset_between, picture_of, pixels_only, pressed,
    previewed_in, refusal, size_of, union, word, xywh, Healing, Job, Shown, Stacked, Staged,
    MARGIN, PREVIEW_EVERY,
};
use super::sample::Sample;
use super::target::{retouch_layer_of, TargetLayer};
use super::{Action, Changed, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec};
use crate::photo::stack::StackParts;

/// How the region of a patch is taken (§9.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The region is repaired from where it is dragged to.
    Source,
    /// The region is copied to where it is dragged to, and healed there.
    Destination,
}

/// The least distance, in picture pixels, between two points of a lasso.
const STEP: f64 = 1.0;

/// A region lassoed, at the Retouch layer's place: its outline (and the outline as the view
/// shows it, for the marks), the rectangle of the picture it lies in, and its mask there.
#[derive(Clone, Debug)]
struct Region {
    outline: Vec<[f64; 2]>,
    shown: Vec<[f64; 2]>,
    bounds: Rect,
    mask: Plane<u8>,
}

impl Region {
    /// Whether `point` lies inside it.
    fn holds(&self, point: [f64; 2]) -> bool {
        index_in(self.bounds, below(point[0]), below(point[1]))
            .is_some_and(|at| self.mask.data.get(at).is_some_and(|value| *value > 0))
    }
}

/// The region that the lasso `outline` closes (`shown` as the view shows it), within a picture
/// of `picture` pixels: none of fewer than three points or of no area there.
fn region_of(outline: Vec<[f64; 2]>, shown: Vec<[f64; 2]>, picture: (u32, u32)) -> Option<Region> {
    if outline.len() < 3 {
        return None;
    }
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for point in &outline {
        low = [low[0].min(point[0]), low[1].min(point[1])];
        high = [high[0].max(point[0]), high[1].max(point[1])];
    }
    let bounds = clipped(
        Rect {
            x0: below(low[0]),
            y0: below(low[1]),
            x1: above(high[0]) + 1,
            y1: above(high[1]) + 1,
        },
        picture,
    );
    if is_empty(bounds) {
        return None;
    }
    let (width, height) = size_of(bounds);
    let local: Vec<[f64; 2]> = outline
        .iter()
        .map(|point| [point[0] - float(bounds.x0), point[1] - float(bounds.y0)])
        .collect();
    let mask = raster::polygon(width, height, &local);
    if mask.data.iter().all(|value| *value == 0) {
        return None;
    }
    Some(Region {
        outline,
        shown,
        bounds,
        mask,
    })
}

/// Where a region dragged by `by` is healed, and the offset of that healing (the destination
/// less the source): in `source` mode the region itself, from where it was dragged to; in
/// `destination` mode where it was dragged to, from the region.
fn planned(mode: Mode, region: &Region, by: (i64, i64)) -> (Rect, (i64, i64)) {
    match mode {
        Mode::Source => (region.bounds, (-by.0, -by.1)),
        Mode::Destination => (moved(region.bounds, by), by),
    }
}

/// The region's mask over `rect` of the picture, its bounds put at `at` (of their size): 0
/// beyond it.
fn placed_mask(region: &Region, at: Rect, rect: Rect) -> Plane<u8> {
    cropped(&region.mask, at, rect)
}

/// The drag of a region under way.
struct Drag {
    region: Region,
    /// Where it began, at the Retouch layer's place and as the view shows it; where the pointer
    /// is shown now.
    from: [f64; 2],
    from_shown: [f64; 2],
    to_shown: [f64; 2],
    /// How far it is dragged, in whole pixels.
    by: (i64, i64),
    /// The project's current look at the down, which the preview is drawn over.
    base: Look,
    version: usize,
    picture: (u32, u32),
    target: TargetLayer,
    staged: Staged,
    /// The rectangle of the picture that the last preview showed, and when.
    last: Option<Rect>,
    shown_at: Option<Instant>,
}

/// What the patch tool is doing.
enum Phase {
    Idle,
    /// A region being lassoed: its points, at the layer's place and as shown.
    Lasso {
        outline: Vec<[f64; 2]>,
        shown: Vec<[f64; 2]>,
    },
    /// A region lassoed, to be dragged.
    Ready(Region),
    Drag(Box<Drag>),
}

/// The patch tool.
struct Patching {
    mode: Mode,
    photo: String,
    chosen: Option<String>,
    name: String,
    store: Arc<Store>,
    phase: Phase,
}

impl Patching {
    /// Its options changed by those that `options` gives.
    fn set(&mut self, options: &Value) -> Result<(), ToolRefusal> {
        if let Some(mode) = word(options, "mode", &["source", "destination"])? {
            self.mode = if mode == "destination" {
                Mode::Destination
            } else {
                Mode::Source
            };
        }
        Ok(())
    }

    /// A down: inside a region lassoed, its drag begins; elsewhere, a new lasso.
    fn down(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Ready(region) if region.holds(event.at_target) => {
                self.begin(context, region, event)
            }
            Phase::Drag(drag) => {
                self.phase = Phase::Drag(drag);
                Ok(Changed::Nothing)
            }
            Phase::Idle | Phase::Lasso { .. } | Phase::Ready(_) => {
                self.phase = Phase::Lasso {
                    outline: vec![event.at_target],
                    shown: vec![event.at],
                };
                Ok(Changed::Marks)
            }
        }
    }

    /// The drag of `region` begun at `event`.
    fn begin(
        &mut self,
        context: &mut ToolContext<'_>,
        region: Region,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        let project: &Project = context.project;
        let found = current(project, &self.photo).and_then(|(look, version)| {
            picture_of(context.drawer.library(), project, &self.photo)
                .map(|picture| (look, version, picture))
        });
        let (look, version, picture) = match found {
            Ok(found) => found,
            Err(fault) => {
                self.phase = Phase::Ready(region);
                return Err(refusal(&fault));
            }
        };
        self.phase = Phase::Drag(Box::new(Drag {
            region,
            from: event.at_target,
            from_shown: event.at,
            to_shown: event.at,
            by: (0, 0),
            base: look.clone(),
            version,
            picture,
            target: retouch_layer_of(look, self.chosen.as_deref()),
            staged: Staged::default(),
            last: None,
            shown_at: None,
        }));
        Ok(Changed::Marks)
    }

    /// A move: a lasso goes on, a drag follows the pointer.
    fn moved(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        let dragged = match &mut self.phase {
            Phase::Lasso { outline, shown } => {
                let last = outline.last().copied().unwrap_or(event.at_target);
                if (event.at_target[0] - last[0]).hypot(event.at_target[1] - last[1]) >= STEP {
                    outline.push(event.at_target);
                    shown.push(event.at);
                }
                false
            }
            Phase::Drag(drag) => {
                drag.to_shown = event.at;
                let by = offset_between(drag.from, event.at_target);
                let changed = by != drag.by;
                drag.by = by;
                changed
            }
            Phase::Idle | Phase::Ready(_) => false,
        };
        if dragged {
            self.show(context, false)
        } else {
            Ok(Changed::Marks)
        }
    }

    /// The drag's preview: what is healed shown, uncorrected, where it is healed (now where
    /// `now`, else at most every [`PREVIEW_EVERY`]), drawn over the look of the down.
    fn show(&mut self, context: &mut ToolContext<'_>, now: bool) -> Result<Changed, ToolRefusal> {
        let mode = self.mode;
        let Phase::Drag(drag) = &mut self.phase else {
            return Ok(Changed::Marks);
        };
        let due = now
            || drag
                .shown_at
                .is_none_or(|shown| shown.elapsed() >= PREVIEW_EVERY);
        if !due {
            return Ok(Changed::Marks);
        }
        let (dest, offset) = planned(mode, &drag.region, drag.by);
        let rect = grown(dest, 1, drag.picture);
        if is_empty(rect) {
            return Ok(Changed::Marks);
        }
        let patch = {
            let mut parts = StackParts {
                store: context.store.as_ref(),
                drawer: &mut *context.drawer,
                project: context.project.as_ref(),
                photo: context.photo,
                look: &drag.base,
            };
            let mut pixels = Stacked {
                parts: &mut parts,
                target: &drag.target,
                sample: Sample::CurrentAndBelow,
                picture: drag.picture,
            };
            Healing::read(
                &mut pixels,
                rect,
                placed_mask(&drag.region, dest, rect),
                offset,
            )?
            .previewed()
        };
        let shown = Shown {
            photo: &self.photo,
            pending: &drag.base,
            chosen: self.chosen.as_deref(),
            name: &self.name,
        };
        let pending = previewed_in(context.store.as_ref(), &shown, &patch, &mut drag.staged)?;
        let dirty = drag.last.map_or(rect, |last| union(last, rect));
        drag.last = Some(rect);
        drag.shown_at = Some(Instant::now());
        *context.serial += 1;
        Ok(Changed::Pending {
            look: pending,
            dirty: vec![xywh(dirty)],
            tint: None,
        })
    }

    /// An up: a lasso is closed into a region; a drag is committed where it ends.
    fn up(&mut self, context: &ToolContext<'_>, event: &ToolEvent) -> Result<Changed, ToolRefusal> {
        match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Lasso {
                mut outline,
                mut shown,
            } => {
                outline.push(event.at_target);
                shown.push(event.at);
                let picture = picture_of(context.drawer.library(), context.project, &self.photo)
                    .map_err(|fault| refusal(&fault))?;
                self.phase = region_of(outline, shown, picture).map_or(Phase::Idle, Phase::Ready);
                Ok(Changed::Marks)
            }
            Phase::Drag(drag) => Ok(self.dropped(context, *drag, event.at_target)),
            other => {
                self.phase = other;
                Ok(Changed::Marks)
            }
        }
    }

    /// The commit of `drag` ended at `at` (§9.4): healed where §9.4 heals it. A drag that ended
    /// where it began (or beyond the picture) keeps its region and changes nothing: where it
    /// showed a preview, its commit has no op, so that the look it showed goes as that is done.
    fn dropped(&mut self, context: &ToolContext<'_>, drag: Drag, at: [f64; 2]) -> Changed {
        let by = offset_between(drag.from, at);
        let (dest, offset) = planned(self.mode, &drag.region, by);
        let rect = grown(dest, MARGIN, drag.picture);
        if by == (0, 0) || is_empty(rect) {
            self.phase = Phase::Ready(drag.region);
            return if drag.last.is_some() {
                Changed::Commit(nothing(drag.staged.into_all()))
            } else {
                Changed::Marks
            };
        }
        let mask = placed_mask(&drag.region, dest, rect);
        let job = Job {
            photo: self.photo.clone(),
            version: drag.version,
            chosen: self.chosen.clone(),
            name: self.name.clone(),
            sample: Sample::CurrentAndBelow,
            gpu: Arc::clone(context.drawer.gpu()),
        };
        let made = commit(
            job,
            drag.staged.into_all(),
            move |pixels| Healing::read(pixels, rect, mask, offset),
            |healing, gpu| Ok(healing.healed(gpu)),
        );
        self.phase = Phase::Ready(drag.region);
        Changed::Commit(made)
    }

    /// The region, the lasso or the drag under way dropped, and what was staged let go of.
    fn cancel(&mut self) -> Changed {
        self.release();
        Changed::Marks
    }

    /// What it does dropped, and all that it staged let go of.
    fn release(&mut self) {
        if let Phase::Drag(drag) = std::mem::replace(&mut self.phase, Phase::Idle) {
            drag.staged.release(&self.store);
        }
    }
}

/// A closed outline as a marks line: its points and the first again.
fn closed(points: &[[f64; 2]], by: [f64; 2]) -> Vec<[f64; 2]> {
    let mut line: Vec<[f64; 2]> = points
        .iter()
        .map(|point| [point[0] + by[0], point[1] + by[1]])
        .collect();
    if let Some(first) = line.first().copied() {
        line.push(first);
    }
    line
}

impl Tool for Patching {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        // The pointer at the Retouch layer's place, whether or not the page names that layer.
        let event = &ToolEvent {
            at_target: at_retouch(context, self.chosen.as_deref(), event),
            ..*event
        };
        match event.kind {
            PointerKind::Down if pressed(event) => self.down(context, event),
            PointerKind::Move => self.moved(context, event),
            PointerKind::Up | PointerKind::Cancel if ends(event) => self.up(context, event),
            PointerKind::Down | PointerKind::Up | PointerKind::Cancel | PointerKind::Wheel => {
                Ok(Changed::Marks)
            }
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
        _context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        Ok(match action {
            Action::Cancel | Action::Reset => self.cancel(),
            Action::Commit | Action::ClearSource => Changed::Nothing,
        })
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        let lines = match &self.phase {
            Phase::Idle => vec![],
            Phase::Lasso { shown, .. } => vec![shown.clone()],
            Phase::Ready(region) => vec![closed(&region.shown, [0.0, 0.0])],
            Phase::Drag(drag) => {
                let by = [
                    drag.to_shown[0] - drag.from_shown[0],
                    drag.to_shown[1] - drag.from_shown[1],
                ];
                vec![
                    closed(&drag.region.shown, [0.0, 0.0]),
                    closed(&drag.region.shown, by),
                ]
            }
        };
        ToolMarks {
            lines,
            ..ToolMarks::default()
        }
    }

    fn cursor(&self) -> Cursor {
        Cursor::Crosshair
    }
}

impl Drop for Patching {
    /// A tool unbound in a drag lets go of what it staged.
    fn drop(&mut self) {
        self.release();
    }
}

/// The patch tool of `spec` (§7.7 `patch`): in `source` mode unless set.
///
/// # Errors
/// `spec` asks for a mask, or its mode is neither `source` nor `destination`.
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    pixels_only(spec)?;
    let mut tool = Patching {
        mode: Mode::Source,
        photo: context.photo.to_owned(),
        chosen: spec.layer.clone(),
        name: name_of(spec),
        store: Arc::clone(context.store),
        phase: Phase::Idle,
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
    //! | `STRIPES` | how far apart two pixels of the stripes healed into a patch stay, of the 0.4 between them | 0.2 |

    use super::super::heal::tests::{rect, Painted};
    use super::*;

    const STRIPES: f32 = 0.2;

    /// The region of the square from (x0, y0) to (x1, y1), lassoed by its corners.
    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Region {
        let outline = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        region_of(outline.clone(), outline, (64, 64)).unwrap()
    }

    /// What a region dragged by `by` in `mode` shows before it is let go, read from `colour`.
    fn previewed(
        mode: Mode,
        region: &Region,
        by: (i64, i64),
        colour: impl Fn(f64, f64) -> [f32; 4],
    ) -> (Rect, Plane<[f32; 4]>) {
        let mut pixels = Painted {
            picture: (64, 64),
            colour,
        };
        let (dest, offset) = planned(mode, region, by);
        let rect = grown(dest, 1, (64, 64));
        let healing =
            Healing::read(&mut pixels, rect, placed_mask(region, dest, rect), offset).unwrap();
        (rect, healing.previewed().pixels)
    }

    #[test]
    fn the_patch_modes_move_content_the_right_way() {
        let region = square(10.0, 20.0, 20.0, 30.0);
        let bright = |at_x: f64| {
            move |x: f64, y: f64| {
                if (at_x..at_x + 10.0).contains(&x) && (20.0..30.0).contains(&y) {
                    [0.9, 0.9, 0.9, 1.0]
                } else {
                    [0.1, 0.1, 0.1, 1.0]
                }
            }
        };
        // Source: the region shows what lies where it is dragged to.
        let (rect, pixels) = previewed(Mode::Source, &region, (30, 0), bright(40.0));
        assert_eq!(pixels.data[index_in(rect, 15, 25).unwrap()][0], 0.9);
        // Destination: where it is dragged to shows what the region holds.
        let (rect, pixels) = previewed(Mode::Destination, &region, (30, 0), bright(10.0));
        assert_eq!(rect, grown(moved(region.bounds, (30, 0)), 1, (64, 64)));
        assert_eq!(pixels.data[index_in(rect, 45, 25).unwrap()][0], 0.9);
        assert_eq!(planned(Mode::Source, &region, (30, 4)).1, (-30, -4));
        assert_eq!(planned(Mode::Destination, &region, (30, 4)).1, (30, 4));
    }

    #[test]
    fn a_patch_heals_the_texture_of_where_it_is_dragged_to_into_its_region() {
        let region = square(8.0, 24.0, 24.0, 40.0);
        let mut pixels = Painted {
            picture: (64, 64),
            colour: |x: f64, y: f64| {
                let striped = (40.0..56.0).contains(&x) && (24.0..40.0).contains(&y);
                if striped && super::super::heal::below(x / 2.0).rem_euclid(2) == 0 {
                    [0.3, 0.3, 0.3, 1.0]
                } else if striped {
                    [0.7, 0.7, 0.7, 1.0]
                } else {
                    [0.5, 0.5, 0.5, 1.0]
                }
            },
        };
        let (dest, offset) = planned(Mode::Source, &region, (32, 0));
        let rect = grown(dest, MARGIN, (64, 64));
        let healed = Healing::read(&mut pixels, rect, placed_mask(&region, dest, rect), offset)
            .unwrap()
            .healed(None);
        let red = |x: i64| healed.pixels.data[index_in(rect, x, 32).unwrap()][0];
        for x in 14..18 {
            let apart = (red(x) - red(x + 2)).abs();
            assert!(apart > STRIPES, "{x}: {} {}", red(x), red(x + 2));
        }
    }

    #[test]
    fn a_lasso_of_fewer_than_three_points_or_of_no_area_makes_no_region() {
        assert!(region_of(vec![[1.0, 1.0], [9.0, 9.0]], vec![], (64, 64)).is_none());
        let line = vec![[1.0, 1.0], [5.0, 5.0], [9.0, 9.0]];
        assert!(region_of(line.clone(), line, (64, 64)).is_none());
        let beyond = vec![[-30.0, -30.0], [-20.0, -30.0], [-20.0, -20.0]];
        assert!(region_of(beyond.clone(), beyond, (64, 64)).is_none());
    }

    #[test]
    fn a_region_holds_the_points_inside_its_outline() {
        let region = square(10.0, 20.0, 20.0, 30.0);
        assert_eq!(region.bounds, rect(10, 20, 21, 31));
        assert!(region.holds([15.0, 25.0]));
        assert!(!region.holds([25.0, 25.0]));
        assert!(!region.holds([5.0, 5.0]));
        assert_eq!(closed(&region.shown, [1.0, 0.0]).len(), 5);
    }
}
