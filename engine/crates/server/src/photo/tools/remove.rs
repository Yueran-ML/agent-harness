//! The `remove` tool (photo plan P20; spec §7.7 and D24): AI remove by a brush. A stroke paints
//! the hole, shown over the photo in a red tint while it is painted (the pending look's `tint`,
//! §6.8); on up the hole is stored and the `remove` job is started with it (`Changed::Job`), which
//! fills it by `MI-GAN` into the Retouch layer (`jobs/remove.rs`). A click without a drag starts the
//! job with its point instead, in pixels of the photo, and the job removes the object under it,
//! which `EfficientSAM` finds: the tool runs no model on the monitor's thread.
//!
//! The brush is round and hard, of `size` picture pixels across (40 unless set, 1 to 5000), its
//! dabs a quarter of its size apart along the pointer's path. The hole is of the picture's size, in
//! picture pixels at the place of the Retouch layer (`ToolEvent::at_target`), kept by tiles while
//! it is painted and staged in the pixel store for the tint at most every 16 ms; every digest that a
//! stroke staged is let go when it ends, the hole that the job is given stored first, so that the
//! job names a set on disk.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "places of pixels counted in floats, floored and held to the picture first"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use clavilux_model::layers::{self, Hash};
use clavilux_model::Look;
use clavilux_pixels::{write_r8, Digest, Format, PixelsError, Plane, Store, TileSet, TILE};
use clavilux_view::{Button, Cursor, PointerKind};
use serde_json::{json, Value};

use super::{Action, Changed, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec};
use crate::photo::pending::Tint;

/// The size of the brush where none is given, in picture pixels across.
pub const SIZE: f64 = 40.0;

/// The sizes that the brush may be.
const SIZES: (f64, f64) = (1.0, 5000.0);

/// How far apart the dabs of a stroke are, as a share of the brush's size, and at least.
const SPACING: f64 = 0.25;
const LEAST_SPACING: f64 = 0.5;

/// How far the pointer moves while pressed, in pixels of the view, before the press is a drag and
/// not a click.
const DRAG: f64 = 3.0;

/// The colour that the hole is shown in, and how strongly (as Photoshop's quick mask shows one).
const TINT: [f32; 3] = [1.0, 0.0, 0.0];
const TINT_ALPHA: f32 = 0.5;

/// How often at most the tint is shown again while a stroke is painted.
const EVERY: Duration = Duration::from_millis(16);

/// The remove tool of `spec` (its option `size`).
///
/// # Errors
/// A size that is not a number from 1 to 5000 (`options`).
pub fn make(spec: &ToolSpec, _context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    let size = size_of(&spec.options, SIZE)?;
    let mut tool = Remover::new(size, spec.name.clone());
    tool.chosen.clone_from(&spec.layer);
    Ok(Box::new(tool))
}

/// The size of the brush that `options` give, else `current`.
///
/// # Errors
/// A size that is not a number from 1 to 5000 (`options`).
fn size_of(options: &Value, current: f64) -> Result<f64, ToolRefusal> {
    match options.get("size") {
        None | Some(Value::Null) => Ok(current),
        Some(size) => size
            .as_f64()
            .filter(|size| (SIZES.0..=SIZES.1).contains(size))
            .ok_or_else(|| ToolRefusal {
                reason: "options",
                message: format!(
                    "the size of the remove tool is {} to {} pixels",
                    SIZES.0, SIZES.1
                ),
            }),
    }
}

/// The picture's size (§2): the stored size of what the framing frames, less the rows that the
/// legs add where they are shown (§6.7: the grown picture is taller at the bottom of its upright
/// picture, which is a column of the stored one where the media turns it a quarter).
fn picture_of(context: &ToolContext<'_>) -> (u32, u32) {
    let (width, height) = context.framing.stored;
    if context.legs.is_none() {
        return (width, height);
    }
    let grow = layers::growth(context.look);
    if context.framing.upright.swaps() {
        (width.saturating_sub(grow).max(1), height)
    } else {
        (width, height.saturating_sub(grow).max(1))
    }
}

/// The tool: its brush, the name of a Retouch layer that the job makes, where the pointer is (for
/// the ring), and the stroke under way.
struct Remover {
    size: f64,
    name: Option<String>,
    chosen: Option<String>,
    at: Option<[f64; 2]>,
    stroke: Option<Stroke>,
}

