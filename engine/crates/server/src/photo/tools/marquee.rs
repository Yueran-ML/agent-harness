//! The marquee (photo spec §7.7, §8.4): a rectangle or an ellipse dragged over the photo, its
//! outline drawn while it is dragged, and selected as it is let go.
//!
//! As Photoshop's Rectangular and Elliptical Marquee tools: the keys held as the drag is pressed
//! choose how what it selects is laid on the selection, over the option `mode`: Shift adds, Alt
//! subtracts, both intersect ([`Mode::held`]). Pressed while it is dragged, Shift makes the drag a
//! square or a circle, and Alt draws it from its centre; a key that the press held counts for the
//! shape only once it has been let go and pressed again ([`Latch`]). Where the option `aspect`
//! names a ratio of width to height, the drag always keeps it. The sides of a rectangle lie on
//! whole output pixels; an ellipse lies where it is dragged. A press let go before it went
//! [`DRAG`] device pixels is a click: it drops the selection where it would replace it, and asks
//! nothing where it would add to it, take from it or keep what both hold.
//!
//! As it is let go the tool answers a commit ([`commit_of`]) whose `finish`, on a blocking task,
//! makes the mask with `select::selected` inside `parts.prober.with`, persisted, and returns the
//! one `set_photo_selection` of it: one step. On the monitor's thread only the outline is worked
//! out; the marching ants of the selection are the monitor's (`super::marks`).
//!
//! What the lasso and the magic wand share with it is here too: the modes and the keys that
//! choose them, what a gesture asks ([`Picked`], [`Selecting`]) and its commit, and outlines of the
//! output drawn on the picture ([`on_picture`]).
//!
//! # The project a commit reads
//!
//! A commit lays its shape on the selection of the project as it is when its `finish` runs (the
//! engine's snapshot then, not the monitor's copy at the press), so that a gesture made while the
//! one before it is still being applied is laid on that one's selection: the tool session runs
//! the commits of a binding one after another. Its `finish` refuses it (`stale`) where the photo
//! is no longer placed on its picture as it was at the press (another version, still, frame or
//! legs), since the shape would land elsewhere than it was drawn; its `check` holds the project,
//! under the lock, to the version that `finish` read.

use std::f64::consts::{PI, TAU};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use clavilux_model::layers::LayerContent;
use clavilux_model::{Frame, Look, Project};
use clavilux_pixels::raster::Combine;
use clavilux_pixels::Store;
use clavilux_view::{Button, Cursor, PointerKind};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::{
    Action, Changed, Commit, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec,
};
use crate::photo::geometry::Framing;
use crate::photo::jobs::EngineParts;
use crate::photo::select::{self, Options, Shape};
use crate::photo::stack::LegsMap;
use crate::photo::Drawer;
use crate::rpc::Fault;

/// How far, in device pixels of the view, the pointer must go from where it was pressed for a
/// gesture to be a drag rather than a click.
pub(super) const DRAG: f64 = 3.0;

/// The most pixels that what a gesture selects is feathered by, as `photo.select` takes it.
pub(super) const MOST_FEATHER: f64 = 1000.0;

/// The most points of an outline drawn as a mark: one of more is thinned.
const MOST_MARKED: usize = 8192;

/// How far apart, in output pixels, the points of an outline drawn as a mark are put where the
/// legs of a reshape layer bend the lines of the output on the picture.
const BENT_STEP: f64 = 4.0;

/// How far apart, in device pixels, the points of an ellipse drawn as a mark are; and the fewest
/// and the most of them.
const ELLIPSE_STEP: f64 = 4.0;
const ELLIPSE_POINTS: (u16, u16) = (24, 2048);

/// The most that the ratio of `aspect` is, of width to height or of height to width.
const MOST_RATIO: f64 = 1000.0;

/// The reasons of the refusals of `photo.select` that a refused commit names as they are; any
/// other is told as `select`.
const NAMED: [&str; 9] = [
    "missing_pixels",
    "pixels_format",
    "pixels_size",
    "missing",
    "layer",
    "layer_transform",
    "version",
    "hash",
    "draw",
];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How what a gesture selects is laid on the selection (`photo.select`'s `mode`, spec §8.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
    /// In its place.
    #[default]
    Replace,
    /// The more of the two.
    Add,
    /// The selection less it.
    Subtract,
    /// The less of the two.
    Intersect,
}

impl Mode {
    /// The mode of a gesture whose press held Shift (`shift`) and Alt (`alt`) or not, over the
    /// option `option`, as Photoshop's keys choose it: Shift adds, Alt subtracts, both intersect.
    #[must_use]
    pub(super) fn held(shift: bool, alt: bool, option: Mode) -> Mode {
        match (shift, alt) {
            (true, true) => Mode::Intersect,
            (true, false) => Mode::Add,
            (false, true) => Mode::Subtract,
            (false, false) => option,
        }
    }

    /// It as the pixel store combines masks.
    #[must_use]
    pub(super) fn combine(self) -> Combine {
        match self {
            Mode::Replace => Combine::Replace,
            Mode::Add => Combine::Add,
            Mode::Subtract => Combine::Subtract,
            Mode::Intersect => Combine::Intersect,
        }
    }
}

/// A key as a drag reads it for its shape: held at the press, it chose the mode
/// ([`Mode::held`]), so it counts for the shape only once it has been let go and pressed again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Latch {
    armed: bool,
}

impl Latch {
    /// The latch of a key that the press held (`held`), or did not.
    #[must_use]
    pub(super) fn pressed(held: bool) -> Latch {
        Latch { armed: !held }
    }

    /// Whether the key counts now that it is `held`, or not: a key let go counts the next time it
    /// is held.
    pub(super) fn counts(&mut self, held: bool) -> bool {
        if !held {
            self.armed = true;
        }
        held && self.armed
    }
}

/// What a gesture of a selection tool selects, in output pixels.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Picked {
    /// The rectangle `[x, y, width, height]`.
    Rect([f64; 4]),
    /// The ellipse within the rectangle `[x, y, width, height]`.
    Ellipse([f64; 4]),
    /// The polygon through the points, closed from the last back to the first.
    Polygon(Vec<[f64; 2]>),
    /// What the magic wand finds like the pixel at `at` (spec §8.3).
    Wand {
        at: [f64; 2],
        tolerance: u8,
        contiguous: bool,
        all_layers: bool,
        layer: Option<String>,
    },
    /// Nothing: the selection dropped, as a click of the marquee or the lasso drops it.
    Nothing,
}

impl Picked {
    /// It as a shape of `photo.select`; none for [`Picked::Nothing`].
    #[must_use]
    pub(super) fn shape(&self) -> Option<Shape> {
        match self {
            Picked::Rect(rect) => Some(Shape::Rect(*rect)),
            Picked::Ellipse(rect) => Some(Shape::Ellipse(*rect)),
            Picked::Polygon(points) => Some(Shape::Polygon(points.clone())),
            Picked::Wand {
                at,
                tolerance,
                contiguous,
                all_layers,
                layer,
            } => Some(Shape::Wand {
                at: *at,
                tolerance: *tolerance,
                contiguous: *contiguous,
                all_layers: *all_layers,
                layer: layer.clone(),
            }),
            Picked::Nothing => None,
        }
    }
}

