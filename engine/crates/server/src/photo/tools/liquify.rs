//! The `liquify` tool (photo plan P15; spec §7.7, §10): Photoshop's Liquify, on a layer of the
//! stack. A stroke pushes, twirls, puckers, bloats, smooths or reconstructs the displacement field
//! of the topmost liquify layer below the grade layer, or paints and clears its freeze mask, the
//! part of the picture that its brushes may not move. The first stroke on a version without such a
//! layer makes one, named as the page names it (`Liquify` where it gives no name), its field the
//! empty `rg16f` set of the corners of cells of 4 picture pixels over the picture, directly below
//! the grade layer (spec §3.11). A topmost liquify layer that is locked is not changed: its
//! strokes are refused (`layer_locked`).
//!
//! The field is a backward map: the layer shows what is below it at `u(x) = x + D(x)`. Each move of
//! the pointer places dabs along its path a tenth of the brush's radius apart, at the pointer's
//! place in the stack (`ToolEvent::at_target`), each of the brush's size, its density, and its
//! pressure times its rate times the pressure of a pen; each is done with
//! `clavilux_warp::brush::apply` to the field and the freeze mask in memory, in their own corner
//! samples (the tiles under a dab read from their sets as a dab first reaches them), and its change
//! of the field is then held by `clavilux_warp::jacobian::limit` so that the warp nowhere squeezes
//! a cell below 0.3 of its area, and so folds nowhere. Reconstruct and smooth go from the field as
//! the stroke found it: a stroke takes each sample towards no displacement, or towards that field
//! blurred, as far as the strongest of its dabs there takes it, however many dabs pass over it.
//!
//! The tiles that changed are staged at most every 16 ms, with the sets that name them, and the
//! pending look names the staged sets with the rectangle of the picture that changed, and shows the
//! freeze mask in a red tint at half while `show_freeze` is set. On up the commit persists the sets
//! and applies one `set_layer` of the layer's content, or the `add_layer` of the layer made: one
//! step, refused as stale where the version or the layer changed meanwhile. Esc drops the stroke
//! and unstages what it staged. What a stroke staged stays staged while the look shown may name
//! it, until the monitor draws the project with the stroke applied.
//!
//! A stroke begun while the one before is applied (the monitor gives it to the tool at once, its
//! look still the one before's) is laid on that one's result: it begins on the sets that one left,
//! holds what that one staged as long as it holds its own, and its commit expects the layer as
//! that one's commit leaves it, and sets its content on the layer that the project then has (the
//! layer that one made, where it made one: the commits of a binding are applied in order).

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use clavilux_model::grade::{Composite, LONGEST_LABEL};
use clavilux_model::layers::{self, Hash, Layer, LayerContent, FIELD_CELL, GRADE_LAYER};
use clavilux_model::{Look, Project};
use clavilux_pixels::{
    read_field, read_r8, write_field, write_r8, Digest, Format, PixelsError, Plane, Rect, Store,
    TileSet, TILE,
};
use clavilux_view::{Button, Cursor, PointerKind};
use clavilux_warp::brush::{self, Brush, Dab};
use clavilux_warp::{jacobian, Field};
use serde::Deserialize;
use serde_json::Value;

use super::input::Mapping;
use super::{
    ops, Action, Changed, Commit, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec,
};
use crate::photo::jobs::EngineParts;
use crate::photo::pending::Tint;

/// The name of a liquify layer that the tool makes where the page gives none (spec §7.2).
pub const LIQUIFY: &str = "Liquify";

/// How far apart the dabs of a stroke are, as a share of the brush's radius.
pub const SPACING: f64 = 0.1;

/// The least distance between two dabs, in picture pixels.
const LEAST_STEP: f64 = 0.25;

/// The most dabs that one move of the pointer places: a longer jump is dabbed farther apart.
const MOST_DABS: f64 = 4096.0;

/// The least determinant of the Jacobian of the warp that a dab leaves (spec §10): no cell is
/// squeezed below this share of its area, and none folds.
pub const LEAST: f64 = 0.3;

/// The corner samples about a dab's disc that the limit against folding reads and may change: the
/// cells about the samples that the dab changed, and their corners.
const LIMIT_REACH: u32 = 2;

/// How often, at most, a stroke under way is staged for the monitor to draw.
const UPDATES: Duration = Duration::from_millis(16);

/// The colour that the freeze mask is shown in (R'G'B' of the output), and how strongly.
const TINT: [f32; 3] = [1.0, 0.0, 0.0];
const TINT_ALPHA: f32 = 0.5;

/// The sizes that the brush may be: its diameter, in picture pixels.
const SIZES: (f64, f64) = (1.0, 5000.0);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `value`, a place among samples held within them first, as a whole number of them (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a place among the samples of a field, held within them first"
)]
fn whole(value: f64) -> u32 {
    if value.is_nan() {
        0
    } else {
        value.clamp(0.0, f64::from(u32::MAX)) as u32
    }
}

/// The picture pixels of a cell of a field, as the field keeps them.
#[allow(clippy::cast_precision_loss, reason = "a cell of a few pixels")]
fn cell_size(cell: u32) -> f32 {
    cell as f32
}

/// A refusal for `reason`, saying `message`.
fn refusal(reason: &'static str, message: impl Into<String>) -> ToolRefusal {
    ToolRefusal {
        reason,
        message: message.into(),
    }
}

/// The refusal of what the pixel store cannot do: a set of another format (`pixels_format`), a
/// rectangle outside a set (`pixels_size`), or a set or a tile that is not there or cannot be read
/// or written (`missing_pixels` for missing data, `pixels` for I/O and corrupt data).
fn pixels(error: &PixelsError) -> ToolRefusal {
    let reason = match error {
        PixelsError::Format(_) => "pixels_format",
        PixelsError::Outside => "pixels_size",
        _ => return super::fill::store_refused(error),
    };
    refusal(reason, error.to_string())
}

/// The brush of a name as the page writes it (spec §7.7): `forward`, `reconstruct`, `smooth`,
/// `twirl_cw`, `twirl_ccw`, `pucker`, `bloat`, `push_left`, `freeze` or `thaw`.
#[must_use]
pub fn brush_named(name: &str) -> Option<Brush> {
    Some(match name {
        "forward" => Brush::Forward,
        "reconstruct" => Brush::Reconstruct,
        "smooth" => Brush::Smooth,
        "twirl_cw" => Brush::TwirlCw,
        "twirl_ccw" => Brush::TwirlCcw,
        "pucker" => Brush::Pucker,
        "bloat" => Brush::Bloat,
        "push_left" => Brush::PushLeft,
        "freeze" => Brush::Freeze,
        "thaw" => Brush::Thaw,
        _ => return None,
    })
}

/// The options of the liquify tool (spec §7.7), as `photo.tool` and `photo.tool.set` give them. A
/// stroke keeps those it began with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// What its dabs do.
    pub brush: Brush,
    /// The diameter of the brush, in picture pixels: 1 to 5000.
    pub size: f64,
    /// How the weight of a dab falls from its centre to its edge: 0 flat, 1 the falloff.
    pub density: f64,
    /// How strongly it works as it is dragged (Photoshop's Brush Pressure), 0 to 1; a pen's
    /// pressure lessens it.
    pub pressure: f64,
    /// How fast it works (Photoshop's Brush Rate), 0 to 1.
    pub rate: f64,
    /// Whether the freeze mask is shown, in a red tint, while the tool is bound.
    pub show_freeze: bool,
}

impl Default for Options {
    /// Forward, of size 100, its density and its pressure a half and its rate 0.8, the freeze
    /// mask shown.
    fn default() -> Options {
        Options {
            brush: Brush::Forward,
            size: 100.0,
            density: 0.5,
            pressure: 0.5,
            rate: 0.8,
            show_freeze: true,
        }
    }
}

/// The options given, each where it is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    brush: Option<String>,
    size: Option<f64>,
    density: Option<f64>,
    pressure: Option<f64>,
    rate: Option<f64>,
    show_freeze: Option<bool>,
}

/// `value` of the option `name`, refused where it is not a number from `low` to `high`.
fn within(name: &str, value: f64, low: f64, high: f64) -> Result<f64, ToolRefusal> {
    if value.is_finite() && (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(refusal(
            "options",
            format!("the {name} of the liquify tool is from {low} to {high}, not {value}"),
        ))
    }
}

impl Options {
    /// These, with the options of `given` (an object, or null for none) in place of theirs.
    ///
    /// # Errors
    /// `given` is not an object of options of the liquify tool, or one of them is out of its
    /// bounds or names no brush (`options`).
    pub fn merged(&self, given: &Value) -> Result<Options, ToolRefusal> {
        if given.is_null() {
            return Ok(*self);
        }
        let given: Given = serde_json::from_value(given.clone()).map_err(|error| {
            refusal(
                "options",
                format!("the options of the liquify tool: {error}"),
            )
        })?;
        let mut merged = *self;
        if let Some(name) = given.brush {
            merged.brush = brush_named(&name).ok_or_else(|| {
                refusal("options", format!("the liquify tool has no brush {name}"))
            })?;
        }
        if let Some(size) = given.size {
            merged.size = within("size", size, SIZES.0, SIZES.1)?;
        }
        if let Some(density) = given.density {
            merged.density = within("density", density, 0.0, 1.0)?;
        }
        if let Some(pressure) = given.pressure {
            merged.pressure = within("pressure", pressure, 0.0, 1.0)?;
        }
        if let Some(rate) = given.rate {
            merged.rate = within("rate", rate, 0.0, 1.0)?;
        }
        merged.show_freeze = given.show_freeze.unwrap_or(merged.show_freeze);
        Ok(merged)
    }
}

/// The corner samples, across and down, of a field (or a freeze mask) over a picture of
/// `picture` pixels (spec §5.1): `ceil(W / 4) + 1` by `ceil(H / 4) + 1`.
#[must_use]
pub fn samples_over(picture: (u32, u32)) -> (u32, u32) {
    (
        picture.0.max(1).div_ceil(FIELD_CELL) + 1,
        picture.1.max(1).div_ceil(FIELD_CELL) + 1,
    )
}

/// The topmost liquify layer below the grade layer of `layers`, with its place.
#[must_use]
pub fn topmost(layers: &[Layer]) -> Option<(usize, &Layer)> {
    let grade = layers::grade_index(layers).unwrap_or(layers.len());
    layers[..grade]
        .iter()
        .enumerate()
        .rev()
        .find(|(_, layer)| matches!(layer.content, LayerContent::Liquify { .. }))
}

/// The place among `layers` that a liquify layer added without one has once it is in (spec
/// §3.11): directly below the grade layer; 0 in an empty stack, which adding it makes
/// `[it, grade]`.
fn made_place(layers: &[Layer]) -> usize {
    if layers.is_empty() {
        0
    } else {
        layers::grade_index(layers).unwrap_or(layers.len())
    }
}

/// `layer` put among `layers` where [`made_place`] says, an empty stack made `[layer, grade]`.
fn with_made(layers: &mut Vec<Layer>, layer: Layer) {
    let at = made_place(layers);
    if layers.is_empty() {
        layers.push(grade_layer());
    }
    layers.insert(at, layer);
}

/// The grade layer, as a stack is made with it: shown.
fn grade_layer() -> Layer {
    Layer {
        id: GRADE_LAYER.into(),
        name: String::new(),
        content: LayerContent::Grade,
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked: false,
        mask: None,
    }
}

/// The liquify layer that a stroke makes, named `name`, of `content`: its id empty, for the
/// engine to give it one, and nothing else set.
#[must_use]
pub fn made_layer(name: &str, content: LayerContent) -> Layer {
    Layer {
        id: String::new(),
        name: name.to_owned(),
        content,
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked: false,
        mask: None,
    }
}

/// What a stroke works on, as it found it in the project: the topmost liquify layer below the
/// grade layer, or none (its commit makes one).
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Layer { id: String, content: LayerContent },
    Made,
}

/// What the commit of a stroke leaves of the topmost liquify layer below the grade layer: a layer
/// of this content (with the id it has, or that the engine gives it), or no such layer (a stroke
/// that would have made one changed nothing).
#[derive(Clone, Debug, PartialEq)]
pub enum Leaves {
    Content(LayerContent),
    Nothing,
}

/// What the commit of a stroke leaves, told once its `finish` has run: what a stroke laid on it
/// before it landed expects to find.
#[derive(Debug, Default)]
pub struct Landing(Mutex<Option<Leaves>>);

