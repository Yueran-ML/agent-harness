//! Selections of photos (photo plan P13; spec §8): what is selected of the picture of the current
//! version of a photo, as the selection tools of Photoshop select it, kept as the version's
//! `selection`, a mask of its picture (`clavilux_model::layers::Selection`); and the methods
//! that make one, that copy what one selects into a new layer, and that give new layers and masks
//! the empty sets they start from.
//!
//! - `photo.select` (here): a new selection made of a shape and of the selection that the version
//!   has, set by one `set_photo_selection`, one step, none where nothing changes.
//! - `photo.selection.copy` ([`copy`]): the selected pixels of a pixel layer, or of everything
//!   below the grade layer, as a new pixel layer, which is answered and not added; `cut` also
//!   clears them from the layer, one step.
//! - `photo.empty` ([`empty`]): the empty set of a format and a cell for the picture of the current
//!   version, written and answered.
//!
//! The functions under `photo.select` apply nothing ([`selected`], [`combined`], [`selection_op`],
//! [`picture_of_output`]): the selection tools call them as a stroke is committed, and the jobs of
//! the selections by AI as they run, and apply the operation themselves.
//!
//! # Spaces
//!
//! A selection is of the picture (spec §2): an `r8` set of cell 1 of the picture's size, the
//! stored size of the still that the version starts from, 255 selected. Shapes are given in
//! output pixels, the grown picture as its frame shows it, and are taken to the picture through
//! the frame and the legs map ([`shapes`]): a rectangle of a straightened photo is a polygon of the
//! picture. The wand and the colour range compare what the output shows ([`wand`], [`range`]), and
//! each pixel of the picture then takes what the output pixel that it is drawn at has.
//!
//! # Combining
//!
//! The mask that a shape makes is feathered by `feather` (a Gaussian of σ = feather / 2) and laid
//! on the selection by `mode`: in its place (replace), the more of the two (add), the selection
//! less the mask (subtract), the less of the two (intersect). A mask of nothing is no selection
//! (`null`). `invert` and `modify` change the selection itself, whatever the mode, and are
//! feathered too.

mod copy;
mod empty;
mod range;
mod shapes;
#[cfg(test)]
mod tests;
mod wand;

thread_local! {
    // A prober executes synchronously on one blocking worker. Never attach an owner to
    // its shared drawer, which is later reused by a different connection.
    static PROBE_OWNER: std::cell::RefCell<Option<crate::queue::Sender>> = const {
        std::cell::RefCell::new(None)
    };
}

pub(super) struct ProbeOwner(Option<crate::queue::Sender>);

impl ProbeOwner {
    pub(super) fn for_client(sender: Option<crate::queue::Sender>) -> Self {
        Self(PROBE_OWNER.replace(sender))
    }
}

impl Drop for ProbeOwner {
    fn drop(&mut self) {
        PROBE_OWNER.set(self.0.take());
    }
}

fn check_owner() -> Result<(), Fault> {
    if PROBE_OWNER
        .with_borrow(|sender| sender.as_ref().is_some_and(crate::queue::Sender::is_closed))
    {
        return Err(refused(
            "cancelled",
            "the connection that asked for the selection ended",
        ));
    }
    Ok(())
}

use std::sync::Arc;

use clavilux_model::grade::Qualifier;
use clavilux_model::layers::{self, Affine, Hash, Layer};
use clavilux_model::{Look, Photo, Project};
use clavilux_pixels::raster::{self, Combine};
use clavilux_pixels::{
    read_r8, write_r8, Digest, Format, PixelsError, Plane, Rect, Store, TileSet,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::draw;
use super::geometry::{Area, Dihedral, Framing};
use super::jobs::EngineParts;
use super::stack::{self, LegsMap};
use super::Drawer;
use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Reply};

/// The most points of a polygon of `photo.select`.
pub const MOST_POINTS: usize = 100_000;

/// The most pixels that `photo.select` feathers a mask by, or modifies the selection by.
pub const MOST_PX: f64 = 1000.0;

/// The tolerance of the wand where none is given: Photoshop's.
pub const TOLERANCE: u8 = 32;

/// What `photo.select` takes, as its refusals show it.
const SELECT_TAKES: &str = r#"{"photo": "p1", "shape": {"kind": "rect", "x": 10, "y": 10, "width": 200, "height": 100}, "mode"?: "replace" | "add" | "subtract" | "intersect", "feather"?: 0, "antialias"?: true, "revision"?: 7}"#;