/// The photo that a gesture began on, as the monitor had it at the press: the place of its
/// current version among its versions, and that version's look.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Begun {
    pub(super) photo: String,
    pub(super) version: usize,
    pub(super) look: Look,
}

impl Begun {
    /// The photo of `context` as the project of the monitor has it.
    ///
    /// # Errors
    /// The photo, or its current version, is not in that project (`photo`).
    pub(super) fn of(context: &ToolContext<'_>) -> Result<Begun, ToolRefusal> {
        let (version, look) =
            current(context.project, context.photo).ok_or_else(|| ToolRefusal {
                reason: "photo",
                message: format!(
                    "photo {} has no current version in the project",
                    context.photo
                ),
            })?;
        Ok(Begun {
            photo: context.photo.to_owned(),
            version,
            look: look.clone(),
        })
    }
}

/// What a selection tool asks once its gesture is done: what it picked, laid on the selection by
/// `mode`, feathered by `feather` pixels, its edges anti-aliased where `antialias`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Selecting {
    pub(super) begun: Begun,
    pub(super) picked: Picked,
    pub(super) mode: Mode,
    pub(super) feather: f64,
    pub(super) antialias: bool,
}

impl Selecting {
    /// How `photo.select` lays what it picked on the selection.
    #[must_use]
    fn options(&self) -> Options {
        Options {
            mode: self.mode.combine(),
            feather: self.feather,
            antialias: self.antialias,
        }
    }
}

/// What a gesture asks as it ends having picked `picked`, laid by `mode`: that, where it picked
/// something; a click ([`Picked::Nothing`]) requests a clear in Replace mode.
/// The commit checks the current selection, which may have changed since the press.
#[must_use]
pub(super) fn ended(
    begun: Begun,
    picked: Picked,
    mode: Mode,
    feather: f64,
    antialias: bool,
) -> Option<Selecting> {
    let asks = !matches!(picked, Picked::Nothing) || mode == Mode::Replace;
    if asks {
        Some(Selecting {
            begun,
            picked,
            mode,
            feather,
            antialias,
        })
    } else {
        None
    }
}

/// What a gesture asks, as the change that commits it.
#[must_use]
pub(super) fn committed(selecting: Selecting) -> Changed {
    Changed::Commit(commit_of(selecting))
}

/// Its marks changed where `changed`, else nothing.
#[must_use]
pub(super) fn redrawn(changed: bool) -> Changed {
    if changed {
        Changed::Marks
    } else {
        Changed::Nothing
    }
}

/// The commit of `selecting` (spec §7.6 step 3, §8.4): its `finish`, on a blocking task, makes the
/// mask of what it picked on the project as it is then (`select::selected` inside
/// `parts.prober.with`, persisted) and returns the one `set_photo_selection` of it, or none where
/// the selection would be as it is; its `check` holds the project, under the lock, to the version
/// that `finish` read (see the module). Nothing is staged.
#[must_use]
pub(super) fn commit_of(selecting: Selecting) -> Commit {
    let read: Arc<Mutex<Option<Arc<Project>>>> = Arc::default();
    let reading = Arc::clone(&read);
    let photo = selecting.begun.photo.clone();
    Commit {
        finish: Box::new(move |parts: &EngineParts| finish(parts, &selecting, &reading)),
        check: Box::new(move |project: &Project| {
            lock(&read)
                .as_ref()
                .is_some_and(|before| unchanged(before, project, &photo))
        }),
        staged: Vec::new(),
    }
}

/// The `finish` of [`commit_of`], off the monitor's thread: the project as it is now, held to
/// the placing of the photo at the press, `selecting` laid on its selection, and the project told
/// to `read` for the `check`.
///
/// # Errors
/// The photo is no longer placed on its picture as it was at the press (`stale`); or
/// `select::selected` refuses (its reason where [`NAMED`] has it, else `select`).
fn finish(
    parts: &EngineParts,
    selecting: &Selecting,
    read: &Mutex<Option<Arc<Project>>>,
) -> Result<Vec<Value>, ToolRefusal> {
    let project = parts.state.blocking_lock().snapshot();
    let photo = selecting.begun.photo.as_str();
    let look = placed_as_begun(&project, &selecting.begun)?;
    let ops = if let Some(shape) = selecting.picked.shape() {
        let options = selecting.options();
        parts
            .prober
            .with(|drawer| selection_ops(&parts.pixels, drawer, &project, photo, &shape, &options))
            .map_err(|fault| refusal_of(&fault))?
    } else {
        dropped(photo, look)
    };
    *lock(read) = Some(project);
    Ok(ops)
}

/// The ops that lay `shape` on the selection of the current version of `photo` of `project` by
/// `options`: the one `set_photo_selection` of the mask that `select::selected` makes and
/// persists, or none where that is the selection that the version has.
///
/// # Errors
/// As `select::selected`: there is no such photo, version or layer, a set is not in the store,
/// or the photo cannot be read or drawn.
pub(super) fn selection_ops(
    store: &Store,
    drawer: &mut Drawer,
    project: &Project,
    photo: &str,
    shape: &Shape,
    options: &Options,
) -> Result<Vec<Value>, Fault> {
    let mask = select::selected(store, drawer, project, photo, shape, options, true)?;
    let now = current(project, photo)
        .and_then(|(_, look)| look.selection.as_ref())
        .map(|selection| &selection.mask);
    Ok(if mask.as_ref() == now {
        Vec::new()
    } else {
        vec![select::selection_op(photo, mask.as_ref())]
    })
}

/// The ops that drop the selection of `look`, the current version of `photo`: none where it has
/// none.
fn dropped(photo: &str, look: &Look) -> Vec<Value> {
    if look.selection.is_some() {
        vec![select::selection_op(photo, None)]
    } else {
        Vec::new()
    }
}

/// The place of the current version of photo `photo` of `project` among its versions, and its
/// look; none where there is no such photo or version.
#[must_use]
pub(super) fn current<'p>(project: &'p Project, photo: &str) -> Option<(usize, &'p Look)> {
    let found = project.photos.iter().find(|found| found.id == photo)?;
    Some((found.version, found.current()?))
}

/// Whether the current version of `photo` of `now` is the one of `before`, with the same look.
fn unchanged(before: &Project, now: &Project, photo: &str) -> bool {
    current(now, photo).is_some_and(|found| current(before, photo) == Some(found))
}

/// The current look of the photo of `begun` in `project`, where that photo is placed on its
/// picture as it was at the press: the same version, of the same still, frame and legs.
///
/// # Errors
/// It is not (`stale`).
fn placed_as_begun<'p>(project: &'p Project, begun: &Begun) -> Result<&'p Look, ToolRefusal> {
    current(project, &begun.photo)
        .filter(|(version, look)| {
            *version == begun.version && placing(look) == placing(&begun.look)
        })
        .map(|(_, look)| look)
        .ok_or_else(stale)
}