impl Landing {
    /// Its commit leaves `leaves`.
    fn put(&self, leaves: Leaves) {
        *lock(&self.0) = Some(leaves);
    }

    /// What its commit leaves, once its `finish` has run.
    #[must_use]
    pub fn get(&self) -> Option<Leaves> {
        lock(&self.0).clone()
    }
}

/// What the commit of a stroke expects of the topmost liquify layer below the grade layer of the
/// photo's version, checked under the lock of the engine's state before anything is applied
/// ([`holds`], else `stale`).
#[derive(Debug)]
pub enum Expected {
    /// As the stroke found it in the project.
    Was(Target),
    /// As the commit of the stroke before leaves it: the stroke was laid on that one's result
    /// before it landed.
    After(Arc<Landing>),
}

impl Expected {
    /// What it expects, as far as it is known now: none where the commit of the stroke before has
    /// not run its `finish`.
    #[must_use]
    pub fn leaves(&self) -> Option<Leaves> {
        match self {
            Expected::Was(Target::Layer { content, .. }) => Some(Leaves::Content(content.clone())),
            Expected::Was(Target::Made) => Some(Leaves::Nothing),
            Expected::After(landing) => landing.get(),
        }
    }

    /// Where its commit puts its content, where that is known from the stroke alone: on the layer
    /// it found, or on one to make; none of a stroke laid on the one before, whose layer is found
    /// in the project once that one is applied ([`onto_now`]).
    #[must_use]
    pub fn onto_known(&self) -> Option<Onto> {
        match self {
            Expected::Was(Target::Layer { id, .. }) => Some(Onto::Layer(id.clone())),
            Expected::Was(Target::Made) => Some(Onto::Made),
            Expected::After(_) => None,
        }
    }
}

/// What the commit of a stroke puts its content on: the layer of this id, or a layer it makes.
#[derive(Clone, Debug, PartialEq)]
pub enum Onto {
    Layer(String),
    Made,
}

/// The version of photo `photo` of `project`, and its current look.
fn version_of<'p>(project: &'p Project, photo: &str) -> Option<(usize, &'p Look)> {
    let found = project.photos.iter().find(|found| found.id == photo)?;
    Some((found.version, found.current()?))
}

/// What the commit of a stroke laid on the one before puts its content on, of `project` as it is
/// once that one is applied: the topmost liquify layer below the grade layer of the current
/// version of `photo`, or a layer to make where there is none.
#[must_use]
pub fn onto_now(project: &Project, photo: &str) -> Onto {
    version_of(project, photo)
        .and_then(|(_, look)| topmost(&look.layers))
        .map_or(Onto::Made, |(_, layer)| Onto::Layer(layer.id.clone()))
}

/// Whether `project` still has photo `photo` at version `version` and the topmost liquify layer
/// below the grade layer of it as a stroke's commit expects: of the content expected and not
/// locked (and the same layer, where the stroke found it in the project), or none where the commit
/// makes one.
#[must_use]
pub fn holds(project: &Project, photo: &str, version: usize, expected: &Expected) -> bool {
    let Some((now, look)) = version_of(project, photo) else {
        return false;
    };
    if now != version {
        return false;
    }
    let found = topmost(&look.layers).map(|(_, layer)| layer);
    let same = match expected {
        Expected::Was(Target::Layer { id, .. }) => found.is_some_and(|layer| layer.id == *id),
        _ => true,
    };
    if !same {
        return false;
    }
    match (expected.leaves(), found) {
        (Some(Leaves::Nothing), None) => true,
        (Some(Leaves::Content(content)), Some(layer)) => {
            layer.content == content && layer.visible && !layer.locked
        }
        _ => false,
    }
}

/// What a stroke leaves for its commit: the set of the field that it names (staged where the
/// stroke changed it; else the one it began on: the layer's own, the one the stroke before left,
/// or, of a layer to make, the empty set staged as the stroke began) and whether the stroke
/// changed it; and its freeze mask likewise, none where there is none, or where it is thawed all.
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    pub field: Digest,
    pub field_changed: bool,
    pub freeze: Option<Digest>,
    pub freeze_changed: bool,
}

/// The `finish` of a stroke's commit, off the monitor's thread: the sets that `left` names
/// persisted (so that every file the op names is on the disk before it is applied), and the one op
/// that puts them `onto` the target: `set_layer` of the layer's content, or the `add_layer` of the
/// layer made, named `name`, where spec §3.11 puts it; and what the commit leaves of the target.
/// No op where the stroke changed nothing: it leaves the target as it found it, `before`.
///
/// # Errors
/// A set, or a tile of it, cannot be persisted (`missing_pixels`).
pub fn finish_stroke(
    store: &Store,
    photo: &str,
    name: &str,
    onto: &Onto,
    left: &Left,
    before: Leaves,
) -> Result<(Vec<Value>, Leaves), ToolRefusal> {
    if !left.field_changed && !left.freeze_changed {
        return Ok((Vec::new(), before));
    }
    let persisted = |digest: &Digest| {
        store
            .persist_set(digest)
            .map(|real| Hash(real.hex()))
            .map_err(|error| pixels(&error))
    };
    let field = persisted(&left.field)?;
    let freeze = left.freeze.as_ref().map(persisted).transpose()?;
    let content = LayerContent::Liquify { field, freeze };
    let op = match onto {
        Onto::Layer(id) => ops::set_content_json(photo, id, &content),
        Onto::Made => ops::add_layer_json(photo, &made_layer(name, content.clone()), None),
    };
    Ok((vec![op], Leaves::Content(content)))
}

/// What strokes staged in the pixel store: let go of (unstaged) once nothing holds it any more:
/// the stroke while it goes on, its commit until its sets are persisted, and the tool while the
/// look shown may still name them; and what the stroke before staged, where this one was laid on
/// it before it landed (its sets name that one's tiles), held as long as this is.
pub struct Held {
    store: Arc<Store>,
    digests: Mutex<Vec<Digest>>,
    _before: Option<Arc<Held>>,
}

impl Held {
    /// What a stroke stages into `store`, laid on what `before` holds (a stroke not landed yet).
    fn new(store: Arc<Store>, before: Option<Arc<Held>>) -> Arc<Held> {
        Arc::new(Held {
            store,
            digests: Mutex::new(Vec::new()),
            _before: before,
        })
    }

    /// `digest`, staged, held.
    fn add(&self, digest: Digest) {
        lock(&self.digests).push(digest);
    }

    /// `digest` let go of now: nothing names it any more.
    fn release(&self, digest: Digest) {
        lock(&self.digests).retain(|held| *held != digest);
        self.store.unstage(&[digest]);
    }

    /// Whether it holds `digest`.
    #[must_use]
    pub fn holds(&self, digest: &Digest) -> bool {
        lock(&self.digests).contains(digest)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let digests = std::mem::take(
            self.digests
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner),
        );
        if !digests.is_empty() {
            self.store.unstage(&digests);
        }
    }
}

/// Whether `content`, of a liquify layer, names a set that `held` holds.
fn names(content: &LayerContent, held: &Held) -> bool {
    let LayerContent::Liquify { field, freeze } = content else {
        return false;
    };
    std::iter::once(field)
        .chain(freeze)
        .filter_map(|hash| Digest::parse(&hash.0))
        .any(|digest| held.holds(&digest))
}

/// Whether a liquify layer of `look` names a set that `held` holds.
fn named_by(look: &Look, held: &Held) -> bool {
    look.layers.iter().any(|layer| names(&layer.content, held))
}

/// Corner samples of a field (or of its freeze mask), from column `i0` to `i1` and from row `j0`
/// to `j1`, both ends taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    i0: u32,
    j0: u32,
    i1: u32,
    j1: u32,
}

impl Span {
    /// The samples of a field of `size` (columns, rows), of cells of `cell` picture pixels, whose
    /// points lie in the box about the disc of `radius` about `centre` (as `brush::apply` takes
    /// them); none where none does, or where the disc is no disc.
    fn about(centre: [f64; 2], radius: f64, cell: f64, size: (u32, u32)) -> Option<Span> {
        let usable = centre.iter().all(|value| value.is_finite())
            && radius.is_finite()
            && radius > 0.0
            && cell > 0.0
            && size.0 > 0
            && size.1 > 0;
        if !usable {
            return None;
        }
        let last = (f64::from(size.0 - 1), f64::from(size.1 - 1));
        let i0 = ((centre[0] - radius) / cell).ceil().max(0.0);
        let j0 = ((centre[1] - radius) / cell).ceil().max(0.0);
        let i1 = ((centre[0] + radius) / cell).floor().min(last.0);
        let j1 = ((centre[1] + radius) / cell).floor().min(last.1);
        if i0 > i1 || j0 > j1 {
            return None;
        }
        Some(Span {
            i0: whole(i0),
            j0: whole(j0),
            i1: whole(i1),
            j1: whole(j1),
        })
    }

    /// It grown by `by` samples each way, held within a field of `size` (columns, rows).
    fn grown(self, by: u32, size: (u32, u32)) -> Span {
        Span {
            i0: self.i0.saturating_sub(by),
            j0: self.j0.saturating_sub(by),
            i1: self.i1.saturating_add(by).min(size.0.saturating_sub(1)),
            j1: self.j1.saturating_add(by).min(size.1.saturating_sub(1)),
        }
    }

    /// Whether the sample `(column, row)` is in it.
    fn holds(self, column: u32, row: u32) -> bool {
        (self.i0..=self.i1).contains(&column) && (self.j0..=self.j1).contains(&row)
    }

    /// Its samples across.
    fn across(self) -> usize {
        (self.i1 - self.i0 + 1) as usize
    }

    /// How many samples it holds.
    fn count(self) -> usize {
        self.across() * (self.j1 - self.j0 + 1) as usize
    }

    /// The tiles of a set that hold its samples, `(column, row)`.
    fn tiles(self) -> Vec<(u32, u32)> {
        let mut tiles = Vec::new();
        for row in self.j0 / TILE..=self.j1 / TILE {
            for column in self.i0 / TILE..=self.i1 / TILE {
                tiles.push((column, row));
            }
        }
        tiles
    }
}

/// The samples of the tile at `(column, row)` of a set of `size` samples, within the set.
fn tile_rect(column: u32, row: u32, size: (u32, u32)) -> Rect {
    let (left, top) = (column * TILE, row * TILE);
    Rect {
        x0: i64::from(left),
        y0: i64::from(top),
        x1: i64::from((left + TILE).min(size.0)),
        y1: i64::from((top + TILE).min(size.1)),
    }
}

/// `tile`, the samples of a tile read from a set, put into `plane` (of the set's size), its first
/// at `origin`.
fn put<T: Copy>(plane: &mut Plane<T>, origin: (u32, u32), tile: &Plane<T>) {
    let width = plane.width as usize;
    let across = (tile.width as usize).max(1);
    for (row, line) in tile.data.chunks(across).enumerate() {
        let start = (origin.1 as usize + row) * width + origin.0 as usize;
        if let Some(into) = plane.data.get_mut(start..start + line.len()) {
            into.copy_from_slice(line);
        }
    }
}

/// The samples of the tile at `(column, row)` of `plane`, within it, and where its first lies.
fn tile_of<T: Copy>(plane: &Plane<T>, column: u32, row: u32) -> ((i64, i64), Plane<T>) {
    let (left, top) = (column * TILE, row * TILE);
    let right = (left + TILE).min(plane.width);
    let bottom = (top + TILE).min(plane.height);
    let (width, height) = (right.saturating_sub(left), bottom.saturating_sub(top));
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for y in top..bottom {
        let start = y as usize * plane.width as usize + left as usize;
        data.extend_from_slice(&plane.data[start..start + width as usize]);
    }
    (
        (i64::from(left), i64::from(top)),
        Plane {
            width,
            height,
            data,
        },
    )
}

/// The samples of `span` of `from` written over those of `to`, a plane of the same size.
fn copy_span<T: Copy>(from: &Plane<T>, to: &mut Plane<T>, span: Span) {
    let width = from.width as usize;
    let (first, last) = (span.i0 as usize, span.i1 as usize);
    for row in span.j0..=span.j1 {
        let start = row as usize * width;
        to.data[start + first..=start + last]
            .copy_from_slice(&from.data[start + first..=start + last]);
    }
}

/// The tiles of a field that a stroke read, by their place `(column, row)`, each its samples as the
/// stroke found them.
type Found = HashMap<(u32, u32), Plane<[f32; 2]>>;

