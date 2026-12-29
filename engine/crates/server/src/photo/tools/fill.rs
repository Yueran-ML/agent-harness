//! The fill tool (photo spec §7.7): a click fills the region of the photo like the point clicked,
//! found by the rules of the magic wand (§8.3) on the photo as it is shown, or on the layer's own
//! pixels where `all_layers` is off, within the selection, with a colour at an opacity: into the
//! pixels of a pixel layer, or into the mask of any layer that is not the grade layer, where the
//! colour's luma is laid. A layer without a mask is painted from Reveal All, and the click sets
//! its mask. The region is found off the monitor's thread, in the commit (`select::selected`
//! through the prober's drawer, staged and let go once the fill is written); one click is one
//! step.
//!
//! It also holds what the fill and the gradient share, and what the move and free transform tools
//! take from them:
//!
//! - [`Painted`]: the layer that is painted (found by `target` as the brush finds it) and what is
//!   read of it, read again as the commit runs and checked under the lock before it is applied
//!   ([`painting_commit`]);
//! - [`Laying`]: a colour laid with Normal over the pixels of a pixel layer (through its
//!   transform; its set grown as the brush grows it where it does not hold what is laid over) or
//!   over the values of a mask, tile by tile, scaled by masks of the picture (the region filled,
//!   the selection) and by an opacity;
//! - the colours of the options (display sRGB, made linear Rec.2020 by
//!   [`crate::photo::pictures::from_display`] as the brush makes them; on a mask, their luma), the
//!   options read from JSON, rectangles of the picture, and the refusals.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use clavilux_model::layers::{self, Affine, Hash, LayerContent, Mask, Selection};
use clavilux_model::{Look, Project};
use clavilux_pixels::raster::{self, Combine};
use clavilux_pixels::{
    read_r8, read_rgba, write_r8, write_rgba, Digest, PixelsError, Plane, Rect, Store, TileSet,
    TILE,
};
use clavilux_view::{Button, Cursor, PointerKind};
use serde_json::{Map, Value};

use super::input::Mapping;
use super::stroke::grown as grown_set;
use super::{
    ops, target, Action, Changed, Commit, Paint, Tool, ToolContext, ToolEvent, ToolMarks,
    ToolRefusal, ToolSpec,
};
use crate::photo::jobs::EngineParts;
use crate::photo::pictures::from_display;
use crate::photo::select::{self, Options, Shape};
use crate::photo::Drawer;
use crate::rpc::Fault;

/// What a commit checks under the lock of the state before its operations are applied: that what
/// the stroke read is as it was.
pub(super) type Check = Box<dyn Fn(&Project) -> bool + Send>;

/// The most pixels of the picture that a block of a layer is laid over: a block of a layer that
/// its transform makes larger is made smaller, so that what is read of the picture for it stays
/// small.
const MOST_COVERED: f64 = 2048.0;

/// The fill of `spec`: the layer whose pixels (or mask) it fills, and its options.
///
/// # Errors
/// No layer is given, or there is none such (`layer`); it is not one that the fill paints
/// (`layer_kind`: not a pixel layer for its pixels, the grade layer for a mask); it is locked
/// (`layer_locked`); an option is not one that it takes (`options`).
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    let settings = Settings::default().merged(&spec.options)?;
    let (_, look) = version_of(context.project, context.photo)?;
    Painted::of(look, spec.layer.as_deref(), spec.paint)?;
    Ok(Box::new(Fill {
        layer: spec.layer.clone(),
        paint: spec.paint,
        settings,
    }))
}

/// The fill tool bound.
pub struct Fill {
    /// The layer it fills.
    layer: Option<String>,
    /// Whether it fills the layer's pixels or its mask.
    paint: Paint,
    settings: Settings,
}

impl Tool for Fill {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        if event.kind != PointerKind::Down
            || !is_left(event)
            || !on_output(event.output, context.framing.output)
        {
            return Ok(Changed::Nothing);
        }
        let (version, look) = version_of(context.project, context.photo)?;
        let painted = Painted::of(look, self.layer.as_deref(), self.paint)?;
        let own = !self.settings.all_layers
            && matches!(
                painted,
                Painted::Pixels { .. } | Painted::Mask { pixels: true, .. }
            );
        let plan = Plan {
            photo: context.photo.to_owned(),
            version,
            project: Arc::clone(context.project),
            selection: look.selection.clone(),
            picture: Mapping::of(context).picture_size(),
            at: event.output,
            own,
            settings: self.settings,
            painted,
        };
        Ok(Changed::Commit(plan.commit()))
    }

    fn options(
        &mut self,
        _context: &mut ToolContext<'_>,
        options: &Value,
    ) -> Result<Changed, ToolRefusal> {
        self.settings = self.settings.merged(options)?;
        Ok(Changed::Nothing)
    }

    fn action(
        &mut self,
        _context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        if action == Action::Reset {
            self.settings = Settings::default();
        }
        Ok(Changed::Nothing)
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        ToolMarks::default()
    }

    fn cursor(&self) -> Cursor {
        Cursor::Crosshair
    }
}

/// The options of the fill (§7.7).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings {
    /// Its colour: display sRGB, each channel 0 to 1.
    colour: [f32; 3],
    /// How far a channel of a pixel (0 to 255) may be from the point clicked's for the pixel to
    /// be filled.
    tolerance: u8,
    /// Whether only the pixels joined to the point clicked are filled.
    contiguous: bool,
    /// Whether the photo is read as it is shown, rather than the layer's own pixels.
    all_layers: bool,
    /// How much of the colour is laid, 0 to 1.
    opacity: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            colour: [0.0; 3],
            tolerance: 32,
            contiguous: true,
            all_layers: true,
            opacity: 1.0,
        }
    }
}

impl Settings {
    /// It with the options of `options` that are given; the others as they are.
    fn merged(mut self, options: &Value) -> Result<Settings, ToolRefusal> {
        for (name, value) in entries(options)?.into_iter().flatten() {
            match name.as_str() {
                "colour" => self.colour = colour_of(value, name)?,
                "tolerance" => self.tolerance = byte_option(value, name)?,
                "contiguous" => self.contiguous = flag_of(value, name)?,
                "all_layers" => self.all_layers = flag_of(value, name)?,
                "opacity" => self.opacity = share_of(value, name)?,
                _ => return Err(bad_option(name)),
            }
        }
        Ok(self)
    }
}

/// A click of the fill, worked out in its commit.
struct Plan {
    photo: String,
    /// The place of the current version that the click saw.
    version: usize,
    /// The project as the click saw it, which the wand reads.
    project: Arc<Project>,
    painted: Painted,
    selection: Option<Selection>,
    /// The size of the picture: of a mask that is painted from Reveal All.
    picture: (u32, u32),
    /// The point clicked, in output pixels.
    at: [f64; 2],
    /// Whether the layer's own pixels are read, rather than the photo as it is shown.
    own: bool,
    settings: Settings,
}