/// The legs of a reshape layer as they place the output on the picture: whether the layer is
/// shown, how much longer it makes the legs, and over which rows.
type Legs = (bool, f64, Option<[f64; 2]>);

/// What places the output of a look on its picture: a named type, as clippy's `type_complexity`
/// counts the whole of it as too much for a return type.
type Placing<'l> = (Option<&'l str>, &'l Frame, Vec<Legs>);

/// What places the output of `look` on its picture (spec §2, §6.7): the still that it starts
/// from, its frame, and the legs of its reshape layers (whether each is shown, how much longer it
/// makes the legs, and over which rows).
fn placing(look: &Look) -> Placing<'_> {
    let legs = look
        .layers
        .iter()
        .filter_map(|layer| {
            if let LayerContent::Reshape(reshape) = &layer.content {
                Some((layer.visible, reshape.legs, reshape.band))
            } else {
                None
            }
        })
        .collect();
    (look.media.as_deref(), &look.frame, legs)
}

/// The refusal of a gesture whose photo is no longer as it began.
fn stale() -> ToolRefusal {
    ToolRefusal {
        reason: "stale",
        message: "the photo is no longer framed as it was when the selection was drawn".into(),
    }
}

/// A commit refused for what `photo.select`'s functions refused.
fn refusal_of(fault: &Fault) -> ToolRefusal {
    let named = fault
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str);
    let reason = named
        .and_then(|named| NAMED.into_iter().find(|known| *known == named))
        .unwrap_or("select");
    ToolRefusal {
        reason,
        message: fault.message.clone(),
    }
}

/// The refusal of options that are not a tool's, or out of their bounds (`options`).
#[must_use]
pub(super) fn refused_options(message: String) -> ToolRefusal {
    ToolRefusal {
        reason: "options",
        message,
    }
}

/// `value` of the option `name` of `tool`, where it is a number from `low` to `high`.
///
/// # Errors
/// It is not (`options`).
pub(super) fn within(
    tool: &str,
    name: &str,
    value: f64,
    low: f64,
    high: f64,
) -> Result<f64, ToolRefusal> {
    if value.is_finite() && (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(refused_options(format!(
            "the {name} of the {tool} is from {low} to {high}, not {value}"
        )))
    }
}

/// The feather of `tool`, `feather` pixels, where it is from 0 to [`MOST_FEATHER`].
///
/// # Errors
/// It is not (`options`).
pub(super) fn feathered(tool: &str, feather: f64) -> Result<f64, ToolRefusal> {
    within(tool, "feather", feather, 0.0, MOST_FEATHER)
}

/// Whether a press of `event` begins a gesture: of the left button, on a place of the photo.
#[must_use]
pub(super) fn pressed(event: &ToolEvent) -> bool {
    event.button == Some(Button::Left) && finite(event.output)
}

/// Whether a release of `event` ends a gesture: of the left button, or the view losing the
/// pointer while it was held.
#[must_use]
pub(super) fn released(event: &ToolEvent) -> bool {
    event.kind == PointerKind::Cancel || event.button.is_none_or(|button| button == Button::Left)
}

/// Device pixels of the view per output pixel at the pointer, as the monitor tells them; 1 where
/// it cannot.
#[must_use]
pub(super) fn device(context: &ToolContext<'_>) -> f64 {
    let per = context.device_per_picture;
    if per.is_finite() && per > 0.0 {
        per
    } else {
        1.0
    }
}

/// Whether `point` is a place, not a number that is none (a pointer off every picture).
#[must_use]
pub(super) fn finite(point: [f64; 2]) -> bool {
    point.into_iter().all(f64::is_finite)
}

/// How far `from` is from `to`.
#[must_use]
pub(super) fn far(from: [f64; 2], to: [f64; 2]) -> f64 {
    (to[0] - from[0]).hypot(to[1] - from[1])
}

/// The point of the picture (picture pixels) that `point` of the output shows, as `framing` and
/// `legs` place the look drawn (spec §7.4): back through the frame, then the legs map.
#[must_use]
pub(super) fn picture_of_output(
    point: [f64; 2],
    framing: &Framing,
    legs: Option<&LegsMap>,
) -> [f64; 2] {
    let grown = framing.stored_of_output((point[0], point[1]));
    let (x, y) = legs.map_or(grown, |legs| legs.picture_of_grown(grown));
    [x, y]
}

/// The points of the picture (picture pixels, as a tool's marks are) that the line through
/// `points` of the output is drawn through, as `framing` and `legs` place the look drawn: each
/// point taken back to the picture; where the legs bend the lines of the output there, its
/// segments first cut into points [`BENT_STEP`] output pixels apart. At most about
/// [`MOST_MARKED`] points.
#[must_use]
pub(super) fn on_picture(
    points: &[[f64; 2]],
    framing: &Framing,
    legs: Option<&LegsMap>,
) -> Vec<[f64; 2]> {
    let kept = thinned(points, MOST_MARKED);
    let dense = if legs.is_some() {
        densified(&kept)
    } else {
        kept
    };
    dense
        .into_iter()
        .map(|point| picture_of_output(point, framing, legs))
        .collect()
}

/// The line through `points` with each of its segments cut into points no more than
/// [`BENT_STEP`] apart (farther where there would be more than [`MOST_MARKED`]).
fn densified(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let segments = || points.iter().copied().zip(points.iter().copied().skip(1));
    let length: f64 = segments().map(|(from, to)| far(from, to)).sum();
    let step = (length / float_of(MOST_MARKED)).max(BENT_STEP);
    let mut dense = Vec::new();
    for (from, to) in segments() {
        let parts = count_within(far(from, to) / step, 1, u16::MAX);
        dense.extend((0..parts).map(|at| {
            let share = float_of(at) / float_of(parts);
            [
                from[0] + (to[0] - from[0]) * share,
                from[1] + (to[1] - from[1]) * share,
            ]
        }));
    }
    dense.extend(points.last().copied());
    dense
}

/// `points`, or, where there are more than `most`, every so many of them and the last: no more
/// than `most` in all.
#[must_use]
pub(super) fn thinned(points: &[[f64; 2]], most: usize) -> Vec<[f64; 2]> {
    if points.len() <= most {
        return points.to_vec();
    }
    let every = points.len().div_ceil(most.saturating_sub(1).max(1));
    let mut kept: Vec<[f64; 2]> = points.iter().copied().step_by(every).collect();
    if !(points.len() - 1).is_multiple_of(every) {
        kept.extend(points.last().copied());
    }
    kept
}

/// `value` rounded up to a whole count held to `least..=most` (a number that is none: `least`).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to least..=most first"
)]
fn count_within(value: f64, least: u16, most: u16) -> usize {
    let held = if value.is_nan() {
        f64::from(least)
    } else {
        value.ceil().clamp(f64::from(least), f64::from(most))
    };
    usize::from(held as u16)
}

/// A count as a float.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of points, far below 2^52"
)]
fn float_of(count: usize) -> f64 {
    count as f64
}