/// The displacement at corner `(column, row)` as the stroke found it, of the tiles `found` read;
/// none of a tile not read.
fn found_at(found: &Found, column: u32, row: u32) -> [f32; 2] {
    found
        .get(&(column / TILE, row / TILE))
        .and_then(|tile| tile.get(i64::from(column % TILE), i64::from(row % TILE)))
        .unwrap_or([0.0; 2])
}

/// The square of the distance between two displacements.
fn apart(one: [f32; 2], other: [f32; 2]) -> f32 {
    let (across, down) = (one[0] - other[0], one[1] - other[1]);
    across * across + down * down
}

/// The corner samples beyond a dab's disc that smoothing reads, of a dab of `radius` on cells of
/// `cell` picture pixels: three sigmas of its Gaussian of half the radius, and one more.
fn blur_reach(radius: f64, cell: f64) -> u32 {
    whole((1.5 * radius / cell).ceil()).saturating_add(1)
}

/// How a plane of samples is written into a set at a place, the tiles that change staged.
type Writer<T> = fn(&Store, &TileSet, (i64, i64), &Plane<T>) -> Result<TileSet, PixelsError>;

/// A plane of displacements written into a field, staged.
fn staged_field(
    store: &Store,
    base: &TileSet,
    origin: (i64, i64),
    plane: &Plane<[f32; 2]>,
) -> Result<TileSet, PixelsError> {
    write_field(store, base, origin, plane, false)
}

/// A plane of a freeze mask written into its set, staged.
fn staged_mask(
    store: &Store,
    base: &TileSet,
    origin: (i64, i64),
    plane: &Plane<u8>,
) -> Result<TileSet, PixelsError> {
    write_r8(store, base, origin, plane, false)
}

/// One of the two sets that a stroke changes (the field, or its freeze mask), and what the stroke
/// staged of it.
struct Kept {
    /// The set as the stroke found it, and with what the stroke staged.
    base: TileSet,
    working: TileSet,
    /// What the look shown names of it: the set that the stroke staged last, where it staged one;
    /// else the layer's own (none: no freeze mask).
    shown: Option<Digest>,
    /// Whether `shown` is a set that the stroke staged.
    staged: bool,
    /// The tiles changed since the last staging, and the tile that the stroke staged last at each
    /// place.
    dirty: BTreeSet<(u32, u32)>,
    own: HashMap<(u32, u32), Digest>,
}

impl Kept {
    /// A set as the stroke found it, the look shown naming `shown` of it.
    fn new(base: TileSet, shown: Option<Digest>) -> Kept {
        Kept {
            working: base.clone(),
            base,
            shown,
            staged: false,
            dirty: BTreeSet::new(),
            own: HashMap::new(),
        }
    }

    /// The tiles under `span` to be staged again.
    fn mark(&mut self, span: Span) {
        self.dirty.extend(span.tiles());
    }

    /// Whether the stroke changed it.
    fn changed(&self) -> bool {
        self.working != self.base
    }

    /// The tiles changed since the last staging written from `plane` (of the set's size) into it
    /// by `write`, and the set staged with them where it changed: what they replace let go of,
    /// where `release`, else kept held.
    ///
    /// # Errors
    /// A tile cannot be read or written.
    fn stage<T: Copy>(
        &mut self,
        plane: &Plane<T>,
        store: &Store,
        held: &Held,
        write: Writer<T>,
        release: bool,
    ) -> Result<(), PixelsError> {
        if self.dirty.is_empty() {
            return Ok(());
        }
        let mut working = self.working.clone();
        for (column, row) in std::mem::take(&mut self.dirty) {
            let (origin, tile) = tile_of(plane, column, row);
            working = write(store, &working, origin, &tile)?;
            self.owned(held, (column, row), working.get(column, row), release);
        }
        if working == self.working {
            return Ok(());
        }
        let set = store.stage_set(working.clone());
        held.add(set);
        if let Some(old) = self.shown.filter(|_| self.staged && release) {
            held.release(old);
        }
        self.shown = Some(set);
        self.staged = true;
        self.working = working;
        Ok(())
    }

    /// The tile at `place` is `now` in the working set: the one that the stroke staged there before
    /// let go of (where `release`), and `now` held where it is one that the stroke staged.
    fn owned(&mut self, held: &Held, place: (u32, u32), now: Option<Digest>, release: bool) {
        let before = self.own.get(&place).copied();
        if before == now {
            return;
        }
        if let Some(old) = before {
            self.own.remove(&place);
            if release {
                held.release(old);
            }
        }
        let of_base = self.base.get(place.0, place.1);
        if let Some(fresh) =
            now.filter(|digest| digest.is_provisional() && Some(*digest) != of_base)
        {
            self.own.insert(place, fresh);
            held.add(fresh);
        }
    }
}

/// The sets that a stroke begins on: the field of its layer and the digest of its set, and its
/// freeze mask with its digest; of a layer to make, the empty field and no freeze mask.
struct Base {
    field: TileSet,
    /// None of a layer to make, whose empty field is staged as the stroke begins.
    field_digest: Option<Digest>,
    freeze: Option<(TileSet, Digest)>,
}

impl Base {
    /// The empty field over a picture of `picture` pixels, of a layer to make.
    fn made(picture: (u32, u32)) -> Base {
        let (columns, rows) = samples_over(picture);
        Base {
            field: TileSet::new(Format::Rg16f, columns, rows, FIELD_CELL),
            field_digest: None,
            freeze: None,
        }
    }

    /// The field and the freeze mask that `field` and `freeze` name, read from `store`.
    ///
    /// # Errors
    /// A set is not there or cannot be read (`missing_pixels`); the field is not of `rg16f` corner
    /// samples of cells of 4, or the freeze mask not of `r8` ones (`pixels_format`); the freeze
    /// mask is not of the field's size (`pixels_size`).
    fn of_layer(store: &Store, field: &Hash, freeze: Option<&Hash>) -> Result<Base, ToolRefusal> {
        let (set, digest) = read_set(store, field)?;
        if set.format != Format::Rg16f || set.cell != FIELD_CELL {
            return Err(refusal(
                "pixels_format",
                format!(
                    "the field {} of a liquify layer is not rg16f of cell 4",
                    field.0
                ),
            ));
        }
        let size = (set.width, set.height);
        let freeze = freeze
            .map(|hash| read_freeze(store, hash, size))
            .transpose()?;
        Ok(Base {
            field: set,
            field_digest: Some(digest),
            freeze,
        })
    }
}

/// The set that `hash` names, and its digest.
///
/// # Errors
/// It names no set that the store has or can read (`missing_pixels`).
fn read_set(store: &Store, hash: &Hash) -> Result<(TileSet, Digest), ToolRefusal> {
    let digest = Digest::parse(&hash.0).ok_or_else(|| {
        refusal(
            "missing_pixels",
            format!("{} names no set of the pixel store", hash.0),
        )
    })?;
    let set = store.set(&digest).map_err(|error| pixels(&error))?;
    Ok((set.as_ref().clone(), digest))
}

/// The freeze mask that `hash` names, of a field of `size` corner samples.
///
/// # Errors
/// As [`Base::of_layer`].
fn read_freeze(
    store: &Store,
    hash: &Hash,
    size: (u32, u32),
) -> Result<(TileSet, Digest), ToolRefusal> {
    let (set, digest) = read_set(store, hash)?;
    if set.format != Format::R8 || set.cell != FIELD_CELL {
        return Err(refusal(
            "pixels_format",
            format!(
                "the freeze mask {} of a liquify layer is not r8 of cell 4",
                hash.0
            ),
        ));
    }
    if (set.width, set.height) != size {
        return Err(refusal(
            "pixels_size",
            format!(
                "the freeze mask {} is of {} × {} samples, its field of {} × {}",
                hash.0, set.width, set.height, size.0, size.1
            ),
        ));
    }
    Ok((set, digest))
}

/// The field and the freeze mask of a stroke in memory, in their own corner samples (the tiles
/// read from their sets as a dab first reaches them), and what of them is staged.
struct Work {
    store: Arc<Store>,
    held: Arc<Held>,
    /// The field as it is, and as it was before the dab under way: what the limit against folding
    /// holds the change of a dab to.
    field: Field,
    before: Field,
    /// The freeze mask, on the field's corners: 255 holds the field, 0 lets it move.
    freeze: Plane<u8>,
    /// The samples of each tile read, as the stroke found them: what reconstruct and smooth go
    /// from.
    found: Found,
    field_set: Kept,
    mask_set: Kept,
    /// The rectangle of the picture changed since the last staging, `[x0, y0, x1, y1]`.
    changed: Option<[f64; 4]>,
}

impl Work {
    /// The work of a stroke on `base`, its tiles in `store`, laid on what `before` holds where
    /// `base` is the result of a stroke not landed yet. The empty field of a layer to make is
    /// staged at once, for the look shown to name it.
    fn begin(store: Arc<Store>, base: Base, before: Option<Arc<Held>>) -> Work {
        let held = Held::new(Arc::clone(&store), before);
        let Base {
            field,
            field_digest,
            freeze,
        } = base;
        let (columns, rows) = (field.width, field.height);
        let cell = field.cell;
        let shown = field_digest.unwrap_or_else(|| {
            let digest = store.stage_set(field.clone());
            held.add(digest);
            digest
        });
        let mut field_set = Kept::new(field, Some(shown));
        field_set.staged = field_digest.is_none();
        let mask_set = freeze.map_or_else(
            || Kept::new(TileSet::new(Format::R8, columns, rows, cell), None),
            |(set, digest)| Kept::new(set, Some(digest)),
        );
        // Each made apart: a plane of zeros is had of the system as zeros, its pages taken only as
        // the tiles under the dabs are read into it.
        let empty = || Field {
            cell: cell_size(cell),
            data: Plane::new(columns, rows, [0.0_f32; 2]),
        };
        Work {
            store,
            held,
            before: empty(),
            field: empty(),
            freeze: Plane::new(columns, rows, 0_u8),
            found: HashMap::new(),
            field_set,
            mask_set,
            changed: None,
        }
    }

    /// The size of the field, its corner samples across and down.
    fn size(&self) -> (u32, u32) {
        (self.field.data.width, self.field.data.height)
    }

    /// The tiles under `span` read into the field, the field before the dab and the freeze mask,
    /// where they are not yet.
    ///
    /// # Errors
    /// A tile cannot be read.
    fn load(&mut self, span: Span) -> Result<(), PixelsError> {
        let size = self.size();
        for (column, row) in span.tiles() {
            let Entry::Vacant(slot) = self.found.entry((column, row)) else {
                continue;
            };
            let rect = tile_rect(column, row, size);
            let found = read_field(&self.store, &self.field_set.base, rect)?;
            let mask = read_r8(&self.store, &self.mask_set.base, rect, 0)?;
            let origin = (column * TILE, row * TILE);
            put(&mut self.field.data, origin, &found);
            put(&mut self.before.data, origin, &found);
            put(&mut self.freeze, origin, &mask);
            slot.insert(found);
        }
        Ok(())
    }

    /// One dab of `brush`, `dab`, done to the field (or, freezing and thawing, to the freeze mask),
    /// the tiles that it reaches read first; a change of the field then held so that the warp
    /// folds nowhere about it (`jacobian::limit`), and what it changed noted.
    ///
    /// # Errors
    /// A tile under it cannot be read.
    fn dab(&mut self, brush: Brush, dab: &Dab) -> Result<(), PixelsError> {
        let size = self.size();
        let cell = f64::from(self.field.cell);
        let Some(disc) = Span::about(dab.centre, dab.radius, cell, size) else {
            return Ok(());
        };
        let reach = if matches!(brush, Brush::Smooth) {
            blur_reach(dab.radius, cell).saturating_add(LIMIT_REACH)
        } else {
            LIMIT_REACH
        };
        let window = disc.grown(reach, size);
        self.load(window)?;
        let rect = match brush {
            Brush::Reconstruct | Brush::Smooth => self.towards_found(brush, dab, window, disc),
            _ => brush::apply(&mut self.field, &mut self.freeze, brush, dab),
        };
        let touched = disc.grown(LIMIT_REACH, size);
        if matches!(brush, Brush::Freeze | Brush::Thaw) {
            self.mask_set.mark(touched);
        } else {
            jacobian::limit(&self.before, &mut self.field, rect, LEAST);
            copy_span(&self.field.data, &mut self.before.data, touched);
            self.field_set.mark(touched);
        }
        self.note(rect);
        Ok(())
    }