impl Plan {
    /// The commit of the click: the region found, filled, and the one operation of its step.
    fn commit(self) -> Commit {
        let (photo, version) = (self.photo.clone(), self.version);
        let (painted, selection) = (self.painted.clone(), self.selection.clone());
        painting_commit(
            photo,
            version,
            painted,
            selection,
            Box::new(move |parts: &EngineParts, now: &Painted| self.finish(parts, now)),
        )
    }

    /// Off the monitor's thread: the region like the point clicked, then the fill of it into
    /// `now`, the layer as it is when the commit runs; no operation where nothing is like it.
    fn finish(&self, parts: &EngineParts, now: &Painted) -> Result<Vec<Value>, ToolRefusal> {
        let region = parts
            .prober
            .with(|drawer| self.region(&parts.pixels, drawer))
            .map_err(|fault| fault_refused(&fault))?;
        let Some(region) = region else {
            return Ok(vec![]);
        };
        let filled = self.filled(&parts.pixels, &region, now);
        unstage_set(&parts.pixels, &region);
        filled
    }

    /// The region like the point clicked, by the rules of the wand, of the photo as it is shown or
    /// of the layer's own pixels: a mask of the picture, staged; none where nothing is like it.
    ///
    /// # Errors
    /// The photo cannot be drawn, or the wand refuses the point.
    fn region(&self, store: &Store, drawer: &mut Drawer) -> Result<Option<Hash>, Fault> {
        let shape = Shape::Wand {
            at: self.at,
            tolerance: self.settings.tolerance,
            contiguous: self.settings.contiguous,
            all_layers: !self.own,
            layer: self.own.then(|| self.painted.layer().to_owned()),
        };
        let options = Options {
            mode: Combine::Replace,
            feather: 0.0,
            antialias: true,
        };
        select::selected(
            store,
            drawer,
            &self.project,
            &self.photo,
            &shape,
            &options,
            false,
        )
    }

    /// The operation that fills `region` (a mask of the picture) within the selection into
    /// `painted`: one `set_layer` of the layer's content, or of its mask; none where nothing would
    /// change (the region outside the selection, a colour laid on itself), which the commit
    /// applies as no step.
    ///
    /// # Errors
    /// A set cannot be read or written (`missing_pixels`, `pixels`).
    fn filled(
        &self,
        store: &Store,
        region: &Hash,
        painted: &Painted,
    ) -> Result<Vec<Value>, ToolRefusal> {
        let mut covers = vec![set_of(store, region)?];
        if let Some(selection) = &self.selection {
            covers.push(set_of(store, &selection.mask)?);
        }
        let Some(within) = within_of(store, &covers)? else {
            return Ok(vec![]);
        };
        let laying = Laying {
            store,
            covers,
            opacity: self.settings.opacity,
            within: Some(within),
            picture: self.picture,
        };
        let op = match painted {
            Painted::Pixels { layer, content } => {
                let [red, green, blue] = from_display(self.settings.colour);
                let colour = [red, green, blue, 1.0];
                laying
                    .on_pixels(content, &|_| colour)?
                    .map(|laid| ops::set_content_json(&self.photo, layer, &laid))
            }
            Painted::Mask { layer, mask, .. } => {
                let value = luma(self.settings.colour);
                laying
                    .on_mask(mask.as_ref(), &|_| [value, 1.0])?
                    .map(|laid| ops::set_mask_json(&self.photo, layer, Some(&laid)))
            }
        };
        Ok(op.into_iter().collect())
    }
}

/// What a fill or a gradient paints into, and what it read of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Painted {
    /// The pixels of pixel layer `layer`, whose content is `content`.
    Pixels {
        layer: String,
        content: LayerContent,
    },
    /// The mask of layer `layer`: the mask it has, or none, where it is painted from Reveal All
    /// and the commit sets it; and whether the layer is a pixel layer, whose own pixels the fill
    /// may read.
    Mask {
        layer: String,
        mask: Option<Mask>,
        pixels: bool,
    },
}

impl Painted {
    /// What a tool that paints `paint` of `layer` (the tool's own) paints of `look`.
    ///
    /// # Errors
    /// No layer is given, or `look` has none such (`layer`); it is locked (`layer_locked`); the
    /// layer is not a pixel layer for its pixels, or is the grade layer for a mask
    /// (`layer_kind`).
    pub(super) fn of(
        look: &Look,
        layer: Option<&str>,
        paint: Paint,
    ) -> Result<Painted, ToolRefusal> {
        match paint {
            Paint::Pixels => {
                let found = target::pixel_target_of(look, layer)?
                    .layer
                    .ok_or_else(|| no_layer(layer.unwrap_or_default()))?;
                Ok(Painted::Pixels {
                    layer: found.id,
                    content: found.content,
                })
            }
            Paint::Mask => {
                let found = target::mask_target_of(look, layer)?;
                Ok(Painted::Mask {
                    pixels: matches!(found.layer.content, LayerContent::Pixel { .. }),
                    layer: found.layer.id,
                    mask: found.mask,
                })
            }
        }
    }

    /// The id of the layer painted.
    pub(super) fn layer(&self) -> &str {
        match self {
            Painted::Pixels { layer, .. } | Painted::Mask { layer, .. } => layer,
        }
    }
}

/// What the commit of a fill or a gradient lays, given the layer that it paints as it is when the
/// commit runs: its operations.
pub(super) type Lay =
    Box<dyn FnOnce(&EngineParts, &Painted) -> Result<Vec<Value>, ToolRefusal> + Send>;

/// The commit of a click of the fill or a drag of the gradient on `painted` of version `version`
/// of `photo`, within `selection`, as the pointer saw them. Its `finish` reads the layer again as
/// the project has it then (after the commits before it, which the session applies first, so that
/// a fill clicked while the one before is applied is laid on that one) and hands it to `lay`; its
/// check holds the project to the layer as `finish` read it, to the version and to the selection.
pub(super) fn painting_commit(
    photo: String,
    version: usize,
    painted: Painted,
    selection: Option<Selection>,
    lay: Lay,
) -> Commit {
    let read: Arc<Mutex<Option<Painted>>> = Arc::new(Mutex::new(None));
    let written = Arc::clone(&read);
    let checked = photo.clone();
    Commit {
        finish: Box::new(move |parts: &EngineParts| {
            let now = painted_now(parts, &photo, version, &painted)?;
            *lock(&written) = Some(now.clone());
            lay(parts, &now)
        }),
        check: Box::new(move |project: &Project| {
            lock(&read).as_ref().is_some_and(|now| {
                painted_still(project, &checked, version, now, selection.as_ref())
            })
        }),
        staged: vec![],
    }
}

/// The layer that `painted` names, painted as `painted` is, as the project of the engine has it
/// now; refused where the version is no longer the current one (`stale`) or as
/// [`Painted::of`] refuses it.
fn painted_now(
    parts: &EngineParts,
    photo: &str,
    version: usize,
    painted: &Painted,
) -> Result<Painted, ToolRefusal> {
    let project = parts.state.blocking_lock().snapshot();
    let (now, look) = version_of(&project, photo)?;
    if now != version {
        return Err(refused(
            "stale",
            "the version of the photo that the tool paints is no longer the current one",
        ));
    }
    let paint = match painted {
        Painted::Pixels { .. } => Paint::Pixels,
        Painted::Mask { .. } => Paint::Mask,
    };
    Painted::of(look, Some(painted.layer()), paint)
}

