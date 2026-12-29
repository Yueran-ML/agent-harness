//! The brush and the eraser (spec §7.7, §7.9a): on the pixels of a pixel layer that is not
//! locked, or on the mask of any layer that is not locked and is not the grade layer.
//!
//! A stroke is the brush engine's ([`super::stroke`]): a round brush of a size (picture pixels),
//! a hardness, a flow and an opacity, the pressure of a pen making it smaller (and, where asked,
//! lighter), its colour laid Normal over the layer's pixels (the eraser lowers their alpha), or
//! the colour's luma laid on the mask (the eraser paints 0: black hides, white shows). On a layer
//! without a mask, the first stroke starts from a mask of 255 over the whole picture (Reveal All)
//! and its commit sets the mask, in the same step. A pixel layer smaller than the picture is grown
//! to hold it, by whole tiles to its left and top (its transform moved with them, so that nothing
//! moves on the picture), as its first stroke begins.
//!
//! Every stroke is one transaction, one step to undo: one `set_layer` of the layer's content or
//! its mask, worked out off the monitor's thread. A stroke begun before the one before it has
//! landed (the pen put down again while that one is persisted) is laid on that one's result,
//! which the tool keeps staged until the look shown no longer names it, and its commit expects
//! the layer as that one's commit left it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use clavilux_model::layers::{self, Affine, Hash, Layer, LayerContent, Mask};
use clavilux_model::{Look, Project};
use clavilux_pixels::{Digest, PixelsError, Store, TileSet};
use clavilux_view::{Button, Cursor, PointerKind};
use serde::Deserialize;
use serde_json::Value;

use super::input::Mapping;
use super::stroke::{self, Dabber, Finished, Lay, Staged, Stroke, Tip};
use super::{
    ops, target, Action, Changed, Commit, Paint, Tool, ToolContext, ToolEvent, ToolMarks,
    ToolRefusal, ToolSpec,
};
use crate::photo::jobs::EngineParts;

/// How often, at most, a stroke under way is staged for the monitor to draw.
const UPDATES: Duration = Duration::from_millis(16);

/// The luma of the sRGB primaries (Rec.709), by which a colour is laid on a mask.
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The options of the brush and the eraser (spec §7.7), as `photo.tool` and `photo.tool.set`
/// give them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrushOptions {
    /// The diameter of the brush, in picture pixels: 1 to 5000.
    pub size: f64,
    /// The share of its radius that it covers wholly, 0 to 1.
    pub hardness: f64,
    /// The most that a stroke covers, 0 to 1.
    pub opacity: f64,
    /// How much each dab adds, 0 to 1.
    pub flow: f64,
    /// How far apart its dabs are, as a share of its size: 0.01 to 10.
    pub spacing: f64,
    /// Whether a pen's pressure makes it smaller, and lighter.
    pub pressure_size: bool,
    pub pressure_opacity: bool,
    /// The colour of the brush, sRGB 0 to 1 (on a mask, its luma: black hides, white shows).
    pub colour: [f64; 3],
    /// How much the pointer's points are smoothed, 0 to 1.
    pub smoothing: f64,
}

impl BrushOptions {
    /// The options a brush starts with: of size 40, hard 0.8 (0.5 on a mask), opaque, of full
    /// flow, dabs a quarter of its size apart, the pressure sizing it, black, smoothed by 0.1.
    #[must_use]
    pub fn defaults(paint: Paint) -> BrushOptions {
        BrushOptions {
            size: 40.0,
            hardness: if paint == Paint::Mask { 0.5 } else { 0.8 },
            opacity: 1.0,
            flow: 1.0,
            spacing: 0.25,
            pressure_size: true,
            pressure_opacity: false,
            colour: [0.0; 3],
            smoothing: 0.1,
        }
    }