/// A shape of `photo.select`, read from its JSON (`shape`, [`Shape::read`]), in output pixels.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "a shape is read, made into a mask and let go"
)]
pub enum Shape {
    /// The rectangle `[x, y, width, height]`.
    Rect([f64; 4]),
    /// The ellipse within the rectangle `[x, y, width, height]`.
    Ellipse([f64; 4]),
    /// A polygon of 3 to [`MOST_POINTS`] points, closed from the last back to the first, by the
    /// even-odd rule.
    Polygon(Vec<[f64; 2]>),
    /// What the magic wand finds like the pixel at `at` (spec §8.3): of the photo as it is shown
    /// where `all_layers`, else of the pixel layer `layer` alone (of the background where none is
    /// named).
    Wand {
        at: [f64; 2],
        tolerance: u8,
        contiguous: bool,
        all_layers: bool,
        layer: Option<String>,
    },
    /// The key of the qualifier of a corrector, on the photo shown (spec §8.3).
    Range(Qualifier),
    /// The whole picture.
    All,
    /// Nothing.
    None,
    /// The inverse of the selection: of none, the whole picture.
    Invert,
    /// The mask of layer `layer`, or, `alpha`, the alpha of that pixel layer on the picture.
    Layer { layer: String, alpha: bool },
    /// The selection modified by `px` pixels (spec §8.2).
    Modify { by: Modify, px: f64 },
}

/// How `photo.select` modifies the selection (`{"kind": "modify", "by"}`, spec §8.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Modify {
    /// Grown by an exact distance, its edge anti-aliased by a pixel.
    Expand,
    /// Shrunk so.
    Contract,
    /// Blurred by a Gaussian of σ = px / 2.
    Feather,
    /// Blurred so, and cut again at 128 with an edge of a pixel.
    Smooth,
}

/// How the mask that a shape makes is laid on the selection.
#[derive(Clone, Copy)]
pub struct Options {
    /// How it is laid on the selection.
    pub mode: Combine,
    /// How many pixels it is feathered by first (a Gaussian of σ = feather / 2); 0 for none.
    pub feather: f64,
    /// Whether the edges of rectangles, ellipses, polygons and of what the wand finds are
    /// anti-aliased.
    pub antialias: bool,
}

impl Default for Options {
    /// What `photo.select` takes where nothing is said: in place of the selection, not
    /// feathered, anti-aliased.
    fn default() -> Self {
        Options {
            mode: Combine::Replace,
            feather: 0.0,
            antialias: true,
        }
    }
}

/// A shape as `photo.select` is given it, by its `kind`.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[allow(clippy::large_enum_variant, reason = "a shape is read and let go")]
enum Written {
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    Ellipse {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    Polygon {
        points: Vec<[f64; 2]>,
    },
    Wand {
        x: f64,
        y: f64,
        #[serde(default = "tolerance")]
        tolerance: u8,
        #[serde(default = "yes")]
        contiguous: bool,
        #[serde(default)]
        all_layers: Option<bool>,
        #[serde(default)]
        layer: Option<String>,
    },
    Range {
        qualifier: Qualifier,
    },
    All,
    None,
    Invert,
    Layer {
        layer: String,
        of: Of,
    },
    Modify {
        by: Modify,
        px: f64,
    },
}

/// What of a layer `{"kind": "layer"}` selects.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Of {
    Mask,
    Alpha,
}

/// How `photo.select` lays the mask on the selection, as it is written.
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
}

impl Mode {
    fn combine(self) -> Combine {
        match self {
            Mode::Replace => Combine::Replace,
            Mode::Add => Combine::Add,
            Mode::Subtract => Combine::Subtract,
            Mode::Intersect => Combine::Intersect,
        }
    }
}

fn tolerance() -> u8 {
    TOLERANCE
}

fn yes() -> bool {
    true
}

impl Shape {
    /// The shape that `shape`, its JSON as `photo.select` takes it, is.
    ///
    /// # Errors
    /// It is no shape (`-32602`, `shape`), or one out of its bounds (`points`, `px`).
    pub fn read(shape: &Value) -> Result<Shape, Fault> {
        // The shape is not written into the message: a polygon may have 100 000 points.
        let written = Written::deserialize(shape).map_err(|error| {
            refused(
                "shape",
                format!("that is not a shape of photo.select: {error}"),
            )
        })?;
        shape_of(written)
    }
}

/// The shape that `written` is, checked.
fn shape_of(written: Written) -> Result<Shape, Fault> {
    Ok(match written {
        Written::Rect {
            x,
            y,
            width,
            height,
        } => Shape::Rect([x, y, width, height]),
        Written::Ellipse {
            x,
            y,
            width,
            height,
        } => Shape::Ellipse([x, y, width, height]),
        Written::Polygon { points } => {
            if !(3..=MOST_POINTS).contains(&points.len()) {
                return Err(refused(
                    "points",
                    format!(
                        "a polygon has 3 to {MOST_POINTS} points, not {}",
                        points.len()
                    ),
                ));
            }
            Shape::Polygon(points)
        }
        Written::Wand {
            x,
            y,
            tolerance,
            contiguous,
            all_layers,
            layer,
        } => {
            if all_layers == Some(true) && layer.is_some() {
                return Err(refused(
                    "shape",
                    "a wand layer requires all_layers to be false".to_owned(),
                ));
            }
            Shape::Wand {
                at: [x, y],
                tolerance,
                contiguous,
                all_layers: all_layers.unwrap_or(layer.is_none()),
                layer,
            }
        }
        Written::Range { qualifier } => Shape::Range(qualifier),
        Written::All => Shape::All,
        Written::None => Shape::None,
        Written::Invert => Shape::Invert,
        Written::Layer { layer, of } => Shape::Layer {
            layer,
            alpha: of == Of::Alpha,
        },
        Written::Modify { by, px } => Shape::Modify {
            by,
            px: checked_px("px", px)?,
        },
    })
}