/// The value that `mutex` guards, as a thread that panicked left it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `painted` and `selection` of version `version` of `photo` are in `project` as they
/// were read.
fn painted_still(
    project: &Project,
    photo: &str,
    version: usize,
    painted: &Painted,
    selection: Option<&Selection>,
) -> bool {
    let Ok((now, look)) = version_of(project, photo) else {
        return false;
    };
    let Some((_, layer)) = layers::find(&look.layers, painted.layer()) else {
        return false;
    };
    let same = match painted {
        Painted::Pixels { content, .. } => layer.content == *content,
        Painted::Mask { mask, .. } => layer.mask == *mask,
    };
    now == version && same && !layer.locked && look.selection.as_ref() == selection
}

/// A colour laid over the samples of a layer's pixels or of a mask (Normal), scaled by `covers`
/// and `opacity`, within the picture.
pub(super) struct Laying<'a> {
    pub store: &'a Store,
    /// Masks of the picture (`r8` of cell 1) whose values, 0 to 255, scale what is laid: the
    /// region filled, the selection.
    pub covers: Vec<Arc<TileSet>>,
    /// How much is laid where each cover is 255.
    pub opacity: f32,
    /// The rectangle of the picture outside which nothing is laid (`[x0, y0, x1, y1]`, picture
    /// pixels); none for the whole picture.
    pub within: Option<[f64; 4]>,
    /// The size of the picture, beyond which nothing is laid, and of which a mask that is
    /// painted from Reveal All is.
    pub picture: (u32, u32),
}

impl Laying<'_> {
    /// `content`, a pixel layer's, with `colour` laid over its pixels: what `colour` gives at a
    /// point of the picture, premultiplied linear Rec.2020, laid with Normal at each pixel of the
    /// layer by the covers and the opacity there. A layer whose set does not hold the rectangle
    /// laid over is grown to hold it first, as the brush grows it (its transform moved with its
    /// tiles where it grows to its left or its top). Its tiles are written to the store; none
    /// where no pixel changes.
    ///
    /// # Errors
    /// It is not a pixel layer's (`layer_kind`), its transform has no inverse
    /// (`layer_transform`), or a set cannot be read or written (`missing_pixels`, `pixels`).
    pub(super) fn on_pixels(
        &self,
        content: &LayerContent,
        colour: &dyn Fn([f64; 2]) -> [f32; 4],
    ) -> Result<Option<LayerContent>, ToolRefusal> {
        let LayerContent::Pixel {
            pixels,
            transform,
            retouch,
            generated,
        } = content
        else {
            return Err(refused(
                "layer_kind",
                "only a pixel layer has pixels to paint",
            ));
        };
        let Some(area) = self.area() else {
            return Ok(None);
        };
        let back = transform.inverse().ok_or_else(singular)?;
        let held = set_of(self.store, pixels)?;
        let (base, placed) = grown_set(&held, transform, picture_box(&back, area))
            .unwrap_or_else(|| (TileSet::clone(&held), *transform));
        let laid = self.lay_rgba(&base, &placed, area, colour)?;
        if laid == base {
            return Ok(None);
        }
        let digest = self
            .store
            .put_set(&laid)
            .map_err(|error| store_refused(&error))?;
        Ok(Some(LayerContent::Pixel {
            pixels: Hash(digest.hex()),
            transform: placed,
            retouch: *retouch,
            generated: *generated,
        }))
    }

    /// `mask` (none: Reveal All over the picture) with what `value` gives at a point of the
    /// picture (a value of the mask, 0 to 1, and how much of it is laid) laid by the covers and
    /// the opacity. Its tiles are written to the store; none where a mask that was there does not
    /// change. A layer without a mask gets one, changed or not.
    ///
    /// # Errors
    /// A set cannot be read or written (`missing_pixels`, `pixels`).
    pub(super) fn on_mask(
        &self,
        mask: Option<&Mask>,
        value: &dyn Fn([f64; 2]) -> [f32; 2],
    ) -> Result<Option<Mask>, ToolRefusal> {
        let base = match mask {
            Some(mask) => Arc::unwrap_or_clone(set_of(self.store, &mask.pixels)?),
            None => target::reveal_all(self.picture),
        };
        let laid = self.lay_r8(&base, value)?;
        if mask.is_some() && laid == base {
            return Ok(None);
        }
        let digest = self
            .store
            .put_set(&laid)
            .map_err(|error| store_refused(&error))?;
        Ok(Some(Mask {
            pixels: Hash(digest.hex()),
            enabled: mask.is_none_or(|mask| mask.enabled),
        }))
    }

    /// The rectangle of the picture that is laid over: `within` on the picture; none where
    /// nothing of it is.
    fn area(&self) -> Option<[f64; 4]> {
        let all = [
            0.0,
            0.0,
            f64::from(self.picture.0),
            f64::from(self.picture.1),
        ];
        match self.within {
            Some(within) => meet(all, within),
            None => Some(all),
        }
    }

    /// `base` (rgba16f, the layer's own pixels, placed by `transform`) with `colour` laid over
    /// `area` of the picture, block by block, the blocks that change written.
    fn lay_rgba(
        &self,
        base: &TileSet,
        transform: &Affine,
        area: [f64; 4],
        colour: &dyn Fn([f64; 2]) -> [f32; 4],
    ) -> Result<TileSet, ToolRefusal> {
        let back = transform.inverse().ok_or_else(singular)?;
        let mut set = base.clone();
        let Some(on_layer) = meet(extent(base), picture_box(&back, grown(area, 1.0))) else {
            return Ok(set);
        };
        let samples =
            (on_layer[2].ceil() - on_layer[0].floor()) * (on_layer[3].ceil() - on_layer[1].floor());
        if !samples.is_finite() || samples > 16_384.0 * 16_384.0 {
            return Err(refused("too_large", "too many layer pixels for this fill"));
        }
        for rect in blocks(on_layer, block_side(transform)) {
            let covering = picture_box(transform, rect_box(rect));
            if meet(covering, area).is_none() {
                continue;
            }
            let covered = Covered::read(self.store, &self.covers, grown(covering, 1.0))?;
            let under =
                read_rgba(self.store, &set, rect, 0).map_err(|error| store_refused(&error))?;
            let mut laid = under.clone();
            let mut touched = false;
            for y in 0..under.height {
                for x in 0..under.width {
                    let (across, down) = transform.apply(centre_of_sample(rect, x, y));
                    let point = [across, down];
                    if !holds(area, point) {
                        continue;
                    }
                    let share = self.opacity * covered.at(point);
                    if share <= 0.0 {
                        continue;
                    }
                    let source = colour(point).map(|channel| channel * share);
                    *laid.at_mut(x, y) = over(source, under.at(x, y));
                    touched = true;
                }
            }
            if touched {
                set = write_rgba(self.store, &set, (rect.x0, rect.y0), &laid, true)
                    .map_err(|error| store_refused(&error))?;
            }
        }
        Ok(set)
    }

    /// `base` (r8, a mask of the picture) with `value` laid, block by block, the blocks that
    /// change written.
    fn lay_r8(
        &self,
        base: &TileSet,
        value: &dyn Fn([f64; 2]) -> [f32; 2],
    ) -> Result<TileSet, ToolRefusal> {
        let mut set = base.clone();
        let Some(area) = self.area().and_then(|area| meet(area, extent(base))) else {
            return Ok(set);
        };
        for rect in blocks(area, TILE) {
            let covered = Covered::read(self.store, &self.covers, rect_box(rect))?;
            let under =
                read_r8(self.store, &set, rect, 0).map_err(|error| store_refused(&error))?;
            let mut laid = under.clone();
            for y in 0..under.height {
                for x in 0..under.width {
                    let share = self.opacity * covered.sample(x, y);
                    if share <= 0.0 {
                        continue;
                    }
                    let (across, down) = centre_of_sample(rect, x, y);
                    let [painted, alpha] = value([across, down]);
                    let amount = alpha * share;
                    let before = f32::from(under.at(x, y)) / 255.0;
                    *laid.at_mut(x, y) = byte(painted * amount + (1.0 - amount) * before);
                }
            }
            if laid.data != under.data {
                set = write_r8(self.store, &set, (rect.x0, rect.y0), &laid, true)
                    .map_err(|error| store_refused(&error))?;
            }
        }
        Ok(set)
    }
}