/// A stroke under way: where it went down, and the hole once it is a drag.
struct Stroke {
    /// The point of the photo (output pixels) where it went down: what a click removes the object
    /// under.
    output: [f64; 2],
    /// The point of the picture at the Retouch layer's place where it went down.
    down: [f64; 2],
    /// The hole painted, once the pointer has moved far enough for a drag.
    painted: Option<Painted>,
}

impl Remover {
    fn new(size: f64, name: Option<String>) -> Remover {
        Remover {
            size,
            name,
            chosen: None,
            at: None,
            stroke: None,
        }
    }

    /// What `event` does, of a picture of `picture` pixels whose look is `look`, the view showing
    /// `device` of its pixels to a pixel of the picture: a press begins a stroke, a drag paints
    /// the hole and shows it, a release starts the job; another button, the wheel or a move with
    /// no stroke only moves the ring.
    ///
    /// # Errors
    /// The hole cannot be staged or stored (`pixels`).
    fn event(
        &mut self,
        store: &Store,
        look: &Look,
        picture: (u32, u32),
        device: f64,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        self.at = Some(event.at);
        let other = event.button.is_some_and(|button| button != Button::Left);
        match event.kind {
            PointerKind::Down if !other => {
                self.release(store);
                self.stroke = Some(Stroke {
                    output: event.output,
                    down: event.at_target,
                    painted: None,
                });
                Ok(Changed::Marks)
            }
            PointerKind::Move => self.moved(store, look, picture, device, event.at_target),
            PointerKind::Up | PointerKind::Cancel if !other => self.up(store, event.at_target),
            _ => Ok(Changed::Marks),
        }
    }

    /// The pointer of a stroke moved to `to`: once it is a drag, the brush painted along to it and,
    /// where it is due, the hole shown.
    fn moved(
        &mut self,
        store: &Store,
        look: &Look,
        picture: (u32, u32),
        device: f64,
        to: [f64; 2],
    ) -> Result<Changed, ToolRefusal> {
        let size = self.size;
        let Some(stroke) = self.stroke.as_mut() else {
            return Ok(Changed::Marks);
        };
        if stroke.painted.is_none() && distance(stroke.down, to) * device < DRAG {
            return Ok(Changed::Marks);
        }
        let down = stroke.down;
        let painted = stroke
            .painted
            .get_or_insert_with(|| Painted::started(picture, down, size));
        painted.along(to, size);
        if !painted.due() || painted.is_blank() {
            return Ok(Changed::Marks);
        }
        let mask = painted.staged(store).map_err(|error| refused(&error))?;
        Ok(Changed::Pending {
            look: look.clone(),
            dirty: painted.dirty(),
            tint: Some(Tint {
                mask: Hash(mask.hex()),
                colour: TINT,
                alpha: TINT_ALPHA,
            }),
        })
    }

    /// The stroke released at `to`: a click starts the job on the point where it went down; a drag
    /// stores its hole and starts the job with it, or, where it painted nothing of the picture,
    /// starts none.
    fn up(&mut self, store: &Store, to: [f64; 2]) -> Result<Changed, ToolRefusal> {
        let Some(stroke) = self.stroke.take() else {
            return Ok(Changed::Marks);
        };
        let Some(mut painted) = stroke.painted else {
            return Ok(self.job(json!({ "point": stroke.output })));
        };
        painted.along(to, self.size);
        let stored = painted.stored(store);
        painted.release(store);
        match stored.map_err(|error| refused(&error))? {
            Some(mask) => Ok(self.job(json!({ "mask": mask.hex() }))),
            None => Ok(Changed::Marks),
        }
    }

    /// The `remove` job of `params`, for the binder (§7.9b).
    fn job(&self, params: Value) -> Changed {
        Changed::Job {
            kind: "remove".to_owned(),
            params,
            name: self.name.clone(),
        }
    }

    /// The stroke under way let go, with everything that it staged.
    fn release(&mut self, store: &Store) {
        if let Some(painted) = self.stroke.take().and_then(|stroke| stroke.painted) {
            painted.release(store);
        }
    }