/// The rectangle `[x, y, width, height]` (output pixels) that a drag from `from` to `to` makes:
/// of the ratio `ratio` of width to height where one is given, as large as the farther side of
/// the drag asks; about `from` where `centred`.
#[must_use]
pub(super) fn dragged(from: [f64; 2], to: [f64; 2], ratio: Option<f64>, centred: bool) -> [f64; 4] {
    let mut across = to[0] - from[0];
    let mut down = to[1] - from[1];
    if let Some(ratio) = ratio {
        let wide = across.abs().max(down.abs() * ratio);
        across = wide.copysign(across);
        down = (wide / ratio).copysign(down);
    }
    let (left, right, top, bottom) = if centred {
        (
            from[0] - across,
            from[0] + across,
            from[1] - down,
            from[1] + down,
        )
    } else {
        (from[0], from[0] + across, from[1], from[1] + down)
    };
    [
        left.min(right),
        top.min(bottom),
        (right - left).abs(),
        (bottom - top).abs(),
    ]
}

/// `rect` (`[x, y, width, height]`) with its sides on whole pixels: each at the nearest.
#[must_use]
pub(super) fn snapped([x, y, width, height]: [f64; 4]) -> [f64; 4] {
    let (left, top) = (x.round(), y.round());
    let (right, bottom) = ((x + width).round(), (y + height).round());
    [left, top, right - left, bottom - top]
}

/// What the marquee draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outline {
    #[default]
    Rect,
    Ellipse,
}

/// The options of the marquee (spec §7.7): what it draws, how it lays that on the selection, how
/// many pixels it feathers it by, and the ratio of width to height that a drag keeps, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Settings {
    shape: Outline,
    mode: Mode,
    feather: f64,
    aspect: Option<[f64; 2]>,
}

/// The options given (`photo.tool`, `photo.tool.set`), each where it is; an `aspect` of null
/// takes the ratio away.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::option_option,
    reason = "an aspect left out is kept, and one of null is taken away"
)]
struct Given {
    #[serde(default)]
    shape: Option<Outline>,
    #[serde(default)]
    mode: Option<Mode>,
    #[serde(default)]
    feather: Option<f64>,
    #[serde(default, deserialize_with = "nullable")]
    aspect: Option<Option<[f64; 2]>>,
}

/// A value that may be null, given: null as `Some(None)`.
#[allow(
    clippy::option_option,
    reason = "null is told apart from a value left out"
)]
fn nullable<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<[f64; 2]>>, D::Error> {
    Option::<[f64; 2]>::deserialize(deserializer).map(Some)
}

impl Settings {
    /// These, with the options of `given` (an object; null for none) in place of theirs.
    ///
    /// # Errors
    /// `given` is not an object of options of the marquee, or one of them is out of its bounds
    /// (`options`).
    fn merged(&self, given: &Value) -> Result<Settings, ToolRefusal> {
        if given.is_null() {
            return Ok(*self);
        }
        let given = Given::deserialize(given)
            .map_err(|error| refused_options(format!("the options of the marquee: {error}")))?;
        let aspect = if let Some(aspect) = given.aspect {
            aspect.map(ratio_checked).transpose()?
        } else {
            self.aspect
        };
        Ok(Settings {
            shape: given.shape.unwrap_or(self.shape),
            mode: given.mode.unwrap_or(self.mode),
            feather: given
                .feather
                .map(|feather| feathered("marquee", feather))
                .transpose()?
                .unwrap_or(self.feather),
            aspect,
        })
    }
}

/// Keep a positive aspect ratio within the range supported by the marquee.
///
/// # Errors
/// A side is non-finite or non-positive (`options`).
fn ratio_checked(aspect: [f64; 2]) -> Result<[f64; 2], ToolRefusal> {
    let [wide, high] = aspect;
    let ratio = wide / high;
    if wide.is_finite() && high.is_finite() && wide > 0.0 && high > 0.0 {
        if (1.0 / MOST_RATIO..=MOST_RATIO).contains(&ratio) {
            Ok(aspect)
        } else {
            Ok([ratio.clamp(1.0 / MOST_RATIO, MOST_RATIO), 1.0])
        }
    } else {
        Err(refused_options(format!(
            "the aspect of the marquee requires positive finite dimensions, got {wide} by {high}"
        )))
    }
}

/// The closed outline of `rect` (`[x, y, width, height]`, output pixels) as `shape` draws it: its
/// corners, or points of the ellipse within it about [`ELLIPSE_STEP`] device pixels apart (at
/// `device` device pixels to an output pixel).
fn outline_of(shape: Outline, [x, y, width, height]: [f64; 4], device: f64) -> Vec<[f64; 2]> {
    match shape {
        Outline::Rect => vec![
            [x, y],
            [x + width, y],
            [x + width, y + height],
            [x, y + height],
            [x, y],
        ],
        Outline::Ellipse => {
            let radius = [width / 2.0, height / 2.0];
            let centre = [x + radius[0], y + radius[1]];
            let around = PI * (radius[0] + radius[1]) * device;
            let count = count_within(around / ELLIPSE_STEP, ELLIPSE_POINTS.0, ELLIPSE_POINTS.1);
            (0..=count)
                .map(|at| {
                    let angle = TAU * float_of(at % count) / float_of(count);
                    [
                        centre[0] + radius[0] * angle.cos(),
                        centre[1] + radius[1] * angle.sin(),
                    ]
                })
                .collect()
        }
    }
}

/// The marquee bound (see the module).
struct Marquee {
    settings: Settings,
    drag: Option<Drag>,
}

/// A drag of the marquee under way.
struct Drag {
    begun: Begun,
    /// How what it selects is laid on the selection, as the keys held at its press chose it.
    mode: Mode,
    /// Where it was pressed and where the pointer is now, in output pixels.
    from: [f64; 2],
    to: [f64; 2],
    /// Whether it went [`DRAG`] device pixels from its press.
    moved: bool,
    /// Shift and Alt as its shape reads them, and whether each counted at the last pointer:
    /// Shift for a square or a circle, Alt for a drag from its centre.
    shift: Latch,
    alt: Latch,
    square: bool,
    centred: bool,
}

impl Drag {
    /// The pointer of `event` followed, at `device` device pixels to an output pixel: where it
    /// is, whether the drag went far enough to be one, and the keys that shape it.
    fn follow(&mut self, event: &ToolEvent, device: f64) {
        if finite(event.output) {
            self.to = event.output;
        }
        self.moved |= far(self.from, self.to) * device >= DRAG;
        self.square = self.shift.counts(event.shift);
        self.centred = self.alt.counts(event.alt);
    }
}

impl Marquee {
    /// A drag pressed at `event` (the left button, on the photo as `begun` holds it).
    fn press(&mut self, begun: Begun, event: &ToolEvent) {
        self.drag = Some(Drag {
            begun,
            mode: Mode::held(event.shift, event.alt, self.settings.mode),
            from: event.output,
            to: event.output,
            moved: false,
            shift: Latch::pressed(event.shift),
            alt: Latch::pressed(event.alt),
            square: false,
            centred: false,
        });
    }