/// Whether `point` (picture pixels) is within `area` (`[x0, y0, x1, y1]`).
fn holds(area: [f64; 4], point: [f64; 2]) -> bool {
    (area[0]..area[2]).contains(&point[0]) && (area[1]..area[3]).contains(&point[1])
}

/// The values of the covers over a rectangle of the picture, read once for a block.
struct Covered {
    planes: Vec<Plane<u8>>,
    /// The picture pixel of the first sample of each plane.
    origin: (i64, i64),
}

impl Covered {
    /// The covers over `area` (picture pixels), outside each its fill.
    fn read(
        store: &Store,
        covers: &[Arc<TileSet>],
        area: [f64; 4],
    ) -> Result<Covered, ToolRefusal> {
        let rect = rect_of(area);
        let planes = covers
            .iter()
            .map(|cover| read_r8(store, cover, rect, 0))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| store_refused(&error))?;
        Ok(Covered {
            planes,
            origin: (rect.x0, rect.y0),
        })
    }

    /// The product of the covers at their sample `(x, y)` of the rectangle read, 0 to 1 (1 of no
    /// cover).
    fn sample(&self, x: u32, y: u32) -> f32 {
        self.planes
            .iter()
            .map(|plane| f32::from(plane.at(x, y)) / 255.0)
            .product()
    }

    /// The product of the covers at `point` (picture pixels), each read between its samples, 0
    /// to 1 (1 of no cover).
    fn at(&self, point: [f64; 2]) -> f32 {
        let across = point[0] - 0.5 - float(self.origin.0);
        let down = point[1] - 0.5 - float(self.origin.1);
        self.planes
            .iter()
            .map(|plane| narrow(between(plane, across, down) / 255.0))
            .product()
    }
}

/// The value of `plane` at `(across, down)` in its own samples, read between the four about it
/// (the nearest of its edge beyond it).
fn between(plane: &Plane<u8>, across: f64, down: f64) -> f64 {
    let (left, top) = (across.floor(), down.floor());
    let (right_share, low_share) = (across - left, down - top);
    let (column, row) = (whole(left), whole(top));
    let value = |right: i64, low: i64| f64::from(plane.clamped(column + right, row + low));
    let upper = value(0, 0) + right_share * (value(1, 0) - value(0, 0));
    let lower = value(0, 1) + right_share * (value(1, 1) - value(0, 1));
    upper + low_share * (lower - upper)
}

/// `source` (premultiplied) laid over `under` (premultiplied) with Normal.
fn over(source: [f32; 4], under: [f32; 4]) -> [f32; 4] {
    let rest = 1.0 - source[3];
    [
        source[0] + rest * under[0],
        source[1] + rest * under[1],
        source[2] + rest * under[2],
        source[3] + rest * under[3],
    ]
}

/// The centre of sample `(x, y)` of `rect`, in the samples' own pixels.
fn centre_of_sample(rect: Rect, x: u32, y: u32) -> (f64, f64) {
    (
        float(rect.x0 + i64::from(x)) + 0.5,
        float(rect.y0 + i64::from(y)) + 0.5,
    )
}

/// The side of the blocks that a layer of `transform` is painted in: a tile, or less where the
/// transform makes a block larger than [`MOST_COVERED`] pixels of the picture.
fn block_side(transform: &Affine) -> u32 {
    let coefficients = transform.0;
    let stretch = (coefficients[0].abs() + coefficients[2].abs())
        .max(coefficients[1].abs() + coefficients[3].abs());
    let most = f64::from(TILE);
    if stretch * most <= MOST_COVERED {
        return TILE;
    }
    let side = (MOST_COVERED / stretch).floor().clamp(1.0, most);
    u32::try_from(whole(side)).unwrap_or(1)
}

/// The blocks that cover `area` (`[x0, y0, x1, y1]`, samples), on a grid of `side` samples from
/// 0: tiles of a set where `side` is a tile's.
fn blocks(area: [f64; 4], side: u32) -> Vec<Rect> {
    let side = i64::from(side.max(1));
    let (left, top) = (whole(area[0].floor()), whole(area[1].floor()));
    let (right, bottom) = (whole(area[2].ceil()), whole(area[3].ceil()));
    let mut found = vec![];
    let mut row = top.div_euclid(side) * side;
    while row < bottom {
        let mut column = left.div_euclid(side) * side;
        while column < right {
            let rect = Rect {
                x0: column.max(left),
                y0: row.max(top),
                x1: (column + side).min(right),
                y1: (row + side).min(bottom),
            };
            if rect.x0 < rect.x1 && rect.y0 < rect.y1 {
                found.push(rect);
            }
            column += side;
        }
        row += side;
    }
    found
}

/// The rectangle of whole samples that holds `area` (`[x0, y0, x1, y1]`), one sample at least.
fn rect_of(area: [f64; 4]) -> Rect {
    let (x0, y0) = (whole(area[0].floor()), whole(area[1].floor()));
    let (x1, y1) = (whole(area[2].ceil()), whole(area[3].ceil()));
    Rect {
        x0,
        y0,
        x1: x1.max(x0 + 1),
        y1: y1.max(y0 + 1),
    }
}

/// `rect` as `[x0, y0, x1, y1]`.
fn rect_box(rect: Rect) -> [f64; 4] {
    [
        float(rect.x0),
        float(rect.y0),
        float(rect.x1),
        float(rect.y1),
    ]
}

/// The samples of `set`, as `[x0, y0, x1, y1]`.
fn extent(set: &TileSet) -> [f64; 4] {
    [0.0, 0.0, f64::from(set.width), f64::from(set.height)]
}