/// `px`, a number of pixels named `what`, where it is from 0 to [`MOST_PX`].
///
/// # Errors
/// It is not (`-32602`, `what`).
fn checked_px(what: &str, px: f64) -> Result<f64, Fault> {
    if (0.0..=MOST_PX).contains(&px) {
        Ok(px)
    } else {
        Err(refused(
            what,
            format!("{what} is from 0 to {MOST_PX} pixels, not {px}"),
        ))
    }
}

/// How the current version of a photo is placed: the size of its picture, how its grown picture
/// is framed, and the legs map between the grown picture and the picture (spec §2, §6.7).
struct Placement {
    /// The picture size: the stored size of the still that the version starts from.
    picture: (u32, u32),
    /// How the grown picture is framed.
    framing: Framing,
    /// The legs map, where the picture grows.
    legs: Option<Arc<LegsMap>>,
    /// From the grown picture (stored) to the output, and back: a turn and a mirror, a
    /// straightening and a crop, which are affine.
    to_output: Affine,
    to_grown: Affine,
}

impl Placement {
    /// How the current version of photo `photo` of `project` is placed, its picture read by
    /// `drawer` where it is not kept.
    ///
    /// # Errors
    /// There is no such photo or version (`-32602`), or its picture cannot be read (`-32002`).
    fn of(project: &Project, drawer: &Drawer, photo: &str) -> Result<Placement, Fault> {
        let (_, media) = draw::photo_of(project, photo)?;
        let look = current_look(project, photo)?;
        let picture = picture_size(project, drawer, photo)?;
        Ok(Placement::new(picture, draw::upright_of(media), look))
    }

    /// How a version of `look` of a picture of `picture` pixels, put upright by `upright`, is
    /// placed: as `Drawer::draw` frames it (spec §6.1, step 1).
    fn new(picture: (u32, u32), upright: Dihedral, look: &Look) -> Placement {
        let grown = stack::canvas_size(picture, upright, look);
        Placement::with(
            picture,
            Framing::new(grown, upright, &look.frame),
            stack::legs(look, picture, upright),
        )
    }

    /// A picture of `picture` pixels whose grown picture is framed by `framing`, through `legs`.
    fn with(picture: (u32, u32), framing: Framing, legs: Option<Arc<LegsMap>>) -> Placement {
        let at = |x: f64, y: f64| framing.output_of_shown(framing.shown_of_stored((x, y)));
        let origin = at(0.0, 0.0);
        let across = at(1.0, 0.0);
        let down = at(0.0, 1.0);
        let to_output = Affine([
            across.0 - origin.0,
            across.1 - origin.1,
            down.0 - origin.0,
            down.1 - origin.1,
            origin.0,
            origin.1,
        ]);
        // A turn, a mirror and a straightening are always undone.
        let to_grown = to_output.inverse().unwrap_or(Affine::IDENTITY);
        Placement {
            picture,
            framing,
            legs,
            to_output,
            to_grown,
        }
    }

    /// The picture pixels of an output point (`Framing::stored_of_output`, then the legs map).
    fn picture_of_output(&self, point: [f64; 2]) -> [f64; 2] {
        let grown = self.to_grown.apply((point[0], point[1]));
        let (x, y) = self
            .legs
            .as_ref()
            .map_or(grown, |legs| legs.picture_of_grown(grown));
        [x, y]
    }

    /// The output point of a point of the picture.
    fn output_of_picture(&self, point: [f64; 2]) -> [f64; 2] {
        let at = (point[0], point[1]);
        let grown = self
            .legs
            .as_ref()
            .map_or(at, |legs| legs.grown_of_picture(at));
        let (x, y) = self.output_of_grown(grown);
        [x, y]
    }

    /// The output point of a point of the grown picture (stored).
    fn output_of_grown(&self, point: (f64, f64)) -> (f64, f64) {
        self.to_output.apply(point)
    }

    /// Where the centre of each column and of each row of the picture is in the grown picture
    /// (stored). The legs stretch one axis of the stored picture, each place along it by its
    /// place alone (spec §6.7), so the columns and the rows are told apart.
    fn grown_axes(&self) -> (Vec<f64>, Vec<f64>) {
        let (width, height) = self.picture;
        let middle = (f64::from(width) / 2.0, f64::from(height) / 2.0);
        let grown = |point: (f64, f64)| {
            self.legs
                .as_ref()
                .map_or(point, |legs| legs.grown_of_picture(point))
        };
        let across = (0..width)
            .map(|x| grown((f64::from(x) + 0.5, middle.1)).0)
            .collect();
        let down = (0..height)
            .map(|y| grown((middle.0, f64::from(y) + 0.5)).1)
            .collect();
        (across, down)
    }