    /// A dab of reconstruct or smooth: done to the field as the stroke found it over `window` (its
    /// disc `disc` and what the dab reads about it), and each sample of the disc taken where that
    /// goes farther from the field as found than the stroke had taken it so far; the rest left as
    /// it was. So a stroke takes a sample no farther than its strongest dab there does. The
    /// rectangle of the picture that the dab may have changed, as `brush::apply` gives it.
    fn towards_found(&mut self, brush: Brush, dab: &Dab, window: Span, disc: Span) -> [f64; 4] {
        let mut was = Vec::with_capacity(window.count());
        for row in window.j0..=window.j1 {
            for column in window.i0..=window.i1 {
                was.push(self.field.data.at(column, row));
                let found = found_at(&self.found, column, row);
                *self.field.data.at_mut(column, row) = found;
            }
        }
        let rect = brush::apply(&mut self.field, &mut self.freeze, brush, dab);
        let across = window.across();
        for row in window.j0..=window.j1 {
            for column in window.i0..=window.i1 {
                let at = (row - window.j0) as usize * across + (column - window.i0) as usize;
                let now = was[at];
                let found = found_at(&self.found, column, row);
                let offered = self.field.data.at(column, row);
                let taken = disc.holds(column, row) && apart(found, offered) > apart(found, now);
                if !taken {
                    *self.field.data.at_mut(column, row) = now;
                }
            }
        }
        rect
    }

    /// The rectangle `[x, y, width, height]` of the picture that a dab changed, put with the others
    /// since the last staging.
    fn note(&mut self, rect: [f64; 4]) {
        let [x, y, width, height] = rect;
        let usable = rect.iter().all(|value| value.is_finite()) && (width > 0.0 || height > 0.0);
        if !usable {
            return;
        }
        let corners = [x, y, x + width, y + height];
        self.changed = Some(self.changed.map_or(corners, |was| {
            [
                was[0].min(corners[0]),
                was[1].min(corners[1]),
                was[2].max(corners[2]),
                was[3].max(corners[3]),
            ]
        }));
    }

    /// The tiles changed since the last staging written into their sets and staged, each set that
    /// changed staged (what they replace let go of where `release`, else kept held), and the
    /// rectangles of the picture changed since (left, top, width and height).
    ///
    /// # Errors
    /// A tile cannot be read or written.
    fn stage(&mut self, release: bool) -> Result<Vec<[f64; 4]>, PixelsError> {
        self.field_set.stage(
            &self.field.data,
            &self.store,
            &self.held,
            staged_field,
            release,
        )?;
        self.mask_set
            .stage(&self.freeze, &self.store, &self.held, staged_mask, release)?;
        Ok(self
            .changed
            .take()
            .map(|[x0, y0, x1, y1]| [x0, y0, x1 - x0, y1 - y0])
            .into_iter()
            .collect())
    }

    /// The stroke ended: what changed since the last staging staged, what that replaces kept held
    /// (the look shown names it until the commit lands), and what the stroke leaves.
    ///
    /// # Errors
    /// As [`Work::stage`].
    fn finish(mut self) -> Result<Finished, PixelsError> {
        self.stage(false)?;
        let field_changed = self.field_set.changed();
        let freeze_changed = self.mask_set.changed();
        // A freeze mask that the stroke changed or staged and that now holds nothing (no tile,
        // and a fill of 0: one of a fill of 255 without tiles holds the whole field) is none.
        let mask = &self.mask_set;
        let thawed = mask.working.tiles.is_empty() && mask.working.fill == 0;
        let freeze = if thawed && (freeze_changed || mask.staged) {
            None
        } else {
            mask.shown
        };
        let field = self
            .field_set
            .shown
            .unwrap_or_else(|| self.field_set.base.digest());
        Ok(Finished {
            left: Left {
                field,
                field_changed,
                freeze,
                freeze_changed,
            },
            held: self.held,
            field: self.field_set.working,
            freeze: self.mask_set.working,
        })
    }
}

/// What a stroke left as it ended: what its commit names, what holds what it staged, and its
/// field and freeze mask as it left them (what a stroke laid on it before it lands begins on).
struct Finished {
    left: Left,
    held: Arc<Held>,
    field: TileSet,
    freeze: TileSet,
}

/// The last stroke of the tool, kept while the look shown may name what it staged: what a stroke
/// begun before it lands is laid on.
struct Last {
    held: Arc<Held>,
    landing: Arc<Landing>,
    left: Left,
    field: TileSet,
    freeze: TileSet,
}

impl Last {
    /// The sets that a stroke laid on it begins on: the field and the freeze mask as it left them.
    fn base(&self) -> Base {
        Base {
            field: self.field.clone(),
            field_digest: Some(self.left.field),
            freeze: self.left.freeze.map(|digest| (self.freeze.clone(), digest)),
        }
    }
}

/// Where the dabs of a stroke go: along the pointer's path, `step` picture pixels apart (at least
/// [`LEAST_STEP`]), the first at the down.
#[derive(Clone, Debug, PartialEq)]
struct Trail {
    step: f64,
    /// The pointer's last point and its pressure; none before the first.
    last: Option<([f64; 2], f64)>,
    /// The centre of the last dab.
    dab: [f64; 2],
    /// How far the path has gone since the last dab.
    since: f64,
}

/// A dab placed: its centre, how far it is from the dab before (its movement, picture pixels),
/// and the pressure there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    centre: [f64; 2],
    delta: [f64; 2],
    pressure: f64,
}

impl Trail {
    /// A path of dabs `step` pixels apart.
    fn new(step: f64) -> Trail {
        Trail {
            step: if step.is_finite() {
                step.max(LEAST_STEP)
            } else {
                LEAST_STEP
            },
            last: None,
            dab: [0.0; 2],
            since: 0.0,
        }
    }

    /// The dabs that the pointer's going to `point`, pressed at `pressure`, places: of the first
    /// point, one at it, which moves nothing; of each after, those along the line from the last
    /// point to this one, each its movement from the dab before and the pressure where it lies. A
    /// point or a pressure that is no number places none.
    fn to(&mut self, point: [f64; 2], pressure: f64) -> Vec<Step> {
        if !point.iter().all(|value| value.is_finite()) || !pressure.is_finite() {
            return Vec::new();
        }
        let Some((from, from_pressure)) = self.last.replace((point, pressure)) else {
            self.dab = point;
            self.since = 0.0;
            return vec![Step {
                centre: point,
                delta: [0.0; 2],
                pressure,
            }];
        };
        let length = (point[0] - from[0]).hypot(point[1] - from[1]);
        if length <= 0.0 {
            return Vec::new();
        }
        let step = self.step.max(length / MOST_DABS);
        let mut placed = Vec::new();
        let mut along = step - self.since;
        while along <= length {
            let t = along / length;
            let centre = [
                from[0] + t * (point[0] - from[0]),
                from[1] + t * (point[1] - from[1]),
            ];
            placed.push(Step {
                centre,
                delta: [centre[0] - self.dab[0], centre[1] - self.dab[1]],
                pressure: from_pressure + t * (pressure - from_pressure),
            });
            self.dab = centre;
            along += step;
        }
        self.since = length - (along - step);
        placed
    }
}

/// What a pointer of the tool reads of its context (spec §7.9b `ToolContext`): the project as the
/// monitor has it, the pixel store, the look shown, the size of the picture, and the number that
/// grows with every pending look.
pub struct Seen<'a> {
    pub project: &'a Project,
    pub store: &'a Arc<Store>,
    pub look: &'a Look,
    pub picture: (u32, u32),
    pub serial: &'a mut u64,
}

impl<'a> Seen<'a> {
    /// What the tool reads of `context`.
    fn of(context: &'a mut ToolContext<'_>) -> Seen<'a> {
        // The still's stored size (spec §2): the framing's, less the rows that the legs add.
        let picture = Mapping::of(context).picture_size();
        Seen {
            project: context.project,
            store: context.store,
            look: context.look,
            picture,
            serial: &mut *context.serial,
        }
    }
}

/// A stroke under way.
struct Going {
    /// What its commit expects of its target, and whether the look shown puts in the layer that
    /// the stroke makes (not where it is laid on a stroke that made it, whose look has it).
    expected: Expected,
    insert: bool,
    /// The options of the tool as they were at the down.
    options: Options,
    /// The version of the photo at the down, the look that the pending look is made from (the
    /// current version's, or the look of the stroke it is laid on), and the target's place in the
    /// pending look.
    version: usize,
    look: Look,
    index: usize,
    /// The name of the layer that the stroke makes, where it makes one.
    name: String,
    trail: Trail,
    work: Work,
    staged_at: Option<Instant>,
    /// Whether the look shown last had the tint of the freeze mask.
    tinted: bool,
}

impl Going {
    /// The dabs that the pointer's going to `to` (picture pixels at the target's place), pressed
    /// at `pressure` (0 to 1), places, done.
    ///
    /// # Errors
    /// A tile under a dab cannot be read.
    fn along(&mut self, to: [f64; 2], pressure: f64) -> Result<(), PixelsError> {
        let options = self.options;
        for step in self.trail.to(to, pressure) {
            let dab = Dab {
                centre: step.centre,
                delta: step.delta,
                radius: options.size / 2.0,
                strength: (options.pressure * step.pressure * options.rate).clamp(0.0, 1.0),
                density: options.density,
            };
            self.work.dab(options.brush, &dab)?;
        }
        Ok(())
    }

    /// The content of the target as the look shown has it: the field and the freeze mask that
    /// the stroke names now.
    fn content(&self) -> LayerContent {
        let field = self
            .work
            .field_set
            .shown
            .unwrap_or_else(|| self.work.field_set.base.digest());
        LayerContent::Liquify {
            field: Hash(field.hex()),
            freeze: self.work.mask_set.shown.map(|digest| Hash(digest.hex())),
        }
    }

    /// The look shown while the stroke goes on: the look it began on, its target's content (or
    /// the layer that the stroke makes, in its place) as the stroke has it.
    fn showing(&self) -> Look {
        let mut look = self.look.clone();
        let content = self.content();
        if self.insert {
            with_made(&mut look.layers, made_layer(&self.name, content));
        } else if let Some(layer) = look.layers.get_mut(self.index) {
            layer.content = content;
        }
        look
    }

    /// The tint of the freeze mask that the look shown names, while it is shown.
    fn tint(&self) -> Option<Tint> {
        if !self.options.show_freeze {
            return None;
        }
        self.work.mask_set.shown.map(|digest| Tint {
            mask: Hash(digest.hex()),
            colour: TINT,
            alpha: TINT_ALPHA,
        })
    }

    /// The whole of the picture that the field covers (left, top, width and height): what a tint
    /// shown or taken away changes.
    fn whole(&self) -> [f64; 4] {
        let (columns, rows) = self.work.size();
        let cell = f64::from(self.work.field.cell);
        [
            0.0,
            0.0,
            f64::from(columns.saturating_sub(1)) * cell,
            f64::from(rows.saturating_sub(1)) * cell,
        ]
    }

    /// Whether it is time to stage it again.
    fn due(&self) -> bool {
        self.staged_at
            .is_none_or(|staged| staged.elapsed() >= UPDATES)
    }

    /// The stroke staged for the monitor to draw, `serial` grown: the look to show; or, where
    /// nothing changed and `always` is not set, the marks alone.
    ///
    /// # Errors
    /// A tile cannot be read or written.
    fn shown(&mut self, serial: &mut u64, always: bool) -> Result<Changed, PixelsError> {
        let mut dirty = self.work.stage(true)?;
        self.staged_at = Some(Instant::now());
        let tint = self.tint();
        if tint.is_some() != self.tinted {
            dirty.push(self.whole());
        }
        if dirty.is_empty() && !always {
            return Ok(Changed::Marks);
        }
        self.tinted = tint.is_some();
        *serial += 1;
        Ok(Changed::Pending {
            look: self.showing(),
            dirty,
            tint: None,
        })
    }
}

/// A stroke ended: what its commit checks, persists and applies, and what it tells of what it
/// leaves.
struct Ended {
    photo: String,
    name: String,
    version: usize,
    expected: Expected,
    landing: Arc<Landing>,
    left: Left,
    held: Arc<Held>,
}