/// The smallest rectangle (`[x0, y0, x1, y1]`) that holds `area` once `transform` has moved it.
pub(super) fn picture_box(transform: &Affine, area: [f64; 4]) -> [f64; 4] {
    let corners = [
        (area[0], area[1]),
        (area[2], area[1]),
        (area[2], area[3]),
        (area[0], area[3]),
    ];
    let mut found = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for corner in corners {
        let (across, down) = transform.apply(corner);
        found = [
            found[0].min(across),
            found[1].min(down),
            found[2].max(across),
            found[3].max(down),
        ];
    }
    found
}

/// `area` grown by `by` each way.
pub(super) fn grown(area: [f64; 4], by: f64) -> [f64; 4] {
    [area[0] - by, area[1] - by, area[2] + by, area[3] + by]
}

/// What two rectangles have in common; none where nothing.
pub(super) fn meet(one: [f64; 4], other: [f64; 4]) -> Option<[f64; 4]> {
    let met = [
        one[0].max(other[0]),
        one[1].max(other[1]),
        one[2].min(other[2]),
        one[3].min(other[3]),
    ];
    (met[0] < met[2] && met[1] < met[3]).then_some(met)
}

/// The smallest rectangle that holds two.
pub(super) fn joined(one: [f64; 4], other: [f64; 4]) -> [f64; 4] {
    [
        one[0].min(other[0]),
        one[1].min(other[1]),
        one[2].max(other[2]),
        one[3].max(other[3]),
    ]
}

/// The rectangle of the samples of `set` (an `r8` mask) that are not 0, read from its tiles; the
/// whole of it where its fill is not 0; none where every sample is 0.
///
/// # Errors
/// A tile of it cannot be read (`missing_pixels`, `pixels`).
fn mask_bounds(store: &Store, set: &TileSet) -> Result<Option<[f64; 4]>, ToolRefusal> {
    if set.fill != 0 {
        return Ok(Some(extent(set)));
    }
    let mut found: Option<[f64; 4]> = None;
    for placed in &set.tiles {
        let rect = tile_rect(set, placed.0, placed.1);
        let plane = read_r8(store, set, rect, 0).map_err(|error| store_refused(&error))?;
        if let Some([x, y, width, height]) = raster::bounds(&plane) {
            let (left, top) = (float(rect.x0) + f64::from(x), float(rect.y0) + f64::from(y));
            let bounds = [left, top, left + f64::from(width), top + f64::from(height)];
            found = Some(found.map_or(bounds, |before| joined(before, bounds)));
        }
    }
    Ok(found)
}

/// What the rectangles of the samples that are not 0 of every one of `covers` (one at least)
/// have in common; none where nothing.
///
/// # Errors
/// A tile of one cannot be read (`missing_pixels`, `pixels`).
pub(super) fn within_of(
    store: &Store,
    covers: &[Arc<TileSet>],
) -> Result<Option<[f64; 4]>, ToolRefusal> {
    let mut within: Option<[f64; 4]> = None;
    for cover in covers {
        let met = match (within, mask_bounds(store, cover)?) {
            (_, None) => None,
            (None, Some(bounds)) => Some(bounds),
            (Some(before), Some(bounds)) => meet(before, bounds),
        };
        if met.is_none() {
            return Ok(None);
        }
        within = met;
    }
    Ok(within)
}

/// The samples of the tile at `(column, row)` of `set` that lie in the set.
pub(super) fn tile_rect(set: &TileSet, column: u32, row: u32) -> Rect {
    let side = i64::from(TILE);
    let (left, top) = (i64::from(column) * side, i64::from(row) * side);
    Rect {
        x0: left,
        y0: top,
        x1: (left + side).min(i64::from(set.width)),
        y1: (top + side).min(i64::from(set.height)),
    }
}

/// The set that `hash` names.
///
/// # Errors
/// It is not the hash of a set that the store has (`missing_pixels`), or the set cannot be read
/// (`pixels`).
pub(super) fn set_of(store: &Store, hash: &Hash) -> Result<Arc<TileSet>, ToolRefusal> {
    let digest = Digest::parse(&hash.0).ok_or_else(|| {
        refused(
            "missing_pixels",
            format!("{} is not the hash of pixels", hash.0),
        )
    })?;
    store.set(&digest).map_err(|error| store_refused(&error))
}

/// Let go of the set that `hash` names where it is staged, and of its staged tiles.
pub(super) fn unstage_set(store: &Store, hash: &Hash) {
    let Some(digest) = Digest::parse(&hash.0) else {
        return;
    };
    if !digest.is_provisional() {
        return;
    }
    let mut staged = vec![digest];
    if let Ok(set) = store.set(&digest) {
        staged.extend(
            set.tiles
                .iter()
                .map(|placed| placed.2)
                .filter(Digest::is_provisional),
        );
    }
    store.unstage(&staged);
}

/// The current version of `photo` in `project`, with its place.
///
/// # Errors
/// There is no such photo, or it has no current version (`photo`).
pub(super) fn version_of<'a>(
    project: &'a Project,
    photo: &str,
) -> Result<(usize, &'a Look), ToolRefusal> {
    let found = project
        .photos
        .iter()
        .find(|each| each.id == photo)
        .ok_or_else(|| refused("photo", format!("there is no photo {photo}")))?;
    let look = found
        .current()
        .ok_or_else(|| refused("photo", format!("photo {photo} has no current version")))?;
    Ok((found.version, look))
}

/// The value (0 to 1) that colour `colour` (display sRGB) paints into a mask: its luma, of the
/// weights of Rec. 709 on the values shown, so that black hides, white shows and a grey of half
/// the way shows half.
pub(super) fn luma(colour: [f32; 3]) -> f32 {
    (0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2]).clamp(0.0, 1.0)
}

/// Whether `event` is of the left button (a pen's contact is).
pub(super) fn is_left(event: &ToolEvent) -> bool {
    event.button == Some(Button::Left)
}

/// Whether both numbers of `point` are numbers: a pointer that is on no picture is at none.
pub(super) fn finite(point: [f64; 2]) -> bool {
    point.iter().all(|value| value.is_finite())
}

/// Whether `point` (output pixels) is on a photo of `output` pixels.
fn on_output(point: [f64; 2], output: (u32, u32)) -> bool {
    finite(point)
        && (0.0..f64::from(output.0)).contains(&point[0])
        && (0.0..f64::from(output.1)).contains(&point[1])
}

/// The options of a tool: an object, or null for none.
///
/// # Errors
/// They are neither (`options`).
pub(super) fn entries(options: &Value) -> Result<Option<&Map<String, Value>>, ToolRefusal> {
    match options {
        Value::Null => Ok(None),
        Value::Object(entries) => Ok(Some(entries)),
        _ => Err(refused("options", "the options of a tool are an object")),
    }
}

/// The option `name`, a true or a false.
///
/// # Errors
/// It is not (`options`).
pub(super) fn flag_of(value: &Value, name: &str) -> Result<bool, ToolRefusal> {
    value.as_bool().ok_or_else(|| bad_option(name))
}