    /// The pointer moved to `event`: whether a drag is under way, which follows it.
    fn follow(&mut self, event: &ToolEvent, device: f64) -> bool {
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        drag.follow(event, device);
        true
    }

    /// The drag let go at `event`: what it asks, if anything.
    fn release(&mut self, event: &ToolEvent, device: f64) -> Option<Selecting> {
        let mut drag = self.drag.take()?;
        drag.follow(event, device);
        let picked = if drag.moved {
            let rect = self.rect_of(&drag);
            match self.settings.shape {
                Outline::Rect => Picked::Rect(rect),
                Outline::Ellipse => Picked::Ellipse(rect),
            }
        } else {
            Picked::Nothing
        };
        ended(drag.begun, picked, drag.mode, self.settings.feather, true)
    }

    /// The rectangle that `drag` makes: of the option's aspect, else a square where Shift counts;
    /// from its centre where Alt counts; on whole pixels for a rectangle.
    fn rect_of(&self, drag: &Drag) -> [f64; 4] {
        let ratio = self
            .settings
            .aspect
            .map(|[wide, high]| wide / high)
            .or(drag.square.then_some(1.0));
        let rect = dragged(drag.from, drag.to, ratio, drag.centred);
        match self.settings.shape {
            Outline::Rect => snapped(rect),
            Outline::Ellipse => rect,
        }
    }

    /// The outline of the drag under way (output pixels, closed), once it is a drag.
    fn outline(&self, device: f64) -> Option<Vec<[f64; 2]>> {
        let drag = self.drag.as_ref().filter(|drag| drag.moved)?;
        Some(outline_of(self.settings.shape, self.rect_of(drag), device))
    }
}

impl Tool for Marquee {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        let density = device(context);
        match event.kind {
            PointerKind::Down => {
                if pressed(event) {
                    self.press(Begun::of(context)?, event);
                }
                Ok(Changed::Nothing)
            }
            PointerKind::Move => Ok(redrawn(self.follow(event, density))),
            PointerKind::Up | PointerKind::Cancel => Ok(if released(event) {
                self.release(event, density)
                    .map_or(Changed::Marks, committed)
            } else {
                Changed::Nothing
            }),
            PointerKind::Wheel | PointerKind::Leave | PointerKind::Discard => Ok(Changed::Nothing),
        }
    }

    fn options(
        &mut self,
        _context: &mut ToolContext<'_>,
        options: &Value,
    ) -> Result<Changed, ToolRefusal> {
        self.settings = self.settings.merged(options)?;
        Ok(redrawn(self.drag.is_some()))
    }

    fn action(
        &mut self,
        _context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        Ok(match action {
            Action::Cancel => redrawn(self.drag.take().is_some()),
            Action::Reset => {
                self.settings = Settings::default();
                redrawn(self.drag.take().is_some())
            }
            Action::Commit | Action::ClearSource => Changed::Nothing,
        })
    }

    fn marks(&self, context: &ToolContext<'_>) -> ToolMarks {
        self.outline(device(context))
            .map_or_else(ToolMarks::default, |outline| ToolMarks {
                lines: vec![on_picture(&outline, context.framing, context.legs)],
                ..ToolMarks::default()
            })
    }

    fn cursor(&self) -> Cursor {
        Cursor::Crosshair
    }
}

/// The marquee of `spec`, its options merged over its defaults (spec §7.7).
///
/// # Errors
/// An option is not one of the marquee's, or is out of its bounds (`options`).
pub fn make(spec: &ToolSpec, _context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    Ok(Box::new(Marquee {
        settings: Settings::default().merged(&spec.options)?,
        drag: None,
    }))
}

#[cfg(test)]
pub(super) mod tests {
    //! The marquee, and what the selection tools share, held to what they are: the keys held at a
    //! press choose the mode over the option, and a key that the press held shapes the drag only
    //! once it is let go and pressed again; Alt draws a drag from its centre and an aspect keeps
    //! its ratio; the sides of a rectangle lie on whole pixels and an ellipse lies where it is
    //! dragged; a click drops the selection where it replaces it and asks nothing else; an outline
    //! is drawn through its corners taken back through the frame, and where the legs bend the
    //! lines of the output, through points along them taken back through the legs; a line of too
    //! many points is thinned; the options merge and are refused out of their bounds; and, on a
    //! card, a marquee dragged on a straightened photo selects the polygon of the picture under
    //! it, the same selection again asks nothing, and the marquee bound draws its outline while it
    //! is dragged and commits as it is let go.
    //!
    //! The fixtures that the tests of the lasso and the magic wand use are here too ([`event`],
    //! [`begun`], [`Fixture`]).
    //!
    //! The tests that draw need a graphics card (or the software adapter of the system): without
    //! one they are skipped, as the photos' are (`clavilux_compose::gpu_for_tests`).
    //!
    //! Bounds of this file that are guesses until the tests run:
    //!
    //! | bound | test | why it is a guess |
    //! |---|---|---|
    //! | 1e-6 of a pixel between a corner taken to the picture by `select` and by the frame | `a_marquee_dragged_on_a_straightened_photo_selects_the_polygon_of_the_picture_under_it` | the two ways back through the frame differ in their last bits |
    //! | 1e-9 of a pixel about the box dragged, for the points of an ellipse drawn | `the_marquee_bound_draws_its_outline_while_it_is_dragged_and_commits_as_it_is_let_go` | a frame that changes nothing takes a point there and back in floats |

    use clavilux_model::beauty::{Reshape, Style};
    use clavilux_model::grade::Composite;
    use clavilux_model::layers::{self, Hash, Layer, Selection};
    use clavilux_pixels::{raster, read_r8, Digest, Plane, Rect};
    use serde_json::json;

    use super::*;
    use crate::photo::geometry::Dihedral;
    use crate::photo::stack;
    use crate::photo::tests as photos;
    use crate::photo::tools::Paint;

    /// What the pointer did at `output` (output pixels), with Shift and Alt held or not: of the
    /// left button where it pressed or let go, one click where it pressed.
    pub(crate) fn event(kind: PointerKind, output: [f64; 2], shift: bool, alt: bool) -> ToolEvent {
        let button = matches!(kind, PointerKind::Down | PointerKind::Up).then_some(Button::Left);
        ToolEvent {
            kind,
            output,
            at: output,
            at_target: output,
            on_layer: output,
            pressure: 1.0,
            tilt: [0.0; 2],
            eraser: false,
            button,
            shift,
            ctrl: false,
            alt,
            clicks: u8::from(kind == PointerKind::Down),
        }
    }

    /// A press at `output`, no key held.
    pub(crate) fn down(output: [f64; 2]) -> ToolEvent {
        event(PointerKind::Down, output, false, false)
    }

    /// A move to `output`, no key held.
    pub(crate) fn moved(output: [f64; 2]) -> ToolEvent {
        event(PointerKind::Move, output, false, false)
    }

    /// A release at `output`, no key held.
    pub(crate) fn up(output: [f64; 2]) -> ToolEvent {
        event(PointerKind::Up, output, false, false)
    }