    /// These, with the options of `given` (an object, or null for none) in place of theirs.
    ///
    /// # Errors
    /// `given` is not an object of options of the brush, or one of them is out of its bounds
    /// (`options`).
    pub fn merged(&self, given: &Value) -> Result<BrushOptions, ToolRefusal> {
        if given.is_null() {
            return Ok(*self);
        }
        let given: Given = serde_json::from_value(given.clone()).map_err(|error| {
            ToolRefusal::new("options", format!("the options of the brush: {error}"))
        })?;
        let mut merged = *self;
        if let Some(size) = given.size {
            merged.size = within("size", size, 1.0, 5000.0)?;
        }
        if let Some(hardness) = given.hardness {
            merged.hardness = within("hardness", hardness, 0.0, 1.0)?;
        }
        if let Some(opacity) = given.opacity {
            merged.opacity = within("opacity", opacity, 0.0, 1.0)?;
        }
        if let Some(flow) = given.flow {
            merged.flow = within("flow", flow, 0.0, 1.0)?;
        }
        if let Some(spacing) = given.spacing {
            merged.spacing = within("spacing", spacing, 0.01, 10.0)?;
        }
        if let Some(smoothing) = given.smoothing {
            merged.smoothing = within("smoothing", smoothing, 0.0, 1.0)?;
        }
        if let Some(colour) = given.colour {
            for channel in colour {
                within("colour", channel, 0.0, 1.0)?;
            }
            merged.colour = colour;
        }
        merged.pressure_size = given.pressure_size.unwrap_or(merged.pressure_size);
        merged.pressure_opacity = given.pressure_opacity.unwrap_or(merged.pressure_opacity);
        Ok(merged)
    }
}

/// The options given, each where it is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    size: Option<f64>,
    hardness: Option<f64>,
    opacity: Option<f64>,
    flow: Option<f64>,
    spacing: Option<f64>,
    pressure_size: Option<bool>,
    pressure_opacity: Option<bool>,
    colour: Option<[f64; 3]>,
    smoothing: Option<f64>,
}

/// `value` of the option `name`, refused where it is not a number from `low` to `high`.
fn within(name: &str, value: f64, low: f64, high: f64) -> Result<f64, ToolRefusal> {
    if value.is_finite() && (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(ToolRefusal::new(
            "options",
            format!("the {name} of the brush is from {low} to {high}, not {value}"),
        ))
    }
}

/// What a stroke changes of its layer: its content (the pixels), or its mask.
#[derive(Clone, Debug, PartialEq)]
pub enum Painted {
    Content(LayerContent),
    Mask(Option<Mask>),
}

impl Painted {
    /// What a stroke that paints `paint` changes of `layer`, as it is.
    #[must_use]
    pub fn of(layer: &Layer, paint: Paint) -> Painted {
        match paint {
            Paint::Pixels => Painted::Content(layer.content.clone()),
            Paint::Mask => Painted::Mask(layer.mask.clone()),
        }
    }

    /// The set that it names, where it names one (provisional while a stroke has it staged).
    #[must_use]
    pub fn set(&self) -> Option<Digest> {
        match self {
            Painted::Content(LayerContent::Pixel { pixels, .. }) => Digest::parse(&pixels.0),
            Painted::Mask(Some(mask)) => Digest::parse(&mask.pixels.0),
            Painted::Content(_) | Painted::Mask(None) => None,
        }
    }

    /// It put on `layer`.
    fn put_on(&self, layer: &mut Layer) {
        match self {
            Painted::Content(content) => layer.content = content.clone(),
            Painted::Mask(mask) => layer.mask.clone_from(mask),
        }
    }

    /// The op that sets it on layer `layer` of the current version of `photo`.
    #[must_use]
    pub fn op(&self, photo: &str, layer: &str) -> Value {
        match self {
            Painted::Content(content) => ops::set_content_json(photo, layer, content),
            Painted::Mask(mask) => ops::set_mask_json(photo, layer, mask.as_ref()),
        }
    }
}

/// How a stroke's result is named: of a pixel layer, its content with the set's hash (where its
/// pixels lie, and its marks kept); of a mask, the mask with it (enabled as it was).
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Pixels {
        transform: Affine,
        retouch: bool,
        generated: bool,
    },
    Mask {
        enabled: bool,
    },
}

impl Shape {
    /// The value that names the set `pixels`.
    #[must_use]
    pub fn named(&self, pixels: Hash) -> Painted {
        match self {
            Shape::Pixels {
                transform,
                retouch,
                generated,
            } => Painted::Content(LayerContent::Pixel {
                pixels,
                transform: *transform,
                retouch: *retouch,
                generated: *generated,
            }),
            Shape::Mask { enabled } => Painted::Mask(Some(Mask {
                pixels,
                enabled: *enabled,
            })),
        }
    }
}

/// What a stroke's commit applied, told once its `finish` has run, for a stroke begun on it.
#[derive(Debug, Default)]
pub struct Landing(Mutex<Option<Painted>>);

impl Landing {
    /// It applied (or found) `painted`.
    pub fn put(&self, painted: Painted) {
        *lock(&self.0) = Some(painted);
    }