    /// The ring of the brush where the pointer is.
    fn rings(&self) -> ToolMarks {
        ToolMarks {
            rings: self
                .at
                .map(|at| (at, self.size / 2.0))
                .into_iter()
                .collect(),
            ..ToolMarks::default()
        }
    }
}

impl Tool for Remover {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        let (width, height) = context.framing.output;
        if event.kind == PointerKind::Down
            && (!(0.0..f64::from(width)).contains(&event.output[0])
                || !(0.0..f64::from(height)).contains(&event.output[1]))
        {
            self.release(context.store);
            return Ok(Changed::Marks);
        }
        let picture = picture_of(context);
        let mapped = ToolEvent {
            at_target: super::heal::at_retouch(context, self.chosen.as_deref(), event),
            ..*event
        };
        self.event(
            context.store,
            context.look,
            picture,
            context.device_per_picture,
            &mapped,
        )
    }

    fn options(
        &mut self,
        _context: &mut ToolContext<'_>,
        options: &Value,
    ) -> Result<Changed, ToolRefusal> {
        self.size = size_of(options, self.size)?;
        Ok(Changed::Marks)
    }

    fn action(
        &mut self,
        context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        if action == Action::Cancel {
            self.release(context.store);
        }
        Ok(Changed::Nothing)
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        self.rings()
    }

    fn cursor(&self) -> Cursor {
        Cursor::None
    }
}

/// The hole of a stroke: tiles of the picture painted 255 where a dab of the brush touched, the set
/// that shows it as it was last staged for the tint, and every digest that it staged, which is let
/// go when the stroke ends.
struct Painted {
    /// The picture's size.
    picture: (u32, u32),
    /// Its tiles painted, by column and row, each of the part of the picture that it covers.
    tiles: BTreeMap<(u32, u32), Plane<u8>>,
    /// Those changed since the set was last staged.
    changed: BTreeSet<(u32, u32)>,
    /// Where the last dab is (picture pixels).
    last: [f64; 2],
    /// The pixels painted since the hole was last shown: x0, y0, x1, y1, the ends left out.
    dirty: Option<[f64; 4]>,
    /// The set of the hole as it was last staged.
    set: TileSet,
    /// The digest that it was last staged under, and when.
    shown: Option<(Digest, Instant)>,
    /// Every digest that it staged.
    staged: BTreeSet<Digest>,
}

impl Painted {
    /// The hole of a picture of `picture` pixels with one dab of a brush of `size` at `at`.
    fn started(picture: (u32, u32), at: [f64; 2], size: f64) -> Painted {
        let mut painted = Painted {
            picture,
            tiles: BTreeMap::new(),
            changed: BTreeSet::new(),
            last: at,
            dirty: None,
            set: TileSet::new(Format::R8, picture.0, picture.1, 1),
            shown: None,
            staged: BTreeSet::new(),
        };
        painted.dab(at, size / 2.0);
        painted
    }

    /// The brush of `size` dabbed along from the last dab to `to`, its dabs [`SPACING`] of it apart.
    fn along(&mut self, to: [f64; 2], size: f64) {
        let step = (size * SPACING).max(LEAST_SPACING);
        let from = self.last;
        let length = distance(from, to);
        if !length.is_finite() {
            return;
        }
        let mut travelled = step;
        while travelled <= length {
            let share = travelled / length;
            let at = [
                from[0] + (to[0] - from[0]) * share,
                from[1] + (to[1] - from[1]) * share,
            ];
            self.dab(at, size / 2.0);
            self.last = at;
            travelled += step;
        }
    }