    /// The pixels of the picture that `block` of the grid of the output at `scale` is drawn
    /// from: its corners taken to the picture, two pixels more about them, within the picture;
    /// none where none is.
    fn picture_rect(&self, block: Block, scale: f64) -> Option<Block> {
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for (x, y) in block.corners() {
            let at = self.picture_of_output([f64::from(x) / scale, f64::from(y) / scale]);
            low = [low[0].min(at[0]), low[1].min(at[1])];
            high = [high[0].max(at[0]), high[1].max(at[1])];
        }
        let (width, height) = self.picture;
        let found = Block {
            x0: held(low[0].floor() - 2.0, width),
            y0: held(low[1].floor() - 2.0, height),
            x1: held(high[0].ceil() + 2.0, width),
            y1: held(high[1].ceil() + 2.0, height),
        };
        (found.x0 < found.x1 && found.y0 < found.y1).then_some(found)
    }

    /// The box, in output pixels within the output, of what `mask` (over the picture) selects;
    /// none where it selects nothing there.
    fn bounds_on_output(&self, mask: &Plane<u8>) -> Option<[u32; 4]> {
        let [x, y, width, height] = raster::bounds(mask)?;
        let (left, top) = (f64::from(x), f64::from(y));
        let (right, bottom) = (f64::from(x + width), f64::from(y + height));
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for corner in [[left, top], [right, top], [left, bottom], [right, bottom]] {
            let at = self.output_of_picture(corner);
            low = [low[0].min(at[0]), low[1].min(at[1])];
            high = [high[0].max(at[0]), high[1].max(at[1])];
        }
        let (columns, rows) = self.framing.output;
        let x0 = held(low[0].floor(), columns);
        let y0 = held(low[1].floor(), rows);
        let x1 = held(high[0].ceil(), columns);
        let y1 = held(high[1].ceil(), rows);
        (x0 < x1 && y0 < y1).then_some([x0, y0, x1 - x0, y1 - y0])
    }
}

/// The new mask that `shape` makes of the current version of `photo`, combined with its selection
/// now by `options`, persisted where `persist` (else staged); none where it selects nothing. The
/// wand and the range draw the photo with `drawer` by tiles. Nothing is applied: the caller
/// applies [`selection_op`] of it.
///
/// # Errors
/// There is no such photo or version, or a layer that the shape names (`-32602`); a shape out of
/// its bounds; a set that it reads is not in the store or not of its kind (`missing_pixels`,
/// `pixels_format`); the picture cannot be read (`-32002`) or drawn (`-32004`).
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the selection tools and the fill of the next wave call it as a stroke ends"
    )
)]
pub fn selected(
    store: &Store,
    drawer: &mut Drawer,
    project: &Project,
    photo: &str,
    shape: &Shape,
    options: &Options,
    persist: bool,
) -> Result<Option<Hash>, Fault> {
    let (mask, _) = mask_of(store, drawer, project, photo, shape, options)?;
    mask.map(|mask| write_mask(store, &mask, persist))
        .transpose()
}

/// A mask of the picture's size (picture pixels) combined with the selection now, `old`, by
/// `options` (feathered first by its `feather`), persisted where `persist` (else staged); none
/// where it selects nothing.
///
/// # Errors
/// The selection now is not in the store or not a mask (`missing_pixels`, `pixels_format`), or a
/// set cannot be written.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the selections by AI of the next wave lay their masks on the selection by it"
    )
)]
pub fn combined(
    store: &Store,
    old: Option<&Hash>,
    new: &Plane<u8>,
    options: &Options,
    persist: bool,
) -> Result<Option<Hash>, Fault> {
    let size = (new.width, new.height);
    let old = if matches!(options.mode, Combine::Replace) {
        None
    } else {
        old.map(|old| read_mask(store, old, size)).transpose()?
    };
    shapes::combine_planes(old.as_ref(), new.clone(), options)
        .map(|mask| write_mask(store, &mask, persist))
        .transpose()
}

/// `set_photo_selection` of `photo` to `mask` (none: no selection), as JSON.
#[must_use]
pub fn selection_op(photo: &str, mask: Option<&Hash>) -> Value {
    json!({
        "op": "set_photo_selection",
        "photo": photo,
        "selection": mask.map(|mask| json!({"mask": mask.0})),
    })
}

/// The picture pixels of an output point of the current version of `photo` (its framing and its
/// legs map).
///
/// # Errors
/// There is no such photo or version (`-32602`), or its picture cannot be read (`-32002`).
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the selections by AI of the next wave take their points to the picture by it"
    )
)]
pub fn picture_of_output(
    project: &Project,
    drawer: &Drawer,
    photo: &str,
    point: [f64; 2],
) -> Result<[f64; 2], Fault> {
    Ok(Placement::of(project, drawer, photo)?.picture_of_output(point))
}