    /// What it applied, once its `finish` has run.
    #[must_use]
    pub fn get(&self) -> Option<Painted> {
        lock(&self.0).clone()
    }
}

/// What a stroke's commit expects of its layer, checked under the lock before its op is
/// applied: as it was at the down; or, of a stroke begun before the one before it landed, as
/// that one's commit left it.
pub enum Expected {
    Was(Painted),
    After(Arc<Landing>),
}

impl Expected {
    /// What it expects, as far as it is known now.
    #[must_use]
    pub fn value(&self) -> Option<Painted> {
        match self {
            Expected::Was(painted) => Some(painted.clone()),
            Expected::After(landing) => landing.get(),
        }
    }

    /// Whether the layer `layer` of the current version (`version`, still the current one) of
    /// photo `photo` of `project` is as it expects, and not locked.
    #[must_use]
    pub fn holds(
        &self,
        project: &Project,
        photo: &str,
        layer: &str,
        paint: Paint,
        version: usize,
    ) -> bool {
        let Some(look) = project
            .photos
            .iter()
            .find(|found| found.id == photo)
            .filter(|found| found.version == version)
            .and_then(|found| found.current())
        else {
            return false;
        };
        let Some((_, found)) = layers::find(&look.layers, layer) else {
            return false;
        };
        !found.locked && self.value() == Some(Painted::of(found, paint))
    }
}

/// The `finish` of a stroke's commit, off the monitor's thread: the set `set` that it staged
/// (none where it staged nothing) persisted, the value that names it told to `landing`, and the
/// one op that sets it on layer `layer` of photo `photo`; no op where the layer would be as
/// `expected` has it.
///
/// # Errors
/// The set, or a tile of it, cannot be persisted (`missing_pixels`).
pub fn finish_stroke(
    store: &Store,
    photo: &str,
    layer: &str,
    set: Option<Digest>,
    shape: &Shape,
    expected: &Expected,
    landing: &Landing,
) -> Result<Vec<Value>, ToolRefusal> {
    let Some(set) = set else {
        if let Some(value) = expected.value() {
            landing.put(value);
        }
        return Ok(Vec::new());
    };
    let real = store.persist_set(&set).map_err(|error| pixels(&error))?;
    let value = shape.named(Hash(real.hex()));
    landing.put(value.clone());
    if expected.value().as_ref() == Some(&value) {
        return Ok(Vec::new());
    }
    Ok(vec![value.op(photo, layer)])
}

/// The refusal of what the pixel store cannot do.
fn pixels(error: &PixelsError) -> ToolRefusal {
    super::fill::store_refused(error)
}

/// The last stroke, kept while the look shown may name what it staged: what a stroke begun on
/// it before it lands starts from.
struct Last {
    staged: Arc<Staged>,
    sets: Vec<Digest>,
    working: TileSet,
    transform: Affine,
    landing: Arc<Landing>,
}

/// A stroke under way.
struct Going {
    stroke: Stroke,
    dabber: Dabber,
    tip: Tip,
    /// Picture pixels to the target's own: the inverse of a pixel layer's transform.
    inverse: Affine,
    /// The look shown as the stroke began, and the place of its layer.
    look: Look,
    index: usize,
    shape: Shape,
    expected: Expected,
    version: usize,
    staged_at: Option<Instant>,
}

impl Going {
    /// Where `event` is in the target's own pixels: on a pixel layer, through its transform⁻¹
    /// from its place in the stack; on a mask, its place in the stack.
    fn point_of(&self, event: &ToolEvent) -> [f64; 2] {
        let (x, y) = self.inverse.apply((event.at_target[0], event.at_target[1]));
        [x, y]
    }

    /// The dabs that the point of `event` places, laid into the stroke.
    fn dab(&mut self, event: &ToolEvent) {
        let point = self.point_of(event);
        for (centre, pressure) in self.dabber.add(point, f64::from(event.pressure)) {
            let (radius, alpha) = self.tip.at(pressure);
            self.stroke.dab(centre, radius, alpha, self.tip.hardness);
        }
    }

    /// The look shown with the layer's pixels or mask named by `set`.
    fn showing(&self, set: &Digest) -> Look {
        let mut look = self.look.clone();
        if let Some(layer) = look.layers.get_mut(self.index) {
            self.shape.named(Hash(set.hex())).put_on(layer);
        }
        look
    }
}