/// The option `name`, a number from 0 to 1.
///
/// # Errors
/// It is not (`options`).
pub(super) fn share_of(value: &Value, name: &str) -> Result<f32, ToolRefusal> {
    value
        .as_f64()
        .filter(|number| (0.0..=1.0).contains(number))
        .map(narrow)
        .ok_or_else(|| bad_option(name))
}

/// The option `name`, a colour: `[r, g, b]` of display sRGB, each from 0 to 1.
///
/// # Errors
/// It is not (`options`).
pub(super) fn colour_of(value: &Value, name: &str) -> Result<[f32; 3], ToolRefusal> {
    let items = value
        .as_array()
        .filter(|items| items.len() == 3)
        .ok_or_else(|| bad_option(name))?;
    let mut colour = [0.0; 3];
    for (channel, item) in colour.iter_mut().zip(items) {
        *channel = share_of(item, name)?;
    }
    Ok(colour)
}

/// The option `name`, a whole number from 0 to 255 (a fraction rounded).
fn byte_option(value: &Value, name: &str) -> Result<u8, ToolRefusal> {
    value
        .as_f64()
        .filter(|number| (0.0..=255.0).contains(number))
        .map(|number| byte(narrow(number / 255.0)))
        .ok_or_else(|| bad_option(name))
}

/// A refusal for `reason`, saying `message`.
pub(super) fn refused(reason: &'static str, message: impl Into<String>) -> ToolRefusal {
    ToolRefusal {
        reason,
        message: message.into(),
    }
}

/// The refusal of a layer that the current version does not have (`layer`).
pub(super) fn no_layer(layer: &str) -> ToolRefusal {
    refused(
        "layer",
        format!("the current version of the photo has no layer {layer}"),
    )
}

/// The refusal of an option that the tool does not take, or not of that value (`options`).
pub(super) fn bad_option(name: &str) -> ToolRefusal {
    refused(
        "options",
        format!("the tool takes no option {name} of that value"),
    )
}

/// The refusal of a layer whose transform has no inverse (`layer_transform`).
fn singular() -> ToolRefusal {
    refused(
        "layer_transform",
        "the transform of the layer squashes it to nothing",
    )
}

/// The refusal of what the pixel store could not do: `missing_pixels` where a set or a tile is
/// not there, `pixels` otherwise.
pub(super) fn store_refused(error: &PixelsError) -> ToolRefusal {
    let reason = if matches!(error, PixelsError::Missing(_)) {
        "missing_pixels"
    } else {
        "pixels"
    };
    refused(reason, error.to_string())
}

/// The refusal of a fault of the engine (a draw, the wand): `missing_pixels` where it says so,
/// `failed` otherwise.
fn fault_refused(fault: &Fault) -> ToolRefusal {
    let reason = fault
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str);
    let reason = if reason == Some("missing_pixels") {
        "missing_pixels"
    } else {
        "failed"
    };
    refused(reason, fault.message.clone())
}

/// `value` (0 to 1) as a byte, rounded.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 0..=255 and rounded first"
)]
pub(super) fn byte(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// `value` as a single float.
#[allow(
    clippy::cast_possible_truncation,
    reason = "shares, colours and values of masks, well within a single float"
)]
pub(super) fn narrow(value: f64) -> f32 {
    value as f32
}

/// A place among samples as a float.
#[allow(
    clippy::cast_precision_loss,
    reason = "places among samples, held within ±2^40"
)]
pub(super) fn float(value: i64) -> f64 {
    value as f64
}

/// `value` (a whole number) as a place among samples, held within ±2^40 (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    reason = "a whole number held within ±2^40 first"
)]
pub(super) fn whole(value: f64) -> i64 {
    const MOST: f64 = 1_099_511_627_776.0;
    if value.is_nan() {
        return 0;
    }
    value.clamp(-MOST, MOST) as i64
}

#[cfg(test)]
pub(super) mod tests {
    //! Bounds guessed until the tests are run (spec §0.2), each with why:
    //!
    //! | bound | value | why |
    //! |---|---|---|
    //! | `HALF` | 2e-3 | a half float holds a value of 0 to 1 to within 2^-11 of it |

    use std::path::Path;

    use clavilux_model::layers::{Affine, Hash, Layer, LayerContent, Mask, Selection};
    use clavilux_model::{Composite, History, Op, Project};
    use clavilux_pixels::{
        read_r8, read_rgba, write_r8, write_rgba, Format, Plane, Rect, Store, TileSet,
    };
    use serde_json::Value;

    use super::{Painted, Plan, Settings};
    use crate::photo::pictures::from_display;
    use crate::photo::tests::{drawer, png, project};

    /// How near a half float of a layer is to the value written (a guess: see the table).
    pub(crate) const HALF: f32 = 2.0e-3;

    /// `set` stored, and its hash.
    pub(crate) fn put(store: &Store, set: &TileSet) -> Hash {
        Hash(store.put_set(set).unwrap().hex())
    }

    /// An empty pixel layer's set of `size` stored.
    pub(crate) fn empty_pixels(store: &Store, size: (u32, u32)) -> Hash {
        put(store, &TileSet::new(Format::Rgba16f, size.0, size.1, 1))
    }

    /// A pixel layer's set of `size` stored, `colour` (premultiplied) over `rect` (`[x, y,
    /// width, height]`) and transparent elsewhere.
    pub(crate) fn pixels_with(
        store: &Store,
        size: (u32, u32),
        rect: [u32; 4],
        colour: [f32; 4],
    ) -> Hash {
        let base = TileSet::new(Format::Rgba16f, size.0, size.1, 1);
        let plane = Plane::new(rect[2], rect[3], colour);
        let origin = (i64::from(rect[0]), i64::from(rect[1]));
        put(
            store,
            &write_rgba(store, &base, origin, &plane, true).unwrap(),
        )
    }

    /// A mask of the picture of `size` stored: 255 over `rect` (`[x, y, width, height]`), 0
    /// elsewhere.
    pub(crate) fn mask_with(store: &Store, size: (u32, u32), rect: [u32; 4]) -> Hash {
        let base = TileSet::new(Format::R8, size.0, size.1, 1);
        let plane = Plane::new(rect[2], rect[3], 255_u8);
        let origin = (i64::from(rect[0]), i64::from(rect[1]));
        put(
            store,
            &write_r8(store, &base, origin, &plane, true).unwrap(),
        )
    }

    /// The pixel `(x, y)` of the set `hash`.
    pub(crate) fn pixel_of(store: &Store, hash: &Hash, (x, y): (i64, i64)) -> [f32; 4] {
        let set = store
            .set(&clavilux_pixels::Digest::parse(&hash.0).unwrap())
            .unwrap();
        read_rgba(
            store,
            &set,
            Rect {
                x0: x,
                y0: y,
                x1: x + 1,
                y1: y + 1,
            },
            0,
        )
        .unwrap()
        .data[0]
    }