    /// The photo `p1` as a gesture begins on it: its first version, whose selection is the set
    /// `selection` names, or none.
    pub(crate) fn begun(selection: Option<String>) -> Begun {
        Begun {
            photo: "p1".into(),
            version: 0,
            look: Look {
                selection: selection.map(|mask| Selection { mask: Hash(mask) }),
                ..Look::new("Original")
            },
        }
    }

    /// A hash of the pixel store: the byte `n` written 32 times.
    pub(crate) fn hash(n: u8) -> String {
        format!("{n:02x}").repeat(32)
    }

    /// A marquee of `settings`, no drag under way.
    fn marquee(settings: Settings) -> Marquee {
        Marquee {
            settings,
            drag: None,
        }
    }

    /// A layer `id` of `content`, with nothing else set.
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

    /// A photo `p1` on the card of the tests, and what a tool works with on it.
    pub(crate) struct Fixture {
        /// The folder of its still, kept as long as it is.
        _dir: tempfile::TempDir,
        pub(crate) project: Arc<Project>,
        pub(crate) store: Arc<Store>,
        pub(crate) drawer: Drawer,
        pub(crate) framing: Framing,
        serial: u64,
    }

    impl Fixture {
        /// A photo `p1` of `size` pixels, each what `pixel` gives, framed by `frame`; none where
        /// there is no card.
        pub(crate) fn new(
            size: (u32, u32),
            frame: &Frame,
            pixel: impl Fn(u32, u32) -> [u8; 3],
        ) -> Option<Fixture> {
            let gpu = clavilux_compose::gpu_for_tests()?;
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("still.png");
            photos::png(&path, size.0, size.1, pixel);
            let project = photos::framed(&photos::project(&path, size, 0, false), frame.clone());
            let drawer = photos::drawer(gpu, dir.path());
            Some(Fixture {
                _dir: dir,
                project: Arc::new(project),
                store: Arc::new(Store::in_memory()),
                drawer,
                framing: Framing::new(size, Dihedral::IDENTITY, frame),
                serial: 0,
            })
        }

        /// The photo as a gesture begins on it now.
        pub(crate) fn begun(&self) -> Begun {
            let photo = &self.project.photos[0];
            Begun {
                photo: "p1".into(),
                version: photo.version,
                look: photo.current().expect("a version").clone(),
            }
        }

        /// The selection of the current version set to the set `mask`.
        pub(crate) fn select(&mut self, mask: Hash) {
            let mut project = Project::clone(&self.project);
            project.photos[0]
                .current_mut()
                .expect("a version")
                .selection = Some(Selection { mask });
            self.project = Arc::new(project);
        }

        /// What a tool works with on the photo, as the monitor gives it.
        pub(crate) fn context(&mut self) -> ToolContext<'_> {
            ToolContext {
                photo: "p1",
                project: &self.project,
                revision: 0,
                look: self.project.photos[0].current().expect("a version"),
                store: &self.store,
                drawer: &mut self.drawer,
                framing: &self.framing,
                legs: None,
                device_per_picture: 1.0,
                serial: &mut self.serial,
            }
        }

        /// The ops of what `asked` asks, as the `finish` of its commit works them out, on the
        /// photo as it is now.
        pub(crate) fn ops_of(&mut self, asked: &Selecting) -> Vec<Value> {
            let shape = asked.picked.shape().expect("a shape");
            selection_ops(
                &self.store,
                &mut self.drawer,
                &self.project,
                "p1",
                &shape,
                &asked.options(),
            )
            .unwrap()
        }