/// The mask, over the picture, of the selection of the current version of `photo` that `shape`
/// makes by `options` (none: nothing selected), and how the version is placed. Nothing is
/// written.
fn mask_of(
    store: &Store,
    drawer: &mut Drawer,
    project: &Project,
    photo: &str,
    shape: &Shape,
    options: &Options,
) -> Result<(Option<Plane<u8>>, Placement), Fault> {
    let look = current_look(project, photo)?;
    let placement = Placement::of(project, drawer, photo)?;
    let picture = placement.picture;
    let old = look.selection.as_ref().map(|selection| &selection.mask);
    let read_old = || old.map(|mask| read_mask(store, mask, picture)).transpose();
    let new = match shape {
        Shape::Rect(rect) => shapes::rect(&placement, *rect, options.antialias),
        Shape::Ellipse(rect) => shapes::ellipse(&placement, *rect, options.antialias),
        Shape::Polygon(points) => shapes::polygon(&placement, points, options.antialias),
        Shape::Wand {
            at,
            tolerance,
            contiguous,
            all_layers,
            layer,
        } => {
            let click = wand::Click {
                at: *at,
                tolerance: *tolerance,
                contiguous: *contiguous,
                all_layers: *all_layers,
                layer: layer.as_deref(),
                antialias: options.antialias,
            };
            wand::selected(store, drawer, project, photo, &placement, &click)?
        }
        Shape::Range(qualifier) => range::key(drawer, project, photo, &placement, qualifier)?,
        Shape::All => Plane::new(picture.0, picture.1, 255),
        Shape::Layer { layer, alpha } => shapes::of_layer(store, look, layer, *alpha, picture)?,
        Shape::None => {
            // Nothing added to the selection, or taken from it, leaves it.
            let kept = matches!(options.mode, Combine::Add | Combine::Subtract);
            let mask = if kept { read_old()? } else { None };
            return Ok((mask.and_then(shapes::selecting), placement));
        }
        Shape::Invert => {
            let inverse = shapes::inverted(read_old()?.as_ref(), picture);
            let mask = shapes::feathered(inverse, options.feather);
            return Ok((shapes::selecting(mask), placement));
        }
        Shape::Modify { by, px } => {
            let mask = read_old()?
                .map(|old| shapes::feathered(shapes::modified(&old, *by, *px), options.feather));
            return Ok((mask.and_then(shapes::selecting), placement));
        }
    };
    let old = if matches!(options.mode, Combine::Replace) {
        None
    } else {
        read_old()?
    };
    Ok((
        shapes::combine_planes(old.as_ref(), new, options),
        placement,
    ))
}

/// The picture size of the current version of photo `photo` of `project` (spec §2): the stored
/// size of the still that it starts from, read through the library of `drawer` where it is not
/// kept.
///
/// # Errors
/// There is no such photo or version (`-32602`), or its picture cannot be read (`-32002`).
fn picture_size(project: &Project, drawer: &Drawer, photo: &str) -> Result<(u32, u32), Fault> {
    empty::picture_of(drawer.library(), project, photo)
}

/// The current version of photo `photo` of `project`.
///
/// # Errors
/// There is no such photo, or it has no current version (`-32602`).
fn current_look<'p>(project: &'p Project, photo: &str) -> Result<&'p Look, Fault> {
    let (found, _) = draw::photo_of(project, photo)?;
    found.current().ok_or_else(|| no_version(found))
}

/// The refusal of a photo whose `version` is not one of its versions.
fn no_version(photo: &Photo) -> Fault {
    refused(
        "version",
        format!("photo {} has no version {}", photo.id, photo.version),
    )
}

/// The layer `id` of `look`.
///
/// # Errors
/// There is none (`-32602`, `missing`).
fn layer_of<'l>(look: &'l Look, id: &str) -> Result<&'l Layer, Fault> {
    layers::find(&look.layers, id)
        .map(|(_, layer)| layer)
        .ok_or_else(|| {
            Fault::params(format!(
                "there is no layer {id} in the current version of the photo"
            ))
            .with_data(json!({"reason": "missing", "layer": id}))
        })
}

/// The refusal (`-32602`) of params for `reason`.
fn refused(reason: &str, message: impl Into<String>) -> Fault {
    Fault::params(message).with_data(json!({"reason": reason}))
}

/// What the pixel store could not do, as the protocol refuses it: a set or a tile that is not
/// there (`missing_pixels`, with its hash), one of another kind (`pixels_format`), a rectangle
/// outside a set (`pixels_size`), a file that cannot be read or written (`-32002`).
fn pixels_fault(error: &PixelsError) -> Fault {
    match error {
        PixelsError::Missing(digest) => {
            Fault::params(format!("the pixel store has no {}", digest.hex()))
                .with_data(json!({"reason": "missing_pixels", "hash": digest.hex()}))
        }
        PixelsError::Format(message) => {
            Fault::params(message.clone()).with_data(json!({"reason": "pixels_format"}))
        }
        PixelsError::Outside => {
            Fault::params(error.to_string()).with_data(json!({"reason": "pixels_size"}))
        }
        PixelsError::Corrupt(_) | PixelsError::Io(_) => {
            Fault::new(rpc::CANNOT_READ, error.to_string())
        }
    }
}