    /// The value `(x, y)` of the mask `hash`.
    pub(crate) fn value_of(store: &Store, hash: &Hash, (x, y): (i64, i64)) -> u8 {
        let set = store
            .set(&clavilux_pixels::Digest::parse(&hash.0).unwrap())
            .unwrap();
        read_r8(
            store,
            &set,
            Rect {
                x0: x,
                y0: y,
                x1: x + 1,
                y1: y + 1,
            },
            0,
        )
        .unwrap()
        .data[0]
    }

    /// A layer `id` of `content`, with nothing else set.
    pub(crate) fn layer(id: &str, content: LayerContent) -> Layer {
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
    pub(crate) fn pixel_layer(id: &str, pixels: &Hash, transform: Affine) -> Layer {
        layer(
            id,
            LayerContent::Pixel {
                pixels: pixels.clone(),
                transform,
                retouch: false,
                generated: false,
            },
        )
    }

    /// The grade layer.
    pub(crate) fn grade_layer() -> Layer {
        layer("grade", LayerContent::Grade)
    }

    /// A project of photo `p1` of a still of `size` at `path`, whose current version has
    /// `layers` and `selection`.
    pub(crate) fn photo_project(
        path: &Path,
        size: (u32, u32),
        layers: Vec<Layer>,
        selection: Option<Selection>,
    ) -> Project {
        let mut made = project(path, size, 0, false);
        let look = made.photos[0].current_mut().unwrap();
        look.layers = layers;
        look.selection = selection;
        made
    }

    /// The layer `id` of the current version of photo `p1` of `project`.
    pub(crate) fn layer_of<'a>(project: &'a Project, id: &str) -> &'a Layer {
        let look = project.photos[0].current().unwrap();
        look.layers.iter().find(|each| each.id == id).unwrap()
    }

    /// `ops` applied to `project` as one transaction: the history after it.
    pub(crate) fn applied(project: &Project, ops: &[Value]) -> History {
        let mut history = History::new(project.clone());
        let ops: Vec<Op> = ops
            .iter()
            .map(|op| serde_json::from_value(op.clone()).unwrap())
            .collect();
        history.apply(ops, "desktop").unwrap();
        history
    }

    /// Whether two colours are within [`HALF`] of each other, channel by channel.
    pub(crate) fn near(got: [f32; 4], want: [f32; 4]) -> bool {
        got.iter()
            .zip(want)
            .all(|(got, want)| (got - want).abs() <= HALF)
    }

    /// A click of the fill on `painted` of photo `p1` of `project`, at `at` (output pixels).
    fn plan(project: &Project, painted: Painted, at: [f64; 2], settings: Settings) -> Plan {
        let look = project.photos[0].current().unwrap();
        Plan {
            photo: "p1".to_owned(),
            version: 0,
            project: std::sync::Arc::new(project.clone()),
            selection: look.selection.clone(),
            picture: (64, 32),
            at,
            own: false,
            settings,
            painted,
        }
    }

    fn green() -> Settings {
        Settings {
            colour: [0.0, 1.0, 0.0],
            ..Settings::default()
        }
    }

    #[test]
    fn a_fill_lays_its_colour_only_where_the_region_is_within_the_selection_in_one_step() {
        let store = Store::in_memory();
        let pixels = empty_pixels(&store, (64, 32));
        let selection = Selection {
            mask: mask_with(&store, (64, 32), [20, 0, 30, 32]),
        };
        let project = photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![pixel_layer("y1", &pixels, Affine::IDENTITY), grade_layer()],
            Some(selection),
        );
        let painted = Painted::of(
            project.photos[0].current().unwrap(),
            Some("y1"),
            super::Paint::Pixels,
        )
        .unwrap();
        let fill = plan(&project, painted, [15.5, 15.5], green());
        let region = mask_with(&store, (64, 32), [10, 10, 20, 20]);
        let ops = fill.filled(&store, &region, &fill.painted).unwrap();
        assert_eq!(ops.len(), 1, "{ops:?}");
        assert_eq!(ops[0]["op"], "set_layer");
        let history = applied(&project, &ops);
        assert_eq!(history.revision(), 1);
        assert!(history.can_undo());
        let LayerContent::Pixel {
            pixels: filled,
            transform,
            ..
        } = &layer_of(history.project(), "y1").content
        else {
            panic!("a pixel layer");
        };
        assert_eq!(*transform, Affine::IDENTITY);
        let [red, green, blue] = from_display([0.0, 1.0, 0.0]);
        let colour = [red, green, blue, 1.0];
        assert!(near(pixel_of(&store, filled, (25, 20)), colour));
        assert!(near(pixel_of(&store, filled, (29, 29)), colour));
        // In the region but not selected; selected but not in the region; in neither.
        for outside in [(15, 20), (40, 20), (25, 5), (5, 5)] {
            assert_eq!(pixel_of(&store, filled, outside), [0.0; 4], "{outside:?}");
        }
        // The check passes against the project the click saw, and not once the layer changed.
        let painted = fill_painted(&project);
        let selection = fill.selection.as_ref();
        assert!(super::painted_still(&project, "p1", 0, &painted, selection));
        assert!(!super::painted_still(
            history.project(),
            "p1",
            0,
            &painted,
            selection
        ));
    }

    /// What the fill of the first test paints, as read from `project`.
    fn fill_painted(project: &Project) -> Painted {
        Painted::of(
            project.photos[0].current().unwrap(),
            Some("y1"),
            super::Paint::Pixels,
        )
        .unwrap()
    }

    #[test]
    fn a_fill_at_half_opacity_lays_half_of_its_colour_over_what_is_there() {
        let store = Store::in_memory();
        let pixels = pixels_with(&store, (64, 32), [0, 0, 64, 32], [0.0, 0.0, 0.8, 1.0]);
        let project = photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![pixel_layer("y1", &pixels, Affine::IDENTITY), grade_layer()],
            None,
        );
        let settings = Settings {
            opacity: 0.5,
            ..green()
        };
        let fill = plan(&project, fill_painted(&project), [5.5, 5.5], settings);
        let region = mask_with(&store, (64, 32), [0, 0, 16, 16]);
        let ops = fill.filled(&store, &region, &fill.painted).unwrap();
        let history = applied(&project, &ops);
        let LayerContent::Pixel { pixels: filled, .. } = &layer_of(history.project(), "y1").content
        else {
            panic!("a pixel layer");
        };
        let [red, green, blue] = from_display([0.0, 1.0, 0.0]);
        let want = [0.5 * red, 0.5 * green, 0.5 * blue + 0.5 * 0.8, 1.0];
        assert!(near(pixel_of(&store, filled, (8, 8)), want));
        assert!(near(
            pixel_of(&store, filled, (40, 8)),
            [0.0, 0.0, 0.8, 1.0]
        ));
    }

    #[test]
    fn a_fill_on_a_mask_writes_the_luma_of_its_colour_into_a_reveal_all_start() {
        let store = Store::in_memory();
        let pixels = empty_pixels(&store, (64, 32));
        let project = photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![pixel_layer("y1", &pixels, Affine::IDENTITY), grade_layer()],
            None,
        );
        let painted = Painted::of(
            project.photos[0].current().unwrap(),
            Some("y1"),
            super::Paint::Mask,
        )
        .unwrap();
        assert_eq!(
            painted,
            Painted::Mask {
                layer: "y1".to_owned(),
                mask: None,
                pixels: true
            }
        );
        let black = Settings {
            colour: [0.0; 3],
            ..Settings::default()
        };
        let fill = plan(&project, painted, [12.5, 12.5], black);
        let region = mask_with(&store, (64, 32), [8, 8, 16, 8]);
        let ops = fill.filled(&store, &region, &fill.painted).unwrap();
        assert_eq!(ops.len(), 1, "{ops:?}");
        let history = applied(&project, &ops);
        let filled = layer_of(history.project(), "y1");
        let Some(Mask {
            pixels: mask,
            enabled: true,
        }) = &filled.mask
        else {
            panic!("a mask set, enabled: {:?}", filled.mask);
        };
        assert_eq!(value_of(&store, mask, (10, 10)), 0);
        assert_eq!(value_of(&store, mask, (23, 15)), 0);
        assert_eq!(value_of(&store, mask, (4, 4)), 255);
        assert_eq!(value_of(&store, mask, (40, 20)), 255);
        let set = store
            .set(&clavilux_pixels::Digest::parse(&mask.0).unwrap())
            .unwrap();
        assert_eq!((set.fill, set.width, set.height), (255, 64, 32));
        // The content of the layer is as it was: the mask alone is set.
        assert_eq!(filled.content, layer_of(&project, "y1").content);
    }

    #[test]
    fn a_grey_fill_on_a_mask_lays_its_luma_and_white_on_white_changes_nothing() {
        let store = Store::in_memory();
        let pixels = empty_pixels(&store, (64, 32));
        let held = Mask {
            pixels: put(&store, &crate::photo::tools::target::reveal_all((64, 32))),
            enabled: true,
        };
        let mut masked = pixel_layer("y1", &pixels, Affine::IDENTITY);
        masked.mask = Some(held);
        let project = photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![masked, grade_layer()],
            None,
        );
        let painted = Painted::of(
            project.photos[0].current().unwrap(),
            Some("y1"),
            super::Paint::Mask,
        )
        .unwrap();
        let region = mask_with(&store, (64, 32), [0, 0, 8, 8]);
        let white = Settings {
            colour: [1.0; 3],
            ..Settings::default()
        };
        let unchanged =
            plan(&project, painted.clone(), [2.5, 2.5], white).filled(&store, &region, &painted);
        assert_eq!(unchanged, Ok(vec![]));
        let grey = Settings {
            colour: [0.5; 3],
            ..Settings::default()
        };
        let ops = plan(&project, painted.clone(), [2.5, 2.5], grey)
            .filled(&store, &region, &painted)
            .unwrap();
        let history = applied(&project, &ops);
        let mask = layer_of(history.project(), "y1").mask.clone().unwrap();
        assert_eq!(value_of(&store, &mask.pixels, (3, 3)), 128);
        assert_eq!(value_of(&store, &mask.pixels, (30, 3)), 255);
    }

    #[test]
    fn a_fill_of_a_transformed_layer_fills_the_pixels_that_the_region_lies_on() {
        let store = Store::in_memory();
        let pixels = empty_pixels(&store, (32, 16));
        let moved = Affine([1.0, 0.0, 0.0, 1.0, 10.0, 4.0]);
        let project = photo_project(
            Path::new("still.png"),
            (64, 32),
            vec![pixel_layer("y1", &pixels, moved), grade_layer()],
            None,
        );
        let fill = plan(&project, fill_painted(&project), [20.5, 10.5], green());
        // The region over picture pixels 16..24 × 8..12: the layer's 6..14 × 4..8.
        let region = mask_with(&store, (64, 32), [16, 8, 8, 4]);
        let ops = fill.filled(&store, &region, &fill.painted).unwrap();
        let history = applied(&project, &ops);
        let LayerContent::Pixel {
            pixels: filled,
            transform,
            ..
        } = &layer_of(history.project(), "y1").content
        else {
            panic!("a pixel layer");
        };
        assert_eq!(*transform, moved);
        assert_eq!(pixel_of(&store, filled, (6, 4))[3], 1.0);
        assert_eq!(pixel_of(&store, filled, (13, 7))[3], 1.0);
        assert_eq!(pixel_of(&store, filled, (16, 4))[3], 0.0);
        assert_eq!(pixel_of(&store, filled, (6, 8))[3], 0.0);
    }

    #[test]
    fn the_options_of_the_fill_are_merged_and_those_out_of_bounds_refused() {
        let merged = Settings::default()
            .merged(&serde_json::json!({"tolerance": 10, "contiguous": false}))
            .unwrap();
        assert_eq!(
            (merged.tolerance, merged.contiguous, merged.all_layers),
            (10, false, true)
        );
        for wrong in [
            serde_json::json!({"opacity": 2}),
            serde_json::json!({"colour": [1, 0]}),
            serde_json::json!({"tolerance": 300}),
            serde_json::json!({"size": 40}),
            serde_json::json!([1]),
        ] {
            let refusal = Settings::default().merged(&wrong).unwrap_err();
            assert_eq!(refusal.reason, "options", "{wrong}");
        }
    }

    #[test]
    fn a_fill_floods_only_the_region_like_the_point_clicked() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        png(&path, 64, 32, |x, _| {
            if x < 32 {
                [200, 40, 40]
            } else {
                [40, 40, 200]
            }
        });
        let store = Store::in_memory();
        let pixels = empty_pixels(&store, (64, 32));
        let selection = Selection {
            mask: mask_with(&store, (64, 32), [0, 0, 64, 16]),
        };
        for selected in [None, Some(selection)] {
            let project = photo_project(
                &path,
                (64, 32),
                vec![pixel_layer("y1", &pixels, Affine::IDENTITY), grade_layer()],
                selected.clone(),
            );
            let fill = plan(&project, fill_painted(&project), [10.5, 10.5], green());
            let mut drawn = drawer(std::sync::Arc::clone(&gpu), dir.path());
            let region = fill.region(&store, &mut drawn).unwrap().unwrap();
            let ops = fill.filled(&store, &region, &fill.painted).unwrap();
            super::unstage_set(&store, &region);
            let history = applied(&project, &ops);
            let LayerContent::Pixel { pixels: filled, .. } =
                &layer_of(history.project(), "y1").content
            else {
                panic!("a pixel layer");
            };
            assert_eq!(pixel_of(&store, filled, (10, 10))[3], 1.0, "{selected:?}");
            assert_eq!(pixel_of(&store, filled, (5, 2))[3], 1.0, "{selected:?}");
            assert_eq!(pixel_of(&store, filled, (50, 10))[3], 0.0, "{selected:?}");
            let below = if selected.is_some() { 0.0 } else { 1.0 };
            assert_eq!(pixel_of(&store, filled, (10, 25))[3], below, "{selected:?}");
        }
    }
}