impl Ended {
    /// Its commit (spec §7.6 step 3): off the monitor's thread its sets persisted and its one op
    /// built ([`finish_stroke`]), onto the layer it found, or, laid on a stroke not landed when it
    /// began, onto the layer that the project has once that one is applied (the commits of a
    /// binding are applied one after another), what it leaves told to its landing; then the
    /// photo's version and its target checked against the project under the lock ([`holds`]). It
    /// holds what the stroke staged until it is persisted.
    fn commit(self) -> Commit {
        let Ended {
            photo,
            name,
            version,
            expected,
            landing,
            left,
            held,
        } = self;
        let expected = Arc::new(expected);
        let (checked_photo, checked) = (photo.clone(), Arc::clone(&expected));
        let check = move |project: &Project| holds(project, &checked_photo, version, &checked);
        let finish = move |parts: &EngineParts| {
            let onto = expected.onto_known().unwrap_or_else(|| {
                let project = parts.state.blocking_lock().snapshot();
                onto_now(&project, &photo)
            });
            let before = expected.leaves().unwrap_or(Leaves::Nothing);
            let done = finish_stroke(&parts.pixels, &photo, &name, &onto, &left, before);
            if let Ok((_, leaves)) = &done {
                landing.put(leaves.clone());
            }
            // What it staged is let go of once it is persisted, where nothing else holds it.
            drop(held);
            done.map(|(ops, _)| ops)
        };
        Commit {
            finish: Box::new(finish),
            check: Box::new(check),
            staged: Vec::new(),
        }
    }
}

/// The liquify tool bound.
pub struct Liquifier {
    photo: String,
    /// The name of a liquify layer that it makes.
    name: String,
    options: Options,
    going: Option<Going>,
    /// The last stroke, kept while the look shown may still name what it staged.
    last: Option<Last>,
    /// Where the pointer was last on the picture: where the ring is drawn.
    ring: Option<[f64; 2]>,
}

/// The `liquify` tool of `spec`, its options merged over its defaults, on the photo of `context`.
/// Its target is found anew at each stroke ([`topmost`]).
///
/// # Errors
/// The kind is not `liquify` (`kind`); an option is not one of the tool's, or is out of its
/// bounds (`options`).
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    if spec.kind != "liquify" {
        return Err(refusal(
            "kind",
            format!("{} is not the liquify tool", spec.kind),
        ));
    }
    let options = Options::default().merged(&spec.options)?;
    Ok(Box::new(Liquifier::new(
        context.photo,
        spec.name.as_deref(),
        options,
    )))
}

/// The target of a stroke begun on `current`, the current version as the project has it, with its
/// place and the sets that the stroke begins on: the topmost liquify layer below the grade layer
/// and its sets; or, where there is none, the place where the layer that the stroke makes goes
/// and the empty field over the picture of `seen`.
///
/// # Errors
/// The target is locked (`layer_locked`); its sets cannot be read, or are not of a liquify layer's
/// format and size.
fn fresh(current: &Look, seen: &Seen<'_>) -> Result<(Target, usize, Base), ToolRefusal> {
    let Some((index, layer)) = topmost(&current.layers) else {
        return Ok((
            Target::Made,
            made_place(&current.layers),
            Base::made(seen.picture),
        ));
    };
    let name = if layer.name.is_empty() {
        &layer.id
    } else {
        &layer.name
    };
    if !layer.visible {
        return Err(refusal(
            "layer_hidden",
            format!("show liquify layer {name} first"),
        ));
    }
    if layer.locked {
        return Err(refusal(
            "layer_locked",
            format!("the liquify layer {name} is locked: unlock it to liquify"),
        ));
    }
    let LayerContent::Liquify { field, freeze } = &layer.content else {
        return Err(refusal(
            "layer_kind",
            format!("layer {} is not a liquify layer", layer.id),
        ));
    };
    let base = Base::of_layer(seen.store, field, freeze.as_ref())?;
    let target = Target::Layer {
        id: layer.id.clone(),
        content: layer.content.clone(),
    };
    Ok((target, index, base))
}

impl Liquifier {
    /// The tool on photo `photo`, the layers it makes named `name` (or `Liquify`), with `options`.
    #[must_use]
    pub fn new(photo: &str, name: Option<&str>, options: Options) -> Liquifier {
        let name = name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(LIQUIFY);
        Liquifier {
            photo: photo.to_owned(),
            name: name.chars().take(LONGEST_LABEL).collect(),
            options,
            going: None,
            last: None,
            ring: None,
        }
    }

    /// What `event` does (see the module): a press of the left button begins a stroke, a move
    /// takes it on, a release (or the loss of the pointer) ends it in its commit; anything else
    /// moves the ring alone. A stroke refused on the way ends.
    ///
    /// # Errors
    /// The target is locked or cannot be read, or a tile cannot be read or staged.
    pub fn event(
        &mut self,
        seen: &mut Seen<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        if event.at.iter().all(|value| value.is_finite()) {
            self.ring = Some(event.at);
        }
        let going = self.going.is_some();
        if !going {
            self.prune(seen.look);
        }
        let left = event.button == Some(Button::Left);
        // A drag that the window lost ends as if its button were let go.
        let ends = going && (left || event.kind == PointerKind::Cancel);
        let done = match event.kind {
            PointerKind::Down if left && !going => self.down(seen, event),
            PointerKind::Move if going => self.moved(seen, event),
            PointerKind::Up | PointerKind::Cancel if ends => self.up(),
            PointerKind::Wheel | PointerKind::Leave | PointerKind::Discard => Ok(Changed::Nothing),
            _ => Ok(Changed::Marks),
        };
        if done.is_err() {
            self.going = None;
        }
        done
    }

    /// The last stroke let go of where `look`, the look shown, names none of what it staged: it
    /// has landed and been drawn, or was refused.
    fn prune(&mut self, look: &Look) {
        if self
            .last
            .as_ref()
            .is_some_and(|last| !named_by(look, &last.held))
        {
            self.last = None;
        }
    }

    /// A stroke begun where the look shown has its target: laid on the last stroke, where the
    /// look shown is that one's and it has not landed (the topmost liquify layer below the grade
    /// layer of the look shown names what it staged); else on the current version of the photo as
    /// the project has it, its target the topmost liquify layer below the grade layer, or one to
    /// make (a look shown of another tool's stroke is not taken).
    ///
    /// # Errors
    /// The photo or its version is not there (`photo`); the target is locked (`layer_locked`);
    /// its sets cannot be read, or are not of a liquify layer's format and size.
    fn begin(&self, seen: &Seen<'_>) -> Result<Going, ToolRefusal> {
        let Some((version, current)) = version_of(seen.project, &self.photo) else {
            return Err(refusal(
                "photo",
                format!("the project has no current version of photo {}", self.photo),
            ));
        };
        let chained = self.last.as_ref().and_then(|last| {
            let (index, layer) = topmost(&seen.look.layers)?;
            names(&layer.content, &last.held).then_some((last, index))
        });
        let (expected, insert, look, index, base, before) = if let Some((last, index)) = chained {
            (
                Expected::After(Arc::clone(&last.landing)),
                false,
                seen.look.clone(),
                index,
                last.base(),
                Some(Arc::clone(&last.held)),
            )
        } else {
            let (target, index, base) = fresh(current, seen)?;
            let insert = target == Target::Made;
            (
                Expected::Was(target),
                insert,
                current.clone(),
                index,
                base,
                None,
            )
        };
        let options = self.options;
        Ok(Going {
            expected,
            insert,
            options,
            version,
            look,
            index,
            name: self.name.clone(),
            trail: Trail::new(SPACING * options.size / 2.0),
            work: Work::begin(Arc::clone(seen.store), base, before),
            staged_at: None,
            tinted: false,
        })
    }

    /// A stroke begun at `event`: its first dab, and the look it shows, at once.
    fn down(&mut self, seen: &mut Seen<'_>, event: &ToolEvent) -> Result<Changed, ToolRefusal> {
        let mut going = self.begin(seen)?;
        going
            .along(event.at_target, f64::from(event.pressure))
            .map_err(|error| pixels(&error))?;
        let changed = going
            .shown(seen.serial, true)
            .map_err(|error| pixels(&error))?;
        // The look shown is this stroke's now: the last one is held only by this one, where it
        // is laid on it.
        self.last = None;
        self.going = Some(going);
        Ok(changed)
    }

    /// The stroke under way taken on to `event`: shown at most every [`UPDATES`].
    fn moved(&mut self, seen: &mut Seen<'_>, event: &ToolEvent) -> Result<Changed, ToolRefusal> {
        let Some(going) = self.going.as_mut() else {
            return Ok(Changed::Marks);
        };
        going
            .along(event.at_target, f64::from(event.pressure))
            .map_err(|error| pixels(&error))?;
        if !going.due() {
            return Ok(Changed::Marks);
        }
        going
            .shown(seen.serial, false)
            .map_err(|error| pixels(&error))
    }

    /// The stroke under way ended, in its commit; nothing where none is under way.
    fn up(&mut self) -> Result<Changed, ToolRefusal> {
        Ok(self
            .end()?
            .map_or(Changed::Nothing, |ended| Changed::Commit(ended.commit())))
    }

    /// The stroke under way ended: kept as the last stroke while the look shown names what it
    /// staged (what a stroke begun before it lands is laid on), and what its commit needs; none
    /// where no stroke is under way.
    ///
    /// # Errors
    /// What it changed last cannot be staged.
    fn end(&mut self) -> Result<Option<Ended>, ToolRefusal> {
        let Some(going) = self.going.take() else {
            return Ok(None);
        };
        let Going {
            expected,
            version,
            name,
            work,
            ..
        } = going;
        let Finished {
            left,
            held,
            field,
            freeze,
        } = work.finish().map_err(|error| pixels(&error))?;
        let landing = Arc::new(Landing::default());
        self.last = Some(Last {
            held: Arc::clone(&held),
            landing: Arc::clone(&landing),
            left: left.clone(),
            field,
            freeze,
        });
        Ok(Some(Ended {
            photo: self.photo.clone(),
            name,
            version,
            expected,
            landing,
            left,
            held,
        }))
    }

    /// What `photo.tool.action` asks: Esc drops the stroke and what it staged (the monitor drops
    /// its pending look), Enter ends it in its commit, reset takes the options back to their
    /// defaults; the liquify tool has no source to clear.
    ///
    /// # Errors
    /// A stroke ended by Enter cannot be staged.
    pub fn act(&mut self, action: Action) -> Result<Changed, ToolRefusal> {
        match action {
            Action::Cancel => Ok(if self.going.take().is_some() {
                Changed::Marks
            } else {
                Changed::Nothing
            }),
            Action::Commit => self.up(),
            Action::Reset => {
                self.options = Options::default();
                Ok(Changed::Marks)
            }
            Action::ClearSource => Ok(Changed::Nothing),
        }
    }

    /// The ring of the brush where the pointer is, of its radius.
    fn ring_marks(&self) -> ToolMarks {
        let Some(at) = self.ring else {
            return ToolMarks::default();
        };
        ToolMarks {
            rings: vec![(at, self.options.size / 2.0)],
            ..ToolMarks::default()
        }
    }

    /// The current freeze mask, read without staging an edit or opening a stroke.
    fn freeze_tint(&self, look: &Look) -> Option<Tint> {
        if !self.options.show_freeze {
            return None;
        }
        let mask = if let Some(going) = &self.going {
            going.work.mask_set.shown.map(|digest| Hash(digest.hex()))
        } else {
            topmost(&look.layers).and_then(|(_, layer)| match &layer.content {
                LayerContent::Liquify { freeze, .. } => freeze.clone(),
                _ => None,
            })
        };
        mask.map(|mask| Tint {
            mask,
            colour: TINT,
            alpha: TINT_ALPHA,
        })
    }
}

impl Tool for Liquifier {
    fn repeat_at(&self) -> Option<Instant> {
        let going = self.going.as_ref()?;
        if matches!(going.options.brush, Brush::Forward | Brush::PushLeft) {
            return None;
        }
        let (_, pressure) = going.trail.last?;
        if pressure <= 0.0 || going.options.rate <= 0.0 {
            return None;
        }
        Some(going.staged_at? + UPDATES)
    }