/// The brush or the eraser bound.
pub struct Brush {
    erase: bool,
    paint: Paint,
    photo: String,
    layer: String,
    options: BrushOptions,
    defaults: BrushOptions,
    going: Option<Going>,
    /// Where the pointer was last on the picture: where the ring is drawn.
    last_at: Option<[f64; 2]>,
    last: Option<Last>,
}

/// The brush (`brush`) or the eraser (`eraser`) of `spec`, on the pixels of its layer or on its
/// mask.
///
/// # Errors
/// The kind is neither (`kind`); the layer is not one that it paints (`layer`, `layer_kind`,
/// `layer_locked`); an option is not one of the brush's or out of its bounds (`options`).
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    let erase = match spec.kind.as_str() {
        "brush" => false,
        "eraser" => true,
        other => {
            return Err(ToolRefusal::new(
                "kind",
                format!("{other} is not the brush or the eraser"),
            ))
        }
    };
    let layer = match spec.paint {
        Paint::Pixels => target::pixel_target(context.look, spec)?
            .id()
            .map(str::to_owned),
        Paint::Mask => Some(target::mask_target(context.look, spec)?.layer.id),
    }
    .unwrap_or_default();
    let defaults = BrushOptions::defaults(spec.paint);
    let options = defaults.merged(&spec.options)?;
    Ok(Box::new(Brush {
        erase,
        paint: spec.paint,
        photo: context.photo.to_owned(),
        layer,
        options,
        defaults,
        going: None,
        last_at: None,
        last: None,
    }))
}

impl Brush {
    /// What it lays.
    fn lay(&self, eraser: bool) -> Lay {
        let [red, green, blue] = self.options.colour;
        match (self.paint, self.erase || eraser) {
            (Paint::Pixels, false) => Lay::Colour(crate::photo::pictures::from_display([
                narrow(red),
                narrow(green),
                narrow(blue),
            ])),
            (Paint::Pixels, true) => Lay::Erase,
            (Paint::Mask, false) => Lay::Value(narrow(
                255.0 * (LUMA[0] * red + LUMA[1] * green + LUMA[2] * blue),
            )),
            (Paint::Mask, true) => Lay::Value(0.0),
        }
    }

    /// Its layer in `look`, with its place.
    fn target_in(&self, look: &Look) -> Result<(usize, Layer), ToolRefusal> {
        let layer = Some(self.layer.as_str());
        match self.paint {
            Paint::Pixels => {
                let found = target::pixel_target_of(look, layer)?;
                let index = found.index;
                found
                    .layer
                    .map(|layer| (index, layer))
                    .ok_or_else(|| ToolRefusal::new("layer", "the layer is not there"))
            }
            Paint::Mask => {
                let found = target::mask_target_of(look, layer)?;
                Ok((found.index, found.layer))
            }
        }
    }

    /// The last stroke let go of where the look shown no longer names what it staged.
    fn prune(&mut self, look: &Look) {
        let shown = layers::find(&look.layers, &self.layer)
            .and_then(|(_, layer)| Painted::of(layer, self.paint).set());
        let named = self
            .last
            .as_ref()
            .is_some_and(|last| shown.is_some_and(|set| last.sets.contains(&set)));
        if !named {
            self.last = None;
        }
    }

    /// The set and the transform that a stroke on `value` begins on (the identity for a mask):
    /// a pixel layer's set grown to hold the picture of `picture` pixels; a mask's set, or Reveal
    /// All of the picture where there is none.
    fn base_of(
        &self,
        store: &Store,
        value: &Painted,
        picture: (u32, u32),
    ) -> Result<(TileSet, Affine), ToolRefusal> {
        let read = |hash: &Hash| -> Result<TileSet, ToolRefusal> {
            let digest = Digest::parse(&hash.0).ok_or_else(|| {
                ToolRefusal::new("missing_pixels", format!("{} names no set", hash.0))
            })?;
            Ok(store
                .set(&digest)
                .map_err(|error| pixels(&error))?
                .as_ref()
                .clone())
        };
        match value {
            Painted::Content(LayerContent::Pixel {
                pixels, transform, ..
            }) => {
                let set = read(pixels)?;
                let wanted = stroke::picture_on_layer(picture, transform);
                Ok(wanted
                    .and_then(|wanted| stroke::grown(&set, transform, wanted))
                    .unwrap_or((set, *transform)))
            }
            Painted::Mask(Some(mask)) => Ok((read(&mask.pixels)?, Affine::IDENTITY)),
            Painted::Mask(None) => Ok((target::reveal_all(picture), Affine::IDENTITY)),
            Painted::Content(_) => Err(ToolRefusal::new(
                "layer_kind",
                format!("layer {} is not a pixel layer", self.layer),
            )),
        }
    }