        /// The mask that the `set_photo_selection` op `op` sets, over the picture.
        pub(crate) fn mask_of(&self, op: &Value) -> Plane<u8> {
            let hash = op["selection"]["mask"].as_str().expect("a mask");
            let set = self
                .store
                .set(&Digest::parse(hash).expect("a hash"))
                .unwrap();
            let (width, height) = self.framing.stored;
            let whole = Rect {
                x0: 0,
                y0: 0,
                x1: i64::from(width),
                y1: i64::from(height),
            };
            read_r8(&self.store, &set, whole, 0).unwrap()
        }
    }

    #[test]
    fn the_keys_held_at_a_press_choose_how_its_shape_is_laid_on_the_selection_over_the_option() {
        for option in [Mode::Replace, Mode::Add, Mode::Subtract, Mode::Intersect] {
            assert_eq!(Mode::held(false, false, option), option);
            assert_eq!(Mode::held(true, false, option), Mode::Add);
            assert_eq!(Mode::held(false, true, option), Mode::Subtract);
            assert_eq!(Mode::held(true, true, option), Mode::Intersect);
        }
        assert!(matches!(Mode::Replace.combine(), Combine::Replace));
        assert!(matches!(Mode::Add.combine(), Combine::Add));
        assert!(matches!(Mode::Subtract.combine(), Combine::Subtract));
        assert!(matches!(Mode::Intersect.combine(), Combine::Intersect));
        // A drag pressed with Shift adds, over an option that intersects; one pressed with no key
        // is laid as the option says.
        let mut tool = marquee(Settings {
            mode: Mode::Intersect,
            ..Settings::default()
        });
        tool.press(
            begun(None),
            &event(PointerKind::Down, [10.0, 10.0], true, false),
        );
        let added = tool
            .release(&event(PointerKind::Up, [40.0, 30.0], true, false), 1.0)
            .unwrap();
        assert_eq!(added.mode, Mode::Add);
        tool.press(begun(None), &down([10.0, 10.0]));
        assert_eq!(
            tool.release(&up([40.0, 30.0]), 1.0).unwrap().mode,
            Mode::Intersect
        );
    }

    #[test]
    fn shift_held_from_the_press_squares_the_drag_only_once_it_is_let_go_and_pressed_again() {
        let mut tool = marquee(Settings::default());
        tool.press(
            begun(None),
            &event(PointerKind::Down, [10.0, 10.0], true, false),
        );
        assert!(tool.follow(&event(PointerKind::Move, [50.0, 30.0], true, false), 1.0));
        // Held since the press, Shift chose the mode: the drag is as it is.
        assert_eq!(tool.outline(1.0).unwrap()[2], [50.0, 30.0]);
        // Let go and pressed again, it makes a square as large as the farther side.
        tool.follow(&moved([50.0, 30.0]), 1.0);
        tool.follow(&event(PointerKind::Move, [50.0, 30.0], true, false), 1.0);
        assert_eq!(tool.outline(1.0).unwrap()[2], [50.0, 50.0]);
        let asked = tool
            .release(&event(PointerKind::Up, [50.0, 30.0], true, false), 1.0)
            .unwrap();
        assert_eq!(asked.mode, Mode::Add);
        assert_eq!(asked.picked, Picked::Rect([10.0, 10.0, 40.0, 40.0]));
        // Pressed only while dragging, Shift squares it at once, and the option lays it.
        tool.press(begun(None), &down([10.0, 10.0]));
        let squared = tool
            .release(&event(PointerKind::Up, [20.0, 40.0], true, false), 1.0)
            .unwrap();
        assert_eq!(squared.mode, Mode::Replace);
        assert_eq!(squared.picked, Picked::Rect([10.0, 10.0, 30.0, 30.0]));
    }

    #[test]
    fn alt_pressed_while_dragging_draws_from_the_centre_and_an_aspect_keeps_its_ratio() {
        let mut tool = marquee(Settings::default());
        tool.press(begun(None), &down([50.0, 50.0]));
        let centred = tool
            .release(&event(PointerKind::Up, [60.0, 55.0], false, true), 1.0)
            .unwrap();
        assert_eq!(centred.picked, Picked::Rect([40.0, 45.0, 20.0, 10.0]));
        assert_eq!(centred.mode, Mode::Replace);
        // Dragged up and to the left, it lies up and to the left of the press.
        tool.press(begun(None), &down([30.0, 30.0]));
        assert_eq!(
            tool.release(&up([10.0, 25.0]), 1.0).unwrap().picked,
            Picked::Rect([10.0, 25.0, 20.0, 5.0])
        );
        // An aspect of 2 to 1 is kept with no key held, as large as the farther side asks.
        let mut ellipse = marquee(Settings {
            shape: Outline::Ellipse,
            aspect: Some([2.0, 1.0]),
            ..Settings::default()
        });
        ellipse.press(begun(None), &down([10.0, 10.0]));
        assert_eq!(
            ellipse.release(&up([30.0, 12.0]), 1.0).unwrap().picked,
            Picked::Ellipse([10.0, 10.0, 20.0, 10.0])
        );
        ellipse.press(begun(None), &down([10.0, 10.0]));
        assert_eq!(
            ellipse.release(&up([12.0, 30.0]), 1.0).unwrap().picked,
            Picked::Ellipse([10.0, 10.0, 40.0, 20.0])
        );
    }

    #[test]
    fn the_sides_of_a_rectangle_lie_on_whole_pixels_and_an_ellipse_lies_where_it_is_dragged() {
        let mut rect = marquee(Settings::default());
        rect.press(begun(None), &down([10.25, 20.75]));
        assert_eq!(
            rect.release(&up([50.25, 40.25]), 1.0).unwrap().picked,
            Picked::Rect([10.0, 21.0, 40.0, 19.0])
        );
        let mut ellipse = marquee(Settings {
            shape: Outline::Ellipse,
            ..Settings::default()
        });
        ellipse.press(begun(None), &down([10.25, 20.75]));
        assert_eq!(
            ellipse.release(&up([50.25, 40.25]), 1.0).unwrap().picked,
            Picked::Ellipse([10.25, 20.75, 40.0, 19.5])
        );
    }

    #[test]
    fn a_click_of_the_marquee_drops_the_selection_where_it_replaces_it_and_asks_nothing_else() {
        let click = |selection: Option<String>, shift: bool| {
            let mut tool = marquee(Settings::default());
            tool.press(
                begun(selection),
                &event(PointerKind::Down, [10.0, 10.0], shift, false),
            );
            // Two device pixels from the press is still a click.
            tool.release(&event(PointerKind::Up, [11.0, 10.0], shift, false), 2.0)
        };
        let dropped = click(Some(hash(7)), false).expect("a click in place of the selection");
        assert_eq!(dropped.picked, Picked::Nothing);
        assert_eq!(dropped.mode, Mode::Replace);
        let clear = click(None, false).expect("the selection may have changed since the press");
        assert_eq!(clear.picked, Picked::Nothing);
        assert_eq!(clear.mode, Mode::Replace);
        let photo = &clear.begun.photo;
        assert_eq!(
            super::dropped(photo, &clear.begun.look),
            Vec::<serde_json::Value>::new()
        );
        assert_eq!(
            super::dropped(photo, &dropped.begun.look),
            [select::selection_op(photo, None)]
        );
        assert_eq!(click(None, true), None);
        assert_eq!(click(Some(hash(7)), true), None);
        // Three device pixels from it is a drag, and it is drawn.
        let mut tool = marquee(Settings::default());
        tool.press(begun(None), &down([10.0, 10.0]));
        assert_eq!(tool.outline(2.0), None);
        assert!(tool.follow(&moved([11.5, 10.0]), 2.0));
        assert_ne!(tool.outline(2.0), None);
    }

    #[test]
    fn the_outline_of_a_drag_is_drawn_through_its_corners_taken_back_through_the_frame() {
        let frame = Frame {
            angle: 10.0,
            ..Frame::default()
        };
        let framing = Framing::new((120, 80), Dihedral::IDENTITY, &frame);
        let mut tool = marquee(Settings::default());
        tool.press(begun(None), &down([30.0, 20.0]));
        tool.follow(&moved([90.0, 60.0]), 1.0);
        let outline = tool.outline(1.0).unwrap();
        assert_eq!(
            outline,
            [
                [30.0, 20.0],
                [90.0, 20.0],
                [90.0, 60.0],
                [30.0, 60.0],
                [30.0, 20.0]
            ]
        );
        let drawn = on_picture(&outline, &framing, None);
        let back: Vec<[f64; 2]> = outline
            .iter()
            .map(|point| {
                let (x, y) = framing.stored_of_output((point[0], point[1]));
                [x, y]
            })
            .collect();
        assert_eq!(drawn, back);
        // Its sides are turned on the picture: its top corners are not on one row of it.
        assert!((drawn[0][1] - drawn[1][1]).abs() > 1.0);
        // An ellipse is closed on its first point, of more points the larger it is drawn.
        let ellipse = outline_of(Outline::Ellipse, [30.0, 20.0, 60.0, 40.0], 1.0);
        assert_eq!(ellipse.first(), ellipse.last());
        assert!(outline_of(Outline::Ellipse, [30.0, 20.0, 60.0, 40.0], 4.0).len() > ellipse.len());
    }

    #[test]
    fn where_the_legs_bend_the_lines_of_the_output_an_outline_is_drawn_through_points_along_them() {
        let reshape = Reshape {
            legs: 1.0,
            band: Some([100.0, 300.0]),
            ..Reshape::styled(Style::Natural, 1.0)
        };
        let look = Look {
            layers: vec![
                layer("y1", LayerContent::Reshape(Box::new(reshape))),
                layer(layers::GRADE_LAYER, LayerContent::Grade),
            ],
            ..Look::new("Original")
        };
        let grown = stack::legs(&look, (200, 400), Dihedral::IDENTITY).expect("the legs grow it");
        let legs: &LegsMap = &grown;
        let framing = Framing::new(legs.grown(), Dihedral::IDENTITY, &Frame::default());
        let line = [[20.0, 50.0], [180.0, 410.0]];
        let drawn = on_picture(&line, &framing, Some(legs));
        assert!(drawn.len() > line.len(), "{drawn:?}");
        // Its ends are where the frame and the legs take them back.
        let back = |point: [f64; 2]| {
            let (x, y) = legs.picture_of_grown(framing.stored_of_output((point[0], point[1])));
            [x, y]
        };
        assert_eq!(drawn.first().copied(), Some(back(line[0])));
        assert_eq!(drawn.last().copied(), Some(back(line[1])));
    }

    #[test]
    fn a_line_of_more_points_than_are_taken_is_thinned_to_them_its_ends_kept() {
        let many: Vec<[f64; 2]> = (0..250_001_u32)
            .map(|at| [f64::from(at % 1000), f64::from(at / 1000)])
            .collect();
        for most in [100_000, MOST_MARKED] {
            let kept = thinned(&many, most);
            assert!(kept.len() <= most, "{} of {most}", kept.len());
            assert_eq!(kept.first(), many.first());
            assert_eq!(kept.last(), many.last());
        }
        assert_eq!(thinned(&many[..10], MOST_MARKED), many[..10].to_vec());
    }

    #[test]
    fn the_options_of_the_marquee_are_merged_over_its_own_and_refused_out_of_their_bounds() {
        let settings = Settings::default()
            .merged(&json!({"shape": "ellipse", "feather": 4, "aspect": [16, 9]}))
            .unwrap();
        assert_eq!(
            settings,
            Settings {
                shape: Outline::Ellipse,
                mode: Mode::Replace,
                feather: 4.0,
                aspect: Some([16.0, 9.0]),
            }
        );
        // Only what is given changes; an aspect of null is taken away.
        assert_eq!(
            settings
                .merged(&json!({"mode": "intersect", "aspect": null}))
                .unwrap(),
            Settings {
                mode: Mode::Intersect,
                aspect: None,
                ..settings
            }
        );
        assert_eq!(settings.merged(&Value::Null).unwrap(), settings);
        for (aspect, ratio) in [([2000, 1], MOST_RATIO), ([1, 2000], 1.0 / MOST_RATIO)] {
            assert_eq!(
                settings.merged(&json!({"aspect": aspect})).unwrap().aspect,
                Some([ratio, 1.0])
            );
        }
        for wrong in [
            json!({"shape": "star"}),
            json!({"feather": -1}),
            json!({"feather": 1001}),
            json!({"aspect": [0, 1]}),
            json!({"aspect": [1, -2]}),
            json!({"mode": "xor"}),
            json!({"size": 40}),
            json!("marquee"),
        ] {
            assert_eq!(
                settings.merged(&wrong).unwrap_err().reason,
                "options",
                "{wrong}"
            );
        }
    }

    #[test]
    fn a_marquee_dragged_on_a_straightened_photo_selects_the_polygon_of_the_picture_under_it() {
        let frame = Frame {
            angle: 10.0,
            ..Frame::default()
        };
        let Some(mut fixture) = Fixture::new((120, 80), &frame, |_, _| [128, 128, 128]) else {
            return;
        };
        let mut tool = marquee(Settings::default());
        tool.press(fixture.begun(), &down([30.2, 20.4]));
        let asked = tool.release(&up([90.6, 60.3]), 1.0).expect("a drag");
        // The sides of the rectangle lie on whole output pixels.
        let rect = [30.0, 20.0, 61.0, 40.0];
        assert_eq!(asked.picked, Picked::Rect(rect));
        let ops = fixture.ops_of(&asked);
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0]["op"], "set_photo_selection");
        let corners = [[30.0, 20.0], [91.0, 20.0], [91.0, 60.0], [30.0, 60.0]];
        let under: Vec<[f64; 2]> = corners
            .iter()
            .map(|corner| {
                select::picture_of_output(&fixture.project, &fixture.drawer, "p1", *corner).unwrap()
            })
            .collect();
        // Each corner is where the frame takes it back.
        for (corner, at) in corners.iter().zip(&under) {
            let stored = fixture.framing.stored_of_output((corner[0], corner[1]));
            assert!(
                (stored.0 - at[0]).abs() < 1e-6 && (stored.1 - at[1]).abs() < 1e-6,
                "{corner:?} is at {at:?}, not {stored:?}"
            );
        }
        // The rectangle of the output is the polygon of the picture under it, turned against
        // its rows.
        let mask = fixture.mask_of(&ops[0]);
        assert_eq!(mask, raster::polygon(120, 80, &under));
        assert_ne!(mask, raster::rect(120, 80, rect));
        // The same drag on the selection that it made asks nothing more.
        let made = ops[0]["selection"]["mask"].as_str().unwrap().to_owned();
        fixture.select(Hash(made));
        let again = Selecting {
            begun: fixture.begun(),
            ..asked
        };
        assert_eq!(fixture.ops_of(&again), [] as [Value; 0]);
    }

    #[test]
    fn the_marquee_bound_draws_its_outline_while_it_is_dragged_and_commits_as_it_is_let_go() {
        let Some(mut fixture) = Fixture::new((120, 80), &Frame::default(), |_, _| [90, 90, 90])
        else {
            return;
        };
        let spec = ToolSpec {
            kind: "marquee".into(),
            layer: None,
            paint: Paint::Pixels,
            name: None,
            options: json!({"shape": "ellipse"}),
        };
        let mut tool = make(&spec, &mut fixture.context()).unwrap();
        assert_eq!(tool.cursor(), Cursor::Crosshair);
        let pressed = tool
            .pointer(&mut fixture.context(), &down([10.0, 10.0]))
            .unwrap();
        assert!(matches!(pressed, Changed::Nothing));
        assert_eq!(tool.marks(&fixture.context()), ToolMarks::default());
        let dragged = tool
            .pointer(&mut fixture.context(), &moved([50.0, 30.0]))
            .unwrap();
        assert!(matches!(dragged, Changed::Marks));
        let marks = tool.marks(&fixture.context());
        assert_eq!(marks.lines.len(), 1);
        let line = &marks.lines[0];
        assert_eq!(line.first(), line.last());
        let inside = |value: f64, low: f64, high: f64| (low - 1e-9..=high + 1e-9).contains(&value);
        assert!(
            line.iter()
                .all(|point| inside(point[0], 10.0, 50.0) && inside(point[1], 10.0, 30.0)),
            "{line:?}"
        );
        let released = tool
            .pointer(&mut fixture.context(), &up([50.0, 30.0]))
            .unwrap();
        let Changed::Commit(commit) = released else {
            panic!("a drag let go commits");
        };
        assert_eq!(commit.staged, [] as [Digest; 0]);
        let project: &Project = &fixture.project;
        assert!(
            !(commit.check)(project),
            "nothing is held before the finish of the commit has read the project"
        );
        assert_eq!(tool.marks(&fixture.context()), ToolMarks::default());
        // Esc drops a drag under way.
        tool.pointer(&mut fixture.context(), &down([10.0, 10.0]))
            .unwrap();
        tool.pointer(&mut fixture.context(), &moved([60.0, 40.0]))
            .unwrap();
        let cancelled = tool.action(&mut fixture.context(), Action::Cancel).unwrap();
        assert!(matches!(cancelled, Changed::Marks));
        let after = tool
            .pointer(&mut fixture.context(), &up([60.0, 40.0]))
            .unwrap();
        assert!(matches!(after, Changed::Marks));
        assert_eq!(tool.marks(&fixture.context()), ToolMarks::default());
    }
}