/// The digest of the set that `hash` names.
///
/// # Errors
/// It is not 64 lowercase hexadecimal digits (`-32602`, `hash`).
fn digest_of(hash: &Hash) -> Result<Digest, Fault> {
    Digest::parse(&hash.0).ok_or_else(|| {
        refused(
            "hash",
            format!("{} is not the hash of a set of the pixel store", hash.0),
        )
    })
}

/// The hash that names `digest` in a project.
fn hash_of(digest: Digest) -> Hash {
    Hash(digest.hex())
}

/// The mask that `hash` names, `width × height` of it from its top left (its fill beyond it).
///
/// # Errors
/// It is not in the store (`missing_pixels`), or not of `r8` (`pixels_format`).
fn read_mask(store: &Store, hash: &Hash, (width, height): (u32, u32)) -> Result<Plane<u8>, Fault> {
    let set = store
        .set(&digest_of(hash)?)
        .map_err(|error| pixels_fault(&error))?;
    let whole = Rect {
        x0: 0,
        y0: 0,
        x1: i64::from(width),
        y1: i64::from(height),
    };
    read_r8(store, &set, whole, 0).map_err(|error| pixels_fault(&error))
}

/// `mask` written as an `r8` set of cell 1 of its size, only the tiles that are not 0 kept:
/// stored where `persist`, else staged under a provisional hash.
///
/// # Errors
/// A tile or the set cannot be written (`-32002`).
fn write_mask(store: &Store, mask: &Plane<u8>, persist: bool) -> Result<Hash, Fault> {
    let empty = TileSet::new(Format::R8, mask.width, mask.height, 1);
    let set =
        write_r8(store, &empty, (0, 0), mask, persist).map_err(|error| pixels_fault(&error))?;
    let digest = if persist {
        store.put_set(&set).map_err(|error| pixels_fault(&error))?
    } else {
        store.stage_set(set)
    };
    Ok(hash_of(digest))
}

/// A block of pixels: the columns `x0..x1` and the rows `y0..y1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Block {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl Block {
    /// It as a rectangle of samples.
    fn rect(self) -> Rect {
        Rect {
            x0: i64::from(self.x0),
            y0: i64::from(self.y0),
            x1: i64::from(self.x1),
            y1: i64::from(self.y1),
        }
    }

    fn width(self) -> u32 {
        self.x1 - self.x0
    }

    fn height(self) -> u32 {
        self.y1 - self.y0
    }

    /// Its four corners.
    fn corners(self) -> [(u32, u32); 4] {
        [
            (self.x0, self.y0),
            (self.x1, self.y0),
            (self.x0, self.y1),
            (self.x1, self.y1),
        ]
    }
}

/// The blocks of `edge` pixels a side that a plane of `size` is cut into, row after row from its
/// top left; those at its right and bottom smaller.
fn blocks(size: (u32, u32), edge: u32) -> Vec<Block> {
    let edge = edge.max(1);
    let mut made = Vec::new();
    let mut y0 = 0;
    while y0 < size.1 {
        let y1 = y0.saturating_add(edge).min(size.1);
        let mut x0 = 0;
        while x0 < size.0 {
            let x1 = x0.saturating_add(edge).min(size.0);
            made.push(Block { x0, y0, x1, y1 });
            x0 = x1;
        }
        y0 = y1;
    }
    made
}

/// The areas of `edge` pixels a side that a grid of `size` is drawn in, as [`blocks`].
fn areas(size: (u32, u32), edge: u32) -> Vec<Area> {
    blocks(size, edge)
        .into_iter()
        .map(|block| Area {
            x: block.x0,
            y: block.y0,
            width: block.width(),
            height: block.height(),
        })
        .collect()
}

/// The samples of a plane of `extent` that `block` reads through `map`: its corners mapped, two
/// samples more about them, within the plane; none where none is.
fn rect_through(map: &Affine, block: Block, extent: (u32, u32)) -> Option<Rect> {
    let mut low = (f64::INFINITY, f64::INFINITY);
    let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (x, y) in block.corners() {
        let (u, v) = map.apply((f64::from(x), f64::from(y)));
        low = (low.0.min(u), low.1.min(v));
        high = (high.0.max(u), high.1.max(v));
    }
    let rect = Rect {
        x0: whole(low.0.floor() - 2.0).max(0),
        y0: whole(low.1.floor() - 2.0).max(0),
        x1: whole(high.0.ceil() + 2.0).min(i64::from(extent.0)),
        y1: whole(high.1.ceil() + 2.0).min(i64::from(extent.1)),
    };
    (rect.x0 < rect.x1 && rect.y0 < rect.y1).then_some(rect)
}

/// The value of `plane`, whose sample (0, 0) is sample `origin` of what it was read of, at the
/// place `(x, y)` among those samples: between its samples bilinearly, 0 outside it.
fn bilinear_u8(plane: &Plane<u8>, origin: (i64, i64), x: f64, y: f64) -> f64 {
    let (left, top) = (x.floor(), y.floor());
    let (across, down) = (x - left, y - top);
    let (column, row) = (whole(left) - origin.0, whole(top) - origin.1);
    let at = |right: i64, below: i64| {
        plane
            .get(column + right, row + below)
            .map_or(0.0, f64::from)
    };
    let upper = at(0, 0) + (at(1, 0) - at(0, 0)) * across;
    let lower = at(0, 1) + (at(1, 1) - at(0, 1)) * across;
    upper + (lower - upper) * down
}