    /// A stroke begun on the look of `context`, before its first dab.
    fn begin(&self, context: &ToolContext<'_>, eraser: bool) -> Result<Going, ToolRefusal> {
        let (index, layer) = self.target_in(context.look)?;
        let mut value = Painted::of(&layer, self.paint);
        let photo = context
            .project
            .photos
            .iter()
            .find(|found| found.id == context.photo)
            .ok_or_else(|| ToolRefusal::new("photo", "the photo is not in the project"))?;
        let version = photo.version;
        let shown_set = value.set().filter(Digest::is_provisional);
        let chained =
            shown_set.and_then(|set| self.last.as_ref().filter(|last| last.sets.contains(&set)));
        if shown_set.is_some() && chained.is_none() {
            // What another tool staged and has not landed: the stroke begins on the layer as the
            // project has it.
            let look = photo
                .current()
                .ok_or_else(|| ToolRefusal::new("photo", "the photo has no current version"))?;
            value = Painted::of(&self.target_in(look)?.1, self.paint);
        }
        let picture = Mapping::of(context).picture_size();
        let (base, transform, before, expected) = if let Some(last) = chained {
            (
                last.working.clone(),
                last.transform,
                Some(Arc::clone(&last.staged)),
                Expected::After(Arc::clone(&last.landing)),
            )
        } else {
            let (set, transform) = self.base_of(context.store, &value, picture)?;
            (set, transform, None, Expected::Was(value.clone()))
        };
        let shape = match (&value, &layer.content) {
            (
                Painted::Content(_),
                LayerContent::Pixel {
                    retouch, generated, ..
                },
            ) => Shape::Pixels {
                transform,
                retouch: *retouch,
                generated: *generated,
            },
            (Painted::Mask(mask), _) => Shape::Mask {
                enabled: mask.as_ref().is_none_or(|mask| mask.enabled),
            },
            (Painted::Content(_), _) => {
                return Err(ToolRefusal::new(
                    "layer_kind",
                    format!("layer {} is not a pixel layer", self.layer),
                ))
            }
        };
        // Sizes are of the picture; a pixel layer's own pixels may be larger or smaller.
        let (inverse, scale) = match self.paint {
            Paint::Pixels => {
                let inverse = transform.inverse().ok_or_else(|| {
                    ToolRefusal::new("layer_kind", "the layer's transform has no inverse")
                })?;
                (inverse, own_per_picture(&transform))
            }
            Paint::Mask => (Affine::IDENTITY, 1.0),
        };
        let options = self.options;
        let tip = Tip {
            radius: options.size / 2.0 * scale,
            hardness: options.hardness,
            flow: options.flow,
            pressure_size: options.pressure_size,
            pressure_opacity: options.pressure_opacity,
        };
        let stroke = Stroke::new(
            Arc::clone(context.store),
            base,
            transform,
            self.lay(eraser),
            options.opacity,
            before,
        );
        Ok(Going {
            stroke,
            dabber: Dabber::new(options.spacing * options.size * scale, options.smoothing),
            tip,
            inverse,
            look: context.look.clone(),
            index,
            shape,
            expected,
            version,
            staged_at: None,
        })
    }

    /// The stroke under way staged for the monitor to draw: the look to show, or nothing new.
    fn updated(&mut self, context: &mut ToolContext<'_>) -> Result<Changed, ToolRefusal> {
        let Some(going) = self.going.as_mut() else {
            return Ok(Changed::Marks);
        };
        let staged = going.stroke.stage().map_err(|error| pixels(&error))?;
        going.staged_at = Some(Instant::now());
        let Some(staging) = staged else {
            return Ok(Changed::Marks);
        };
        *context.serial += 1;
        Ok(Changed::Pending {
            look: going.showing(&staging.set),
            dirty: staging.dirty,
            tint: None,
        })
    }

    /// A stroke begun at `event`: its first dab, shown.
    fn down(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        let mut going = self.begin(context, event.eraser)?;
        going.dab(event);
        self.going = Some(going);
        self.updated(context)
    }

    /// The stroke under way taken on to `event`: shown at most every [`UPDATES`].
    fn moved(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        let Some(going) = self.going.as_mut() else {
            return Ok(Changed::Marks);
        };
        going.dab(event);
        if going
            .staged_at
            .is_some_and(|staged| staged.elapsed() < UPDATES)
        {
            return Ok(Changed::Marks);
        }
        self.updated(context)
    }