    fn repeat(&mut self, context: &mut ToolContext<'_>) -> Result<Changed, ToolRefusal> {
        let Some(going) = &mut self.going else {
            return Ok(Changed::Marks);
        };
        let Some((centre, pressure)) = going.trail.last else {
            return Ok(Changed::Marks);
        };
        let options = going.options;
        let dab = Dab {
            centre,
            delta: [0.0; 2],
            radius: options.size / 2.0,
            strength: (options.pressure * pressure * options.rate).clamp(0.0, 1.0),
            density: options.density,
        };
        going.staged_at = Some(Instant::now());
        going
            .work
            .dab(options.brush, &dab)
            .map_err(|err| pixels(&err))?;
        going
            .shown(context.serial, false)
            .map_err(|err| pixels(&err))
    }

    fn settled(&mut self, context: &ToolContext<'_>) {
        self.prune(context.look);
    }

    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        let mut seen = Seen::of(context);
        self.event(&mut seen, event)
    }

    fn options(
        &mut self,
        _context: &mut ToolContext<'_>,
        options: &Value,
    ) -> Result<Changed, ToolRefusal> {
        self.options = self.options.merged(options)?;
        Ok(Changed::Marks)
    }

    fn action(
        &mut self,
        _context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        self.act(action)
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        self.ring_marks()
    }

    fn tint(&self, context: &ToolContext<'_>) -> Option<Tint> {
        self.freeze_tint(context.look)
    }

    fn cursor(&self) -> Cursor {
        Cursor::None
    }
}

#[cfg(test)]
mod tests {
    //! The liquify tool held to what it is: its options; its dabs a tenth of the radius apart along
    //! the drag; a forward stroke moving the content along the drag and folding nowhere, dragged
    //! back and forth as often as it goes; reconstruct taking the field towards no displacement,
    //! and smooth towards its blur, by the strength of one dab however many pass; the freeze mask
    //! holding a region, and thaw letting it go; the first stroke showing a new layer directly
    //! below the grade layer, naming its staged sets, its freeze mask tinted red while it is shown;
    //! one stroke one step, of `add_layer` and then of `set_layer`; a stroke begun before the one
    //! before lands laid on it and set on the layer that one made; the dirty rectangle covering
    //! the dab; a stroke refused as stale where its target changed meanwhile; the target found;
    //! Esc unstaging what a stroke staged; and the tool bound through its context, which needs a
    //! graphics card for its drawer: without one that test is skipped, as the compositor's are
    //! (`clavilux_compose::gpu_for_tests`).
    //!
    //! Bounds of these tests, guessed until they have run:
    //!
    //! | bound | of | value |
    //! |---|---|---|
    //! | `FOLD` | the least determinant of a field after a stroke below `LEAST` (guessed) | 1e-3 |
    //! | `MOVED` | pixels that a forward drag moves the content near its end (guessed) | 1.0 |
    //! | `FREE` | pixels that a drag moves the content beside a frozen region (guessed) | 0.1 |
    //! | `PEAK` | pixels that smoothing lowers the peak of a bump of 4 (guessed) | 0.1 |

    use std::path::Path;
    use std::sync::Arc;

    use clavilux_model::grade::Composite;
    use clavilux_model::layers::{Affine, Hash, Layer, LayerContent, FIELD_CELL};
    use clavilux_model::{History, Look, Op, Project};
    use clavilux_pixels::{
        read_field, write_field, Digest, Format, Kind as Stored, Plane, Rect, Store, TileSet,
    };
    use clavilux_view::{Button, Cursor, PointerKind};
    use clavilux_warp::brush::{Brush, Dab};
    use clavilux_warp::jacobian;
    use serde_json::{json, Value};

    use super::{
        brush_named, finish_stroke, holds, onto_now, samples_over, Base, Ended, Expected, Landing,
        Leaves, Liquifier, Onto, Options, Seen, Step, Target, Trail, Work, LEAST, LIQUIFY, SPACING,
    };
    use crate::photo::geometry::{Dihedral, Framing};
    use crate::photo::tools::{
        Action, Changed, Paint, ToolContext, ToolEvent, ToolRefusal, ToolSpec,
    };

    const FOLD: f64 = 1e-3;
    const MOVED: f32 = 1.0;
    const FREE: f32 = 0.1;
    const PEAK: f32 = 0.1;

    fn store() -> Arc<Store> {
        Arc::new(Store::in_memory())
    }

    fn digest(hash: &Hash) -> Digest {
        Digest::parse(&hash.0).expect("a digest")
    }

    /// A hash of the store's shape, made of `digit`, that names nothing.
    fn hash(digit: char) -> Hash {
        Hash(digit.to_string().repeat(64))
    }

    /// A place among samples as a float.
    #[allow(clippy::cast_precision_loss, reason = "a place among 17 samples")]
    fn float(place: u32) -> f32 {
        place as f32
    }

    /// A field over a picture of 64 × 64, its corner sample `(column, row)` displaced by `by`,
    /// stored.
    fn field_set(store: &Store, by: &dyn Fn(u32, u32) -> [f32; 2]) -> Hash {
        let (columns, rows) = samples_over((64, 64));
        let mut plane = Plane::new(columns, rows, [0.0_f32; 2]);
        for row in 0..rows {
            for column in 0..columns {
                *plane.at_mut(column, row) = by(column, row);
            }
        }
        let set = write_field(
            store,
            &TileSet::new(Format::Rg16f, columns, rows, FIELD_CELL),
            (0, 0),
            &plane,
            true,
        )
        .unwrap();
        Hash(store.put_set(&set).unwrap().hex())
    }

    /// The displacement of the field that `hash` names at its corner sample `(column, row)`.
    fn sample_of(store: &Store, hash: &Hash, (column, row): (i64, i64)) -> [f32; 2] {
        let set = store.set(&digest(hash)).unwrap();
        let rect = Rect {
            x0: column,
            y0: row,
            x1: column + 1,
            y1: row + 1,
        };
        read_field(store, &set, rect).unwrap().data[0]
    }

    fn layer(id: &str, content: LayerContent) -> Layer {
        Layer {
            id: id.into(),
            name: String::new(),
            content,
            opacity: 1.0,
            blend: Composite::Normal,
            visible: true,
            locked: false,
            mask: None,
        }
    }

    fn grade() -> Layer {
        layer("grade", LayerContent::Grade)
    }

    fn liquify(field: &Hash) -> LayerContent {
        LayerContent::Liquify {
            field: field.clone(),
            freeze: None,
        }
    }

    fn look_of(layers: Vec<Layer>) -> Look {
        Look {
            layers,
            ..Look::new("Original")
        }
    }

    /// A project whose photo `p1`, of a still of 64 × 64, has `look` as its current version.
    fn project_of(look: Look) -> Project {
        let mut project = crate::photo::tests::project(Path::new("unused.png"), (64, 64), 0, false);
        let photo = project
            .photos
            .iter_mut()
            .find(|photo| photo.id == "p1")
            .expect("the photo");
        *photo.current_mut().expect("a version") = look;
        project
    }

    /// The current version of photo `p1` of `project`.
    fn current(project: &Project) -> &Look {
        let photo = project
            .photos
            .iter()
            .find(|photo| photo.id == "p1")
            .expect("the photo");
        photo.current().expect("a version")
    }

    /// A pointer of `kind` at `at`, of the left button where it presses or lets go, at every place
    /// of the picture alike.
    fn event(kind: PointerKind, at: [f64; 2]) -> ToolEvent {
        ToolEvent {
            kind,
            output: at,
            at,
            at_target: at,
            on_layer: at,
            pressure: 1.0,
            tilt: [0.0; 2],
            eraser: false,
            button: matches!(kind, PointerKind::Down | PointerKind::Up).then_some(Button::Left),
            shift: false,
            ctrl: false,
            alt: false,
            clicks: u8::from(kind == PointerKind::Down),
        }
    }

    /// A dab at `centre` that moves nothing, of `radius`, `strength` and `density`.
    fn still(centre: [f64; 2], radius: f64, strength: f64, density: f64) -> Dab {
        Dab {
            centre,
            delta: [0.0; 2],
            radius,
            strength,
            density,
        }
    }

    /// The dabs of `brush` along `points`, a tenth of `radius` apart, each of `strength` and
    /// `density`, done to `work`.
    fn stroke(
        work: &mut Work,
        brush: Brush,
        points: &[[f64; 2]],
        radius: f64,
        strength: f64,
        density: f64,
    ) {
        let mut trail = Trail::new(SPACING * radius);
        for point in points {
            for step in trail.to(*point, 1.0) {
                let dab = Dab {
                    centre: step.centre,
                    delta: step.delta,
                    radius,
                    strength,
                    density,
                };
                work.dab(brush, &dab).unwrap();
            }
        }
    }

    /// The target of a stroke that `tool` begins on photo `p1` of a project whose current version
    /// is `look`, the target's place, and the look that the stroke shows first.
    fn begun(
        tool: &Liquifier,
        store: &Arc<Store>,
        look: Look,
    ) -> Result<(Target, usize, Look), ToolRefusal> {
        let project = project_of(look);
        let look = current(&project).clone();
        let mut serial = 0;
        let seen = Seen {
            project: &project,
            store,
            look: &look,
            picture: (64, 64),
            serial: &mut serial,
        };
        let going = tool.begin(&seen)?;
        let shown = going.showing();
        let Expected::Was(target) = going.expected else {
            panic!("a stroke begun on the project");
        };
        Ok((target, going.index, shown))
    }

    /// What the commit of `ended` applies, as its `finish` works it out where the engine's project
    /// is `project` (in which the layer of a stroke laid on the one before is found): its ops,
    /// what it leaves told to its landing.
    fn landed(store: &Store, ended: &Ended, project: &Project) -> Vec<Value> {
        let onto = ended
            .expected
            .onto_known()
            .unwrap_or_else(|| onto_now(project, "p1"));
        let before = ended
            .expected
            .leaves()
            .expect("the stroke before has landed");
        let (ops, leaves) =
            finish_stroke(store, "p1", &ended.name, &onto, &ended.left, before).unwrap();
        ended.landing.put(leaves);
        ops
    }

    #[test]
    fn options_merge_what_is_given_and_refuse_what_is_not_an_option_or_out_of_its_bounds() {
        let defaults = Options::default();
        assert_eq!(defaults.brush, Brush::Forward);
        assert!((defaults.size - 100.0).abs() < 1e-12 && (defaults.rate - 0.8).abs() < 1e-12);
        assert!((defaults.density - 0.5).abs() < 1e-12 && (defaults.pressure - 0.5).abs() < 1e-12);
        assert!(defaults.show_freeze);
        let merged = defaults
            .merged(&json!({"brush": "twirl_ccw", "size": 40, "show_freeze": false}))
            .unwrap();
        assert_eq!(merged.brush, Brush::TwirlCcw);
        assert!((merged.size - 40.0).abs() < 1e-12 && !merged.show_freeze);
        assert!((merged.density - 0.5).abs() < 1e-12);
        assert_eq!(defaults.merged(&Value::Null).unwrap(), defaults);
        for wrong in [
            json!({"brush": "smudge"}),
            json!({"size": 0}),
            json!({"size": 6000}),
            json!({"density": 1.5}),
            json!({"pressure": -0.1}),
            json!({"rate": "fast"}),
            json!({"hardness": 0.5}),
            json!([1]),
        ] {
            assert_eq!(
                defaults.merged(&wrong).map_err(|refusal| refusal.reason),
                Err("options"),
                "{wrong}"
            );
        }
        for name in [
            "forward",
            "reconstruct",
            "smooth",
            "twirl_cw",
            "twirl_ccw",
            "pucker",
            "bloat",
            "push_left",
            "freeze",
            "thaw",
        ] {
            assert!(brush_named(name).is_some(), "{name}");
        }
        assert_eq!(brush_named("Forward"), None);
    }

    #[test]
    fn a_field_has_a_corner_sample_every_four_pixels_and_one_more_each_way() {
        assert_eq!(samples_over((64, 48)), (17, 13));
        assert_eq!(samples_over((65, 1)), (18, 2));
    }