/// The sample of `plane` (premultiplied RGBA), whose sample (0, 0) is sample `origin` of what it
/// was read of, at the place `(x, y)` among those samples: bilinearly, transparent outside it.
fn bilinear_rgba(plane: &Plane<[f32; 4]>, origin: (i64, i64), x: f64, y: f64) -> [f32; 4] {
    let (left, top) = (x.floor(), y.floor());
    let (across, down) = (narrow(x - left), narrow(y - top));
    let (column, row) = (whole(left) - origin.0, whole(top) - origin.1);
    let at = |right: i64, below: i64| plane.get(column + right, row + below).unwrap_or([0.0; 4]);
    let mix = |from: [f32; 4], to: [f32; 4], share: f32| -> [f32; 4] {
        std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * share)
    };
    mix(
        mix(at(0, 0), at(1, 0), across),
        mix(at(0, 1), at(1, 1), across),
        down,
    )
}

/// The largest texture that `drawer`'s card draws, each way.
fn most_texture(drawer: &Drawer) -> u32 {
    drawer
        .gpu()
        .device()
        .limits()
        .max_texture_dimension_2d
        .max(1)
}

/// `value`, a share of 255, rounded to a byte and held to 0..=255 (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and held to a byte first"
)]
fn byte(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// `value`, a share of 1, as a byte.
fn unit_byte(value: f32) -> u8 {
    byte(f64::from(value) * 255.0)
}

/// The whole number that `value` is cut to (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    reason = "places of pixels and samples, far within i64"
)]
fn whole(value: f64) -> i64 {
    value as i64
}

/// `value` held to `0..=most`, as a whole number (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 0..=most first"
)]
fn held(value: f64, most: u32) -> u32 {
    value.clamp(0.0, f64::from(most)) as u32
}

/// A count as a float.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of points, far below 2^52"
)]
fn float_of(count: usize) -> f64 {
    count as f64
}

/// `value` rounded up to a count, held to a million million (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to a count of points first"
)]
fn count_of(value: f64) -> usize {
    value.ceil().clamp(0.0, 1.0e12) as usize
}

/// A share between 0 and 1 as a single float.
#[allow(clippy::cast_possible_truncation, reason = "a share between 0 and 1")]
fn narrow(value: f64) -> f32 {
    value as f32
}

/// Whether `method` is one of this module's.
#[must_use]
pub fn is_method(method: &str) -> bool {
    matches!(
        method,
        "photo.select" | "photo.select.preview" | "photo.selection.copy" | "photo.empty"
    )
}

/// `photo.select`, `photo.selection.copy` and `photo.empty`; any other method is not there.
pub async fn call(
    engine: &Engine,
    connection: &Connection,
    kind: session::Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let result = match method {
        "photo.select" => select(engine, connection.sender().clone(), kind, params).await?,
        "photo.select.preview" => preview(engine, params).await?,
        "photo.selection.copy" => copy::call(engine, kind, params).await?,
        "photo.empty" => empty::call(engine, params).await?,
        _ => {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            )
            .into())
        }
    };
    Ok(answer(connection, id, &result))
}

/// The params of `photo.select`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Select {
    photo: String,
    /// Read by [`Shape::read`], so that a shape that is none is refused as such (`shape`).
    shape: Value,
    #[serde(default)]
    mode: Mode,
    #[serde(default)]
    feather: f64,
    #[serde(default = "yes")]
    antialias: bool,
    #[serde(default)]
    revision: Option<u64>,
}

/// A range matte on the output grid. No selection is written or staged.
async fn preview(engine: &Engine, params: Option<&RawValue>) -> Result<Value, Fault> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let asked: Select = rpc::params("photo.select.preview", SELECT_TAKES, params)?;
    let Shape::Range(qualifier) = Shape::read(&asked.shape)? else {
        return Err(Fault::params(
            "photo.select.preview requires a range qualifier",
        ));
    };
    let feather = checked_px("feather", asked.feather)?;
    let parts = engine.parts();
    blocking(move || {
        let project = begun(&parts, asked.revision)?;
        let photo = &asked.photo;
        parts.prober.with(|drawer| {
            drawer.set_pixels(Arc::clone(&parts.pixels));
            let placement = Placement::of(&project, drawer, photo)?;
            let output = placement.framing.output;
            let scale = (512.0 / f64::from(output.0.max(output.1))).min(1.0);
            let mask = range::preview(drawer, &project, photo, &qualifier, scale)?;
            let (width, height) = (mask.width, mask.height);
            let mut old = None;
            if !matches!(asked.mode, Mode::Replace) {
                if let Some(selection) = &current_look(&project, photo)?.selection {
                    let source = read_mask(&parts.pixels, &selection.mask, placement.picture)?;
                    let mut down = Plane::new(width, height, 0_u8);
                    let sx = f64::from(output.0) / f64::from(width);
                    let sy = f64::from(output.1) / f64::from(height);
                    for y in 0..height {
                        for x in 0..width {
                            let [px, py] = placement.picture_of_output([
                                (f64::from(x) + 0.5) * sx,
                                (f64::from(y) + 0.5) * sy,
                            ]);
                            down.data[(y * width + x) as usize] =
                                byte(bilinear_u8(&source, (0, 0), px - 0.5, py - 0.5));
                        }
                    }
                    old = Some(down);
                }
            }
            let options = Options {
                mode: asked.mode.combine(),
                feather: feather * scale,
                antialias: asked.antialias,
            };
            let combined = shapes::combine_planes(old.as_ref(), mask, &options)
                .unwrap_or_else(|| Plane::new(width, height, 0_u8));
            let png = super::layer_thumbnails::encode_grey(width, height, &combined.data)
                .ok_or_else(|| {
                    Fault::new(rpc::CANNOT_READ, "could not encode selection preview")
                })?;
            Ok(json!({"png": STANDARD.encode(png), "width": width, "height": height}))
        })
    })
    .await
}