    /// The stroke under way ended: what it left kept for a stroke begun on it, and its commit.
    fn up(&mut self) -> Result<Changed, ToolRefusal> {
        let Some(going) = self.going.take() else {
            return Ok(Changed::Nothing);
        };
        let Going {
            stroke,
            shape,
            expected,
            version,
            ..
        } = going;
        let finished = stroke.finish().map_err(|error| pixels(&error))?;
        let landing = Arc::new(Landing::default());
        self.last = finished.set.map(|_| Last {
            staged: Arc::clone(&finished.staged),
            sets: finished.sets.clone(),
            working: finished.working.clone(),
            transform: finished.transform,
            landing: Arc::clone(&landing),
        });
        Ok(Changed::Commit(
            self.commit(finished, shape, expected, version, landing),
        ))
    }

    /// The commit of a stroke that left `finished`.
    fn commit(
        &self,
        finished: Finished,
        shape: Shape,
        expected: Expected,
        version: usize,
        landing: Arc<Landing>,
    ) -> Commit {
        let Finished { set, staged, .. } = finished;
        let (photo, layer, paint) = (self.photo.clone(), self.layer.clone(), self.paint);
        let (named_photo, named_layer) = (photo.clone(), layer.clone());
        let expected = Arc::new(expected);
        let checked = Arc::clone(&expected);
        let finish = move |parts: &EngineParts| {
            let ops = finish_stroke(
                &parts.pixels,
                &named_photo,
                &named_layer,
                set,
                &shape,
                &expected,
                &landing,
            );
            // What it staged is let go of once it is persisted, where nothing else holds it.
            drop(staged);
            ops
        };
        let check = move |project: &Project| checked.holds(project, &photo, &layer, paint, version);
        Commit {
            finish: Box::new(finish),
            check: Box::new(check),
            staged: Vec::new(),
        }
    }
}

/// `value` as a float of single precision.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a colour of 0 to 1, or a value of 0 to 255"
)]
fn narrow(value: f64) -> f32 {
    value as f32
}

/// How many of a layer's own pixels a picture pixel is across, of a layer placed by
/// `transform`: one over the square root of the area that it makes of a pixel.
fn own_per_picture(transform: &Affine) -> f64 {
    let [across, down_of_across, across_of_down, down, _, _] = transform.0;
    let area = (across * down - down_of_across * across_of_down).abs();
    if area > 0.0 {
        1.0 / area.sqrt()
    } else {
        1.0
    }
}

impl Tool for Brush {
    fn settled(&mut self, context: &ToolContext<'_>) {
        self.prune(context.look);
    }

    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        if event.kind == PointerKind::Leave {
            self.last_at = None;
            return Ok(Changed::Marks);
        }
        if event.at.iter().all(|value| value.is_finite()) {
            self.last_at = Some(event.at);
        }
        let going = self.going.is_some();
        if !going {
            self.prune(context.look);
        }
        let left = event.button == Some(Button::Left);
        // A drag that the window lost ends as if its button were let go.
        let ends = going && (left || event.kind == PointerKind::Cancel);
        match event.kind {
            PointerKind::Down if left && !going => self.down(context, event),
            PointerKind::Move if going => self.moved(context, event),
            PointerKind::Up | PointerKind::Cancel if ends => self.up(),
            PointerKind::Wheel => Ok(Changed::Nothing),
            _ => Ok(Changed::Marks),
        }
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
        match action {
            // The stroke dropped, and what it staged with it; the monitor drops its pending look.
            Action::Cancel => Ok(if self.going.take().is_some() {
                Changed::Marks
            } else {
                Changed::Nothing
            }),
            Action::Commit => self.up(),
            Action::Reset => {
                self.options = self.defaults;
                Ok(Changed::Marks)
            }
            Action::ClearSource => Ok(Changed::Nothing),
        }
    }

    fn marks(&self, _context: &ToolContext<'_>) -> ToolMarks {
        let Some(at) = self.last_at else {
            return ToolMarks::default();
        };
        let radius = self.options.size / 2.0;
        let hardness = self.options.hardness;
        let mut rings = vec![(at, radius)];
        if hardness > 0.0 && hardness < 1.0 {
            rings.push((at, hardness * radius));
        }
        ToolMarks {
            rings,
            ..ToolMarks::default()
        }
    }

    fn cursor(&self) -> Cursor {
        Cursor::None
    }
}