    #[test]
    fn dabs_are_placed_a_tenth_of_the_radius_apart_along_the_drag_each_with_its_movement() {
        let mut trail = Trail::new(SPACING * 50.0);
        let first = Step {
            centre: [10.0, 10.0],
            delta: [0.0; 2],
            pressure: 1.0,
        };
        assert_eq!(trail.to([10.0, 10.0], 1.0), vec![first]);
        let next = trail.to([22.0, 10.0], 0.5);
        assert_eq!(next.len(), 2, "{next:?}");
        assert!(
            (next[0].centre[0] - 15.0).abs() < 1e-9 && (next[1].centre[0] - 20.0).abs() < 1e-9,
            "{next:?}"
        );
        assert!(
            (next[0].delta[0] - 5.0).abs() < 1e-9 && next[0].delta[1].abs() < 1e-9,
            "{next:?}"
        );
        assert!(next[1].pressure < next[0].pressure && next[0].pressure < 1.0);
        // The spacing goes on across points: the next dab five pixels past the last.
        let last = trail.to([26.0, 10.0], 0.5);
        assert_eq!(last.len(), 1, "{last:?}");
        assert!((last[0].centre[0] - 25.0).abs() < 1e-9, "{last:?}");
        // A point of no number places none; a tiny brush keeps a quarter of a pixel between dabs.
        assert_eq!(trail.to([f64::NAN, 0.0], 1.0), Vec::<Step>::new());
        let mut tiny = Trail::new(SPACING * 0.5);
        tiny.to([0.0, 0.0], 1.0);
        assert_eq!(tiny.to([1.0, 0.0], 1.0).len(), 4);
    }

    #[test]
    fn a_forward_stroke_moves_content_along_the_drag_and_never_folds() {
        let store = store();
        let mut work = Work::begin(Arc::clone(&store), Base::made((64, 64)), None);
        stroke(
            &mut work,
            Brush::Forward,
            &[[20.0, 32.0], [44.0, 32.0]],
            8.0,
            1.0,
            1.0,
        );
        // Near the end of the drag the layer shows what was behind it along the drag: the content
        // followed the brush to the right, and neither up nor down.
        let moved = work.field.data.at(10, 8);
        assert!(moved[0] < -MOVED, "{moved:?}");
        assert!(moved[1].abs() < 1e-3, "{moved:?}");
        // Ahead of the brush and above its path, nothing moved.
        assert_eq!(work.field.data.at(15, 8), [0.0, 0.0]);
        assert_eq!(work.field.data.at(10, 2), [0.0, 0.0]);
        let least = jacobian::least(&work.field);
        assert!(least >= LEAST - FOLD, "{least}");
        // Dragged back and forth at full strength, again and again, it folds nowhere either.
        let zigzag: Vec<[f64; 2]> = (0..12)
            .map(|turn| {
                if turn % 2 == 0 {
                    [8.0, 32.0]
                } else {
                    [56.0, 32.0]
                }
            })
            .collect();
        stroke(&mut work, Brush::Forward, &zigzag, 12.0, 1.0, 1.0);
        let least = jacobian::least(&work.field);
        assert!(least >= LEAST - FOLD, "{least}");
    }

    #[test]
    fn reconstruct_takes_the_field_towards_zero_by_its_strength_once_a_stroke_however_many_dabs() {
        let store = store();
        let field = field_set(&store, &|_, _| [6.0, -4.0]);
        let mut work = Work::begin(
            Arc::clone(&store),
            Base::of_layer(&store, &field, None).unwrap(),
            None,
        );
        // Ten dabs at one place, at half strength: its centre half way to no displacement, as one
        // dab takes it.
        for _ in 0..10 {
            work.dab(Brush::Reconstruct, &still([32.0, 32.0], 16.0, 0.5, 1.0))
                .unwrap();
        }
        assert_eq!(work.field.data.at(8, 8), [3.0, -2.0]);
        // At the edge of its disc and beyond, as it was.
        assert_eq!(work.field.data.at(12, 8), [6.0, -4.0]);
        assert_eq!(work.field.data.at(0, 0), [6.0, -4.0]);
        // The next stroke goes on from there, half way again.
        let finished = work.finish().unwrap();
        let left = &finished.left;
        assert!(left.field_changed && !left.freeze_changed);
        let real = store.persist_set(&left.field).unwrap();
        let mut again = Work::begin(
            Arc::clone(&store),
            Base::of_layer(&store, &Hash(real.hex()), None).unwrap(),
            None,
        );
        again
            .dab(Brush::Reconstruct, &still([32.0, 32.0], 16.0, 0.5, 1.0))
            .unwrap();
        assert_eq!(again.field.data.at(8, 8), [1.5, -1.0]);
    }

    #[test]
    fn smooth_takes_the_field_towards_its_blur_as_the_stroke_found_it_however_many_dabs() {
        let store = store();
        let bump = |column: u32, row: u32| {
            let (across, down) = (float(column) - 8.0, float(row) - 8.0);
            [4.0 * (-(across * across + down * down) / 8.0).exp(), 0.0]
        };
        let field = field_set(&store, &bump);
        let dab = still([32.0, 32.0], 20.0, 1.0, 0.0);
        let mut once = Work::begin(
            Arc::clone(&store),
            Base::of_layer(&store, &field, None).unwrap(),
            None,
        );
        once.dab(Brush::Smooth, &dab).unwrap();
        let mut often = Work::begin(
            Arc::clone(&store),
            Base::of_layer(&store, &field, None).unwrap(),
            None,
        );
        for _ in 0..8 {
            often.dab(Brush::Smooth, &dab).unwrap();
        }
        let peak = once.field.data.at(8, 8)[0];
        assert!(peak < 4.0 - PEAK && peak > 0.0, "{peak}");
        assert_eq!(once.field.data, often.field.data);
    }

    #[test]
    fn freeze_holds_a_region_against_a_forward_stroke() {
        let store = store();
        let mut work = Work::begin(Arc::clone(&store), Base::made((64, 64)), None);
        work.dab(Brush::Freeze, &still([32.0, 32.0], 16.0, 1.0, 0.0))
            .unwrap();
        assert_eq!(work.freeze.at(8, 8), 255);
        // At zero density the inner quarter is solid. Halfway out the
        // smooth falloff leaves 20/27 of the mask, rounded to 189.
        assert_eq!(work.freeze.at(7, 8), 255);
        assert_eq!(work.freeze.at(10, 8), 189);
        assert_eq!(work.freeze.at(3, 8), 0);
        stroke(
            &mut work,
            Brush::Forward,
            &[[4.0, 32.0], [60.0, 32.0]],
            8.0,
            1.0,
            1.0,
        );
        // Frozen, the field is held where it was; beside the freeze mask the content followed the
        // brush.
        assert_eq!(work.field.data.at(8, 8), [0.0, 0.0]);
        assert_eq!(work.field.data.at(7, 8), [0.0, 0.0]);
        let free = work.field.data.at(3, 8);
        assert!(free[0] < -FREE, "{free:?}");
        let least = jacobian::least(&work.field);
        assert!(least >= LEAST - FOLD, "{least}");
    }

    #[test]
    fn thaw_releases_a_frozen_region() {
        let store = store();
        let mut work = Work::begin(Arc::clone(&store), Base::made((64, 64)), None);
        let disc = still([32.0, 32.0], 12.0, 1.0, 0.0);
        work.dab(Brush::Freeze, &disc).unwrap();
        work.dab(Brush::Thaw, &disc).unwrap();
        assert_eq!(work.freeze.at(8, 8), 0);
        // The soft edge has been partially thawed. Cover the entire original
        // disc with the full-strength inner quarter to clear the remainder.
        assert!(work.freeze.at(10, 8) > 0);
        work.dab(Brush::Thaw, &still([32.0, 32.0], 48.0, 1.0, 0.0))
            .unwrap();
        assert_eq!(work.freeze.at(10, 8), 0);
        stroke(
            &mut work,
            Brush::Forward,
            &[[16.0, 32.0], [44.0, 32.0]],
            8.0,
            1.0,
            1.0,
        );
        let moved = work.field.data.at(8, 8);
        assert!(moved[0] < -FREE, "{moved:?}");
        // Frozen and thawed in one stroke, the layer still has no freeze mask.
        let finished = work.finish().unwrap();
        assert!(finished.left.field_changed && !finished.left.freeze_changed);
        assert_eq!(finished.left.freeze, None);
    }

    #[test]
    fn a_first_stroke_shows_a_layer_made_below_the_grade_layer_its_sets_staged_and_its_freeze_mask_tinted(
    ) {
        let store = store();
        let project = project_of(Look::new("Original"));
        let look = current(&project).clone();
        let options = Options {
            brush: Brush::Freeze,
            size: 24.0,
            ..Options::default()
        };
        let mut tool = Liquifier::new("p1", None, options);
        let mut serial = 0;
        let mut seen = Seen {
            project: &project,
            store: &store,
            look: &look,
            picture: (64, 64),
            serial: &mut serial,
        };
        let down = event(PointerKind::Down, [32.0, 32.0]);
        let Changed::Pending {
            look: shown,
            dirty,
            tint,
        } = tool.event(&mut seen, &down).unwrap()
        else {
            panic!("a pending look");
        };
        // The stack shown: the layer made, then the grade layer.
        assert_eq!(shown.layers.len(), 2);
        assert_eq!(shown.layers[1].content, LayerContent::Grade);
        assert_eq!(shown.layers[0].name, LIQUIFY);
        assert_eq!(shown.layers[0].id, "");
        let LayerContent::Liquify { field, freeze } = &shown.layers[0].content else {
            panic!("a liquify layer");
        };
        assert!(digest(field).is_provisional());
        let freeze = freeze.as_ref().expect("the freeze mask painted");
        assert!(digest(freeze).is_provisional());
        assert_eq!(tint, None, "the tint belongs to the binding, not the edit");
        let tint = tool.freeze_tint(&shown).expect("the freeze mask tinted");
        assert_eq!(&tint.mask, freeze);
        assert_eq!((tint.colour, tint.alpha), ([1.0, 0.0, 0.0], 0.5));
        // A tint shown for the first time is drawn over the whole picture.
        assert!(
            dirty.iter().any(|rect| rect[2] >= 64.0 && rect[3] >= 64.0),
            "{dirty:?}"
        );
        // Without show_freeze, no tint; a name given names the layer made.
        let hidden = Options {
            show_freeze: false,
            ..options
        };
        let mut plain = Liquifier::new("p1", Some("Verflüssigen"), hidden);
        let Changed::Pending {
            look: shown, tint, ..
        } = plain.event(&mut seen, &down).unwrap()
        else {
            panic!("a pending look");
        };
        assert_eq!(tint, None);
        assert_eq!(shown.layers[0].name, "Verflüssigen");
        assert!(serial >= 2);
    }

    #[test]
    fn one_stroke_is_one_step_of_one_add_layer_and_the_next_one_of_one_set_layer() {
        let store = store();
        let project = project_of(Look::new("Original"));
        let mut history = History::new(project.clone());
        let options = Options {
            brush: Brush::TwirlCw,
            size: 20.0,
            ..Options::default()
        };
        let mut tool = Liquifier::new("p1", None, options);
        let look = current(&project).clone();
        let mut serial = 0;
        let mut seen = Seen {
            project: &project,
            store: &store,
            look: &look,
            picture: (64, 64),
            serial: &mut serial,
        };
        tool.event(&mut seen, &event(PointerKind::Down, [30.0, 30.0]))
            .unwrap();
        tool.event(&mut seen, &event(PointerKind::Move, [36.0, 30.0]))
            .unwrap();
        let ended = tool.end().unwrap().expect("a stroke");
        assert!(holds(&project, "p1", 0, &ended.expected));
        let ops = landed(&store, &ended, &project);
        assert_eq!(ops.len(), 1, "{ops:?}");
        assert_eq!(ops[0]["op"], "add_layer");
        let op: Op = serde_json::from_value(ops[0].clone()).unwrap();
        history.apply(vec![op], "desktop").unwrap();
        let made = current(history.project()).clone();
        assert_eq!(made.layers.len(), 2);
        assert_eq!(made.layers[0].name, LIQUIFY);
        let LayerContent::Liquify { field, freeze } = &made.layers[0].content else {
            panic!("a liquify layer");
        };
        assert_eq!(*freeze, None);
        assert!(!digest(field).is_provisional() && store.has(Stored::Set, &digest(field)));
        // Undone, the version is as it was, with no layers; redone, it has the layer again.
        history.undo("desktop").expect("a step").unwrap();
        assert_eq!(current(history.project()).layers, Vec::<Layer>::new());
        assert!(!history.can_undo());
        history.redo("desktop").expect("a step").unwrap();
        // The next stroke, on the layer made, is one set_layer of its content.
        let now = history.project().clone();
        let look = current(&now).clone();
        let mut seen = Seen {
            project: &now,
            store: &store,
            look: &look,
            picture: (64, 64),
            serial: &mut serial,
        };
        tool.event(&mut seen, &event(PointerKind::Down, [30.0, 30.0]))
            .unwrap();
        let ended = tool.end().unwrap().expect("a stroke");
        assert!(matches!(
            ended.expected,
            Expected::Was(Target::Layer { .. })
        ));
        let ops = landed(&store, &ended, &now);
        assert_eq!(ops.len(), 1, "{ops:?}");
        assert_eq!(ops[0]["op"], "set_layer");
        assert_eq!(ops[0]["layer"], json!(made.layers[0].id));
        let op: Op = serde_json::from_value(ops[0].clone()).unwrap();
        history.apply(vec![op], "desktop").unwrap();
        assert_ne!(
            current(history.project()).layers[0].content,
            made.layers[0].content
        );
        history.undo("desktop").expect("a step").unwrap();
        assert_eq!(
            current(history.project()).layers[0].content,
            made.layers[0].content
        );
    }