    /// A round dab of `radius` at `centre`: every pixel whose centre is within it painted, and the
    /// pixel under the centre, which a dab smaller than a pixel may miss.
    fn dab(&mut self, centre: [f64; 2], radius: f64) {
        let (width, height) = self.picture;
        let reach = radius.max(0.5);
        let x0 = held(centre[0] - reach, width);
        let y0 = held(centre[1] - reach, height);
        let x1 = held((centre[0] + reach).ceil(), width);
        let y1 = held((centre[1] + reach).ceil(), height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let on = (0.0..f64::from(width)).contains(&centre[0])
            && (0.0..f64::from(height)).contains(&centre[1]);
        let under = on.then(|| (held(centre[0], width), held(centre[1], height)));
        let squared = radius * radius;
        let picture = self.picture;
        for row in y0 / TILE..=(y1 - 1) / TILE {
            for column in x0 / TILE..=(x1 - 1) / TILE {
                let key = (column, row);
                let tile = self.tiles.entry(key).or_insert_with(|| blank(key, picture));
                let (left, top) = (column * TILE, row * TILE);
                let mut touched = false;
                for y in y0.max(top)..y1.min(top + tile.height) {
                    for x in x0.max(left)..x1.min(left + tile.width) {
                        let across = f64::from(x) + 0.5 - centre[0];
                        let down = f64::from(y) + 0.5 - centre[1];
                        if across * across + down * down <= squared || Some((x, y)) == under {
                            *tile.at_mut(x - left, y - top) = 255;
                            touched = true;
                        }
                    }
                }
                if touched {
                    self.changed.insert(key);
                }
            }
        }
        self.grew([x0, y0, x1, y1]);
    }

    /// The pixels from `(x0, y0)` to `(x1, y1)` (the ends left out) counted as painted since the
    /// hole was last shown.
    fn grew(&mut self, [x0, y0, x1, y1]: [u32; 4]) {
        let bounds = [f64::from(x0), f64::from(y0), f64::from(x1), f64::from(y1)];
        self.dirty = Some(self.dirty.map_or(bounds, |was| {
            [
                was[0].min(bounds[0]),
                was[1].min(bounds[1]),
                was[2].max(bounds[2]),
                was[3].max(bounds[3]),
            ]
        }));
    }

    /// Whether the hole is to be shown again: not yet shown, or not for [`EVERY`].
    fn due(&self) -> bool {
        self.shown.is_none_or(|(_, at)| at.elapsed() >= EVERY)
    }

    /// Whether nothing of the picture is painted yet (a stroke beside it), so that no tint is
    /// shown: a look shown then would stay after the stroke, which starts no job.
    fn is_blank(&self) -> bool {
        self.shown.is_none() && self.changed.is_empty()
    }

    /// The rectangles of the picture painted since the hole was last shown (x, y, width and
    /// height), which the monitor draws again.
    fn dirty(&mut self) -> Vec<[f64; 4]> {
        self.dirty
            .take()
            .map(|[x0, y0, x1, y1]| [x0, y0, x1 - x0, y1 - y0])
            .into_iter()
            .collect()
    }

    /// The hole staged as it is now: its tiles changed written into its set, and the set staged;
    /// its provisional digest. The one shown last where nothing changed since.
    ///
    /// # Errors
    /// What the pixel store fails with.
    fn staged(&mut self, store: &Store) -> Result<Digest, PixelsError> {
        if let Some((digest, _)) = self.shown.filter(|_| self.changed.is_empty()) {
            return Ok(digest);
        }
        for key in std::mem::take(&mut self.changed) {
            if let Some(tile) = self.tiles.get(&key) {
                let origin = (i64::from(key.0 * TILE), i64::from(key.1 * TILE));
                self.set = write_r8(store, &self.set, origin, tile, false)?;
            }
        }
        self.staged.extend(
            self.set
                .tiles
                .iter()
                .map(|placed| placed.2)
                .filter(Digest::is_provisional),
        );
        let digest = store.stage_set(self.set.clone());
        self.staged.insert(digest);
        self.shown = Some((digest, Instant::now()));
        Ok(digest)
    }

    /// The hole stored: its tiles and its set written into the store, its real digest; none where
    /// it painted nothing of the picture.
    ///
    /// # Errors
    /// What the pixel store fails with.
    fn stored(&mut self, store: &Store) -> Result<Option<Digest>, PixelsError> {
        let painted = self
            .tiles
            .values()
            .any(|tile| tile.data.iter().any(|value| *value != 0));
        if !painted {
            return Ok(None);
        }
        let staged = self.staged(store)?;
        store.persist_set(&staged).map(Some)
    }

    /// Everything that it staged let go.
    fn release(self, store: &Store) {
        let staged: Vec<Digest> = self.staged.into_iter().collect();
        store.unstage(&staged);
    }
}

/// The tile `(column, row)` of a picture of `width` × `height`, unpainted: of the part of the
/// picture that it covers.
fn blank((column, row): (u32, u32), (width, height): (u32, u32)) -> Plane<u8> {
    Plane::new(
        TILE.min(width - column * TILE),
        TILE.min(height - row * TILE),
        0,
    )
}

/// `value` floored and held to `0..=side`.
fn held(value: f64, side: u32) -> u32 {
    if value.is_nan() {
        return 0;
    }
    value.floor().clamp(0.0, f64::from(side)) as u32
}

/// How far apart two points are.
fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// The refusal of a stroke whose hole the pixel store could not keep.
fn refused(error: &PixelsError) -> ToolRefusal {
    ToolRefusal {
        reason: "pixels",
        message: format!("the hole could not be kept: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use clavilux_model::Look;
    use clavilux_pixels::{read_r8, Digest, Kind, Plane, Rect, Store};
    use clavilux_view::{Button, PointerKind};
    use serde_json::{json, Value};

    use super::{size_of, Remover, SIZE};
    use crate::photo::tools::{Changed, ToolEvent};

    /// The size of the picture that the strokes are painted on.
    const PICTURE: (u32, u32) = (400, 300);

    /// The pointer at `at` (output, picture and target pixels alike), of the left button.
    fn event(kind: PointerKind, at: [f64; 2]) -> ToolEvent {
        ToolEvent {
            kind,
            output: at,
            at,
            at_target: at,
            on_layer: at,
            pressure: 1.0,
            tilt: [0.0, 0.0],
            eraser: false,
            button: matches!(kind, PointerKind::Down | PointerKind::Up).then_some(Button::Left),
            shift: false,
            ctrl: false,
            alt: false,
            clicks: u8::from(kind == PointerKind::Down),
        }
    }

    /// What a stroke along `points` gives: pressed at the first, moved through the others and
    /// released at the last.
    fn stroke(tool: &mut Remover, store: &Store, look: &Look, points: &[[f64; 2]]) -> Vec<Changed> {
        let mut changes = Vec::new();
        let last = points[points.len() - 1];
        let pressed = event(PointerKind::Down, points[0]);
        changes.push(tool.event(store, look, PICTURE, 1.0, &pressed).unwrap());
        for at in &points[1..] {
            let moved = event(PointerKind::Move, *at);
            changes.push(tool.event(store, look, PICTURE, 1.0, &moved).unwrap());
        }
        let released = event(PointerKind::Up, last);
        changes.push(tool.event(store, look, PICTURE, 1.0, &released).unwrap());
        changes
    }

    /// The params of the `remove` jobs that `changes` start.
    fn jobs(changes: &[Changed]) -> Vec<Value> {
        changes
            .iter()
            .filter_map(|changed| match changed {
                Changed::Job { kind, params, .. } if kind == "remove" => Some(params.clone()),
                _ => None,
            })
            .collect()
    }

    /// The hole that the stored set of `params` is, over the picture.
    fn hole(store: &Store, params: &Value) -> Plane<u8> {
        let digest = Digest::parse(params["mask"].as_str().unwrap()).unwrap();
        assert!(!digest.is_provisional(), "the job is given a stored set");
        assert!(store.has(Kind::Set, &digest));
        let set = store.set(&digest).unwrap();
        let whole = Rect {
            x0: 0,
            y0: 0,
            x1: 400,
            y1: 300,
        };
        read_r8(store, &set, whole, 0).unwrap()
    }

    #[test]
    fn each_stroke_starts_one_job_with_its_hole_stored() {
        let store = Store::in_memory();
        let look = Look::new("Version 1");
        let mut tool = Remover::new(20.0, Some("Retouch".to_owned()));
        let first = stroke(
            &mut tool,
            &store,
            &look,
            &[[50.0, 50.0], [120.0, 60.0], [200.0, 80.0]],
        );
        let second = stroke(
            &mut tool,
            &store,
            &look,
            &[[60.0, 200.0], [150.0, 220.0], [300.0, 250.0]],
        );
        assert!(matches!(
            first.last(),
            Some(Changed::Job { name: Some(name), .. }) if name == "Retouch"
        ));
        let (first, second) = (jobs(&first), jobs(&second));
        assert_eq!((first.len(), second.len()), (1, 1));
        assert!(
            !store.staging(),
            "nothing is left staged once the strokes end"
        );
        let one = hole(&store, &first[0]);
        assert_eq!(one.at(51, 50), 255);
        assert_eq!(one.at(120, 60), 255);
        assert_eq!(one.at(199, 80), 255);
        assert_eq!(one.at(150, 220), 0);
        assert_eq!(one.at(50, 90), 0);
        let two = hole(&store, &second[0]);
        assert_eq!(two.at(150, 220), 255);
        assert_eq!(two.at(120, 60), 0);
    }

    #[test]
    fn a_click_without_a_drag_starts_the_job_on_its_point() {
        let store = Store::in_memory();
        let look = Look::new("Version 1");
        let mut tool = Remover::new(20.0, None);
        let changes = stroke(
            &mut tool,
            &store,
            &look,
            &[[100.0, 80.0], [101.0, 80.5], [101.0, 80.5]],
        );
        assert_eq!(jobs(&changes), [json!({ "point": [100.0, 80.0] })]);
        assert!(!store.staging());
    }

    #[test]
    fn the_hole_is_tinted_red_while_it_is_painted_and_cancel_lets_it_go() {
        let store = Store::in_memory();
        let look = Look::new("Version 1");
        let mut tool = Remover::new(20.0, None);
        let pressed = event(PointerKind::Down, [50.0, 50.0]);
        tool.event(&store, &look, PICTURE, 1.0, &pressed).unwrap();
        let moved = event(PointerKind::Move, [90.0, 50.0]);
        let shown = tool.event(&store, &look, PICTURE, 1.0, &moved).unwrap();
        let Changed::Pending {
            look: pending,
            dirty,
            tint,
        } = shown
        else {
            panic!("a drag shows the hole");
        };
        assert_eq!(pending, look);
        assert_ne!(dirty, [] as [[f64; 4]; 0]);
        let tint = tint.unwrap();
        let mut red = tint.colour.iter().zip([1.0, 0.0, 0.0]);
        assert!(red.all(|(got, wanted)| (got - wanted).abs() < 1e-6), "red");
        assert!((tint.alpha - 0.5).abs() < 1e-6);
        let digest = Digest::parse(&tint.mask.0).unwrap();
        assert!(digest.is_provisional(), "the tint is of a staged set");
        let set = store.set(&digest).unwrap();
        let whole = Rect {
            x0: 0,
            y0: 0,
            x1: 400,
            y1: 300,
        };
        let shown = read_r8(&store, &set, whole, 0).unwrap();
        assert_eq!(shown.at(70, 50), 255);
        assert_eq!(shown.at(70, 80), 0);
        tool.release(&store);
        assert!(!store.staging(), "cancel lets go of what the stroke staged");
        let released = event(PointerKind::Up, [90.0, 50.0]);
        let after = tool.event(&store, &look, PICTURE, 1.0, &released).unwrap();
        assert!(
            matches!(after, Changed::Marks),
            "a cancelled stroke starts no job"
        );
    }

    #[test]
    fn a_stroke_off_the_picture_starts_no_job() {
        let store = Store::in_memory();
        let look = Look::new("Version 1");
        let mut tool = Remover::new(20.0, None);
        let changes = stroke(
            &mut tool,
            &store,
            &look,
            &[[-100.0, -100.0], [-60.0, -100.0], [-20.0, -90.0]],
        );
        assert_eq!(jobs(&changes), [] as [Value; 0]);
        assert!(
            !changes
                .iter()
                .any(|changed| matches!(changed, Changed::Pending { .. })),
            "nothing of the picture is tinted"
        );
        assert!(!store.staging());
    }

    #[test]
    fn the_size_of_the_brush_is_taken_from_the_options_within_its_bounds() {
        assert!((size_of(&json!({}), SIZE).unwrap() - 40.0).abs() < 1e-12);
        assert!((size_of(&json!({ "size": 80 }), SIZE).unwrap() - 80.0).abs() < 1e-12);
        assert!((size_of(&Value::Null, 12.0).unwrap() - 12.0).abs() < 1e-12);
        for wrong in [
            json!({ "size": 0 }),
            json!({ "size": 6000 }),
            json!({ "size": "large" }),
        ] {
            assert_eq!(
                size_of(&wrong, SIZE).unwrap_err().reason,
                "options",
                "{wrong}"
            );
        }
    }
}