/// `photo.select`: the selection that the shape asked makes, set by one `set_photo_selection`
/// (none where it is the selection the version has); `{revision, empty, bounds}`, the bounds in
/// output pixels.
async fn select(
    engine: &Engine,
    sender: crate::queue::Sender,
    kind: session::Kind,
    params: Option<&RawValue>,
) -> Result<Value, Fault> {
    let asked: Select = rpc::params("photo.select", SELECT_TAKES, params)?;
    let shape = Shape::read(&asked.shape)?;
    let options = Options {
        mode: asked.mode.combine(),
        feather: checked_px("feather", asked.feather)?,
        antialias: asked.antialias,
    };
    let (photo, revision) = (asked.photo, asked.revision);
    let parts = engine.parts();
    blocking(move || {
        let _owner = ProbeOwner::for_client(Some(sender));
        check_owner()?;
        let project = begun(&parts, revision)?;
        let (mask, bounds) = parts.prober.with(|drawer| {
            // The wand and the range draw the photo with its layers, read from the project's
            // pixel store.
            drawer.set_pixels(Arc::clone(&parts.pixels));
            let (made, placement) =
                mask_of(&parts.pixels, drawer, &project, &photo, &shape, &options)?;
            let bounds = made
                .as_ref()
                .and_then(|mask| placement.bounds_on_output(mask));
            let mask = made
                .as_ref()
                .map(|mask| write_mask(&parts.pixels, mask, true))
                .transpose()?;
            Ok((mask, bounds))
        })?;
        let mut state = parts.state.blocking_lock();
        check_owner()?;
        unchanged(&project, &state.snapshot(), &photo)?;
        let was = current_look(&project, &photo)?
            .selection
            .as_ref()
            .map(|selection| selection.mask.clone());
        let revision = if mask == was {
            state.revision()
        } else {
            state.apply_for(kind, vec![selection_op(&photo, mask.as_ref())])?
        };
        Ok(json!({"revision": revision, "empty": mask.is_none(), "bounds": bounds}))
    })
    .await
}

/// Run `work` on a thread of its own, where it may block: draw, read and write files, and lock
/// the state.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Fault> + Send + 'static,
) -> Result<T, Fault> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

/// Answer the request `id` with `result`.
fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(closed) => Reply::Refused(closed),
    }
}

/// The project as a request begins, where `revision`, if given, is its revision.
///
/// # Errors
/// It is at another (`-32001`, `stale_revision`).
fn begun(parts: &EngineParts, revision: Option<u64>) -> Result<Arc<Project>, Fault> {
    let state = parts.state.blocking_lock();
    let actual = state.revision();
    if let Some(expected) = revision.filter(|expected| *expected != actual) {
        return Err(stale_revision(expected, actual));
    }
    Ok(state.snapshot())
}

/// The current version of photo `photo` of `project`, and its look.
fn version_of<'p>(project: &'p Project, photo: &str) -> Option<(usize, &'p Look)> {
    let found = project
        .photos
        .iter()
        .find(|candidate| candidate.id == photo)?;
    Some((found.version, found.current()?))
}

/// Refuse to apply what was worked out of `before` where the current version of `photo` is not
/// as it was there.
///
/// # Errors
/// It is not (`-32001`, `stale`).
fn unchanged(before: &Project, now: &Project, photo: &str) -> Result<(), Fault> {
    if version_of(before, photo) == version_of(now, photo) {
        Ok(())
    } else {
        Err(Fault::new(
            rpc::REFUSED,
            format!("photo {photo} changed while this was worked out, so nothing was applied"),
        )
        .with_data(json!({"reason": "stale"})))
    }
}

/// The refusal of a request prepared by the project at revision `expected`, which is now at
/// `actual`, as `transaction.apply` refuses one.
fn stale_revision(expected: u64, actual: u64) -> Fault {
    Fault::new(
        rpc::REFUSED,
        "the project changed since this request was prepared",
    )
    .with_data(json!({"reason": "stale_revision", "expected": expected, "actual": actual}))
}