    #[test]
    fn a_stroke_begun_before_the_one_before_lands_is_laid_on_it_and_set_on_the_layer_it_makes() {
        let store = store();
        let project = project_of(Look::new("Original"));
        let mut history = History::new(project.clone());
        let look = current(&project).clone();
        let options = Options {
            brush: Brush::TwirlCw,
            size: 20.0,
            ..Options::default()
        };
        let mut tool = Liquifier::new("p1", None, options);
        let mut serial = 0;
        // The first stroke makes the layer; the monitor shows its look while it is applied.
        let mut seen = Seen {
            project: &project,
            store: &store,
            look: &look,
            picture: (64, 64),
            serial: &mut serial,
        };
        let down = event(PointerKind::Down, [24.0, 24.0]);
        let Changed::Pending { look: first, .. } = tool.event(&mut seen, &down).unwrap() else {
            panic!("a pending look");
        };
        let ended = tool.end().unwrap().expect("a stroke");
        // The second begins on that look before the first lands: laid on it, in the layer made.
        let mut seen = Seen {
            project: &project,
            store: &store,
            look: &first,
            picture: (64, 64),
            serial: &mut serial,
        };
        let down = event(PointerKind::Down, [40.0, 40.0]);
        let Changed::Pending { look: second, .. } = tool.event(&mut seen, &down).unwrap() else {
            panic!("a pending look");
        };
        assert_eq!(second.layers.len(), 2);
        let LayerContent::Liquify { field, .. } = &second.layers[0].content else {
            panic!("a liquify layer");
        };
        assert!(
            sample_of(&store, field, (7, 6))[1].abs() > 0.01,
            "the first twirl"
        );
        assert!(
            sample_of(&store, field, (11, 10))[1].abs() > 0.01,
            "the second"
        );
        let laid = tool.end().unwrap().expect("a stroke");
        assert!(matches!(laid.expected, Expected::After(_)));
        // Until the first has landed, the second holds against nothing.
        assert!(!holds(&project, "p1", 0, &laid.expected));
        let ops = landed(&store, &ended, &project);
        let op: Op = serde_json::from_value(ops[0].clone()).unwrap();
        history.apply(vec![op], "desktop").unwrap();
        drop(ended);
        // Then it is one set_layer on the layer that the first made, as the project has it now.
        let now = history.project().clone();
        assert!(holds(&now, "p1", 0, &laid.expected));
        let made = current(&now).layers[0].id.clone();
        assert_eq!(onto_now(&now, "p1"), Onto::Layer(made.clone()));
        let ops = landed(&store, &laid, &now);
        assert_eq!(ops.len(), 1, "{ops:?}");
        assert_eq!(ops[0]["op"], "set_layer");
        assert_eq!(ops[0]["layer"], json!(made));
        let op: Op = serde_json::from_value(ops[0].clone()).unwrap();
        history.apply(vec![op], "desktop").unwrap();
        let LayerContent::Liquify { field, .. } = &current(history.project()).layers[0].content
        else {
            panic!("a liquify layer");
        };
        assert!(!digest(field).is_provisional());
        assert!(sample_of(&store, field, (7, 6))[1].abs() > 0.01);
        assert!(sample_of(&store, field, (11, 10))[1].abs() > 0.01);
    }

    #[test]
    fn the_dirty_rectangle_of_a_staging_covers_the_dab_and_nothing_new_stages_nothing() {
        let store = store();
        let mut work = Work::begin(Arc::clone(&store), Base::made((64, 64)), None);
        work.dab(Brush::TwirlCw, &still([30.0, 26.0], 10.0, 1.0, 0.5))
            .unwrap();
        let dirty = work.stage(true).unwrap();
        assert_eq!(dirty.len(), 1, "{dirty:?}");
        let [x, y, width, height] = dirty[0];
        assert!(
            x <= 20.0 && y <= 16.0 && x + width >= 40.0 && y + height >= 36.0,
            "{dirty:?}"
        );
        assert!(work.field_set.staged && work.field_set.changed());
        let shown = work.field_set.shown;
        assert_eq!(work.stage(true).unwrap(), Vec::<[f64; 4]>::new());
        assert_eq!(work.field_set.shown, shown);
    }

    #[test]
    fn a_stroke_whose_target_changed_meanwhile_is_stale() {
        let store = store();
        let field = field_set(&store, &|_, _| [0.0; 2]);
        let content = liquify(&field);
        let target = Expected::Was(Target::Layer {
            id: "y1".into(),
            content: content.clone(),
        });
        let project = project_of(look_of(vec![layer("y1", content.clone()), grade()]));
        assert!(holds(&project, "p1", 0, &target));
        // Another version current, or another photo.
        assert!(!holds(&project, "p1", 1, &target));
        assert!(!holds(&project, "p9", 0, &target));
        // Its field changed by another, the layer locked, another liquify layer above it, or none.
        let changed = project_of(look_of(vec![layer("y1", liquify(&hash('b'))), grade()]));
        assert!(!holds(&changed, "p1", 0, &target));
        let locked = project_of(look_of(vec![
            Layer {
                locked: true,
                ..layer("y1", content.clone())
            },
            grade(),
        ]));
        assert!(!holds(&locked, "p1", 0, &target));
        let above = project_of(look_of(vec![
            layer("y1", content.clone()),
            layer("y2", content.clone()),
            grade(),
        ]));
        assert!(!holds(&above, "p1", 0, &target));
        let empty = project_of(Look::new("Original"));
        assert!(!holds(&empty, "p1", 0, &target));
        // A layer to make: stale where one is there now.
        let made = Expected::Was(Target::Made);
        assert!(holds(&empty, "p1", 0, &made));
        assert!(!holds(&project, "p1", 0, &made));
        // Laid on a stroke not landed: stale until that one's commit has run, then as it leaves
        // the layer, whatever its id.
        let landing = Arc::new(Landing::default());
        let after = Expected::After(Arc::clone(&landing));
        assert!(!holds(&project, "p1", 0, &after));
        landing.put(Leaves::Content(content));
        assert!(holds(&project, "p1", 0, &after) && holds(&above, "p1", 0, &after));
        assert!(!holds(&changed, "p1", 0, &after) && !holds(&empty, "p1", 0, &after));
        landing.put(Leaves::Nothing);
        assert!(holds(&empty, "p1", 0, &after) && !holds(&project, "p1", 0, &after));
    }

    #[test]
    fn the_target_is_the_topmost_liquify_layer_below_the_grade_layer_and_one_made_goes_directly_below_it(
    ) {
        let store = store();
        let field = field_set(&store, &|_, _| [0.0; 2]);
        let pixels = LayerContent::Pixel {
            pixels: hash('3'),
            transform: Affine::IDENTITY,
            retouch: false,
            generated: false,
        };
        let tool = Liquifier::new("p1", None, Options::default());
        // Of two below the grade layer, the upper.
        let lower = layer("y1", liquify(&field));
        let upper = layer("y2", liquify(&field));
        let stack = vec![
            lower.clone(),
            upper.clone(),
            grade(),
            layer("y3", pixels.clone()),
        ];
        let (target, index, _) = begun(&tool, &store, look_of(stack)).unwrap();
        let wanted = Target::Layer {
            id: "y2".into(),
            content: upper.content.clone(),
        };
        assert_eq!((target, index), (wanted, 1));
        // None: one made directly below the grade layer, above what is below it.
        let (target, index, shown) =
            begun(&tool, &store, look_of(vec![layer("y4", pixels), grade()])).unwrap();
        assert_eq!((target, index), (Target::Made, 1));
        assert_eq!(shown.layers.len(), 3);
        assert!(matches!(
            shown.layers[1].content,
            LayerContent::Liquify { .. }
        ));
        assert_eq!(shown.layers[2].content, LayerContent::Grade);
        // An empty stack: the layer made, and the grade layer above it.
        let (target, index, shown) = begun(&tool, &store, Look::new("Original")).unwrap();
        assert_eq!((target, index), (Target::Made, 0));
        assert_eq!(shown.layers.len(), 2);
        assert!(matches!(
            shown.layers[0].content,
            LayerContent::Liquify { .. }
        ));
        assert_eq!(shown.layers[1].content, LayerContent::Grade);
        // The topmost locked: refused, nothing made.
        let locked = Layer {
            locked: true,
            ..upper
        };
        let refused = begun(&tool, &store, look_of(vec![lower, locked, grade()]));
        assert_eq!(
            refused.err().map(|refusal| refusal.reason),
            Some("layer_locked")
        );
    }

    #[test]
    fn esc_drops_the_stroke_and_unstages_what_it_staged() {
        let store = store();
        let project = project_of(Look::new("Original"));
        let look = current(&project).clone();
        let mut serial = 0;
        let mut seen = Seen {
            project: &project,
            store: &store,
            look: &look,
            picture: (64, 64),
            serial: &mut serial,
        };
        let options = Options {
            brush: Brush::Bloat,
            ..Options::default()
        };
        let mut tool = Liquifier::new("p1", None, options);
        let down = tool
            .event(&mut seen, &event(PointerKind::Down, [30.0, 30.0]))
            .unwrap();
        assert!(matches!(down, Changed::Pending { .. }));
        tool.event(&mut seen, &event(PointerKind::Move, [40.0, 30.0]))
            .unwrap();
        assert!(store.staging());
        assert!(matches!(tool.act(Action::Cancel).unwrap(), Changed::Marks));
        assert!(!store.staging());
        // Nothing to drop now, and the release that follows commits nothing.
        assert!(matches!(
            tool.act(Action::Cancel).unwrap(),
            Changed::Nothing
        ));
        let up = tool
            .event(&mut seen, &event(PointerKind::Up, [40.0, 30.0]))
            .unwrap();
        assert!(matches!(up, Changed::Marks));
        // The ring follows the pointer, of the brush's radius.
        assert_eq!(tool.ring_marks().rings, vec![([40.0, 30.0], 50.0)]);
    }

    #[test]
    fn the_tool_bound_through_its_context_shows_a_pending_look_and_commits_once() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let store = store();
        let look = Look::new("Original");
        let project = Arc::new(project_of(look.clone()));
        let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
        let framing = Framing::new((64, 64), Dihedral::IDENTITY, &look.frame);
        let mut serial = 0;
        let mut context = ToolContext {
            photo: "p1",
            project: &project,
            revision: 1,
            look: &look,
            store: &store,
            drawer: &mut drawer,
            framing: &framing,
            legs: None,
            device_per_picture: 1.0,
            serial: &mut serial,
        };
        let spec = ToolSpec {
            kind: "liquify".into(),
            layer: None,
            paint: Paint::Pixels,
            name: None,
            options: json!({"brush": "pucker", "size": 24}),
        };
        let mut tool = crate::photo::tools::make(&spec, &mut context).unwrap();
        assert_eq!(tool.cursor(), Cursor::None);
        let down = event(PointerKind::Down, [32.0, 32.0]);
        assert!(matches!(
            tool.pointer(&mut context, &down).unwrap(),
            Changed::Pending { .. }
        ));
        assert_eq!(tool.marks(&context).rings, vec![([32.0, 32.0], 12.0)]);
        let up = event(PointerKind::Up, [32.0, 32.0]);
        let Changed::Commit(commit) = tool.pointer(&mut context, &up).unwrap() else {
            panic!("a commit");
        };
        assert_eq!(commit.staged, Vec::<Digest>::new());
        assert!((commit.check)(project.as_ref()));
        // Another kind is not this tool.
        let other = ToolSpec {
            kind: "smudge".into(),
            ..spec
        };
        assert_eq!(
            super::make(&other, &mut context)
                .err()
                .map(|refusal| refusal.reason),
            Some("kind")
        );
    }
}
