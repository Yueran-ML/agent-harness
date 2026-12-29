//! The layer stack of a version of a photo, drawn (photo plan P11, P15, P16, BE2; spec §6).
//!
//! A version without layers is drawn as it always was (`super::draw`). One with layers is drawn
//! in two zones (D2): **zone L**, the background (the picture that the version starts from, its
//! camera raw developed and its lenses corrected) and every layer below the grade layer, put
//! together on the processor in linear Rec.2020, premultiplied, in picture space
//! (`compose`); and **zone G**, the grade and the pixel layers above the grade layer, on the
//! card ([`above`]). Every bitmap of a stack is in picture space, of the picture's size; the legs
//! of a reshape layer stretch rows of the upright picture after zone L ([`LegsMap`]), so that what
//! the frame frames is the **grown picture** ([`canvas_size`]) while no bitmap is ever moved.
//!
//! - `compose`: the loop of zone L, the blends, and the composite made a picture of the scene,
//!   cut to what is drawn and stretched by the legs.
//! - [`pixel`], [`masks`]: the samples of pixel layers and the shares of masks, from the pyramids
//!   of their tiles or bilinearly through a layer's transform.
//! - [`adjust`], [`smooth`], [`warp`]: adjustment layers through the compositor, smoothing by
//!   frequency separation, and liquify and reshape fields.
//! - [`beauty`], [`reshape`]: the beauty and reshape layers, whose work package fills them.
//! - [`cache`]: what the stack keeps between draws, and the reads that draw what cannot be read as
//!   its fill.
//!
//! What tools and jobs call ([`StackParts`], [`composite_until`], [`apply_layers`], [`reach`],
//! [`legs`]) is the spec's §7.9c. What cannot be read is left out there, as in a draw; the jobs
//! that take away the layers that they put together call [`composite_complete`] and
//! [`apply_complete`], which fail instead.

mod above;
mod adjust;
pub mod beauty;
pub mod cache;
mod compose;
mod masks;
mod pixel;
pub mod reshape;
mod smooth;
#[cfg(test)]
mod tests;
mod warp;

use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use clavilux_compose::grade::{stage_of, GradeOptions, NoLuts};
use clavilux_media::NativePicture;
use clavilux_model::beauty::{Beauty, Reshape};
use clavilux_model::grade::Grade;
use clavilux_model::layers::{Hash, Layer, LayerContent};
use clavilux_model::{Look, Project};
use clavilux_pixels::{Plane, Rect, Store};
use clavilux_warp::reshape::legs::Rows;
use serde_json::json;

pub use above::{layer_of, Above};
pub use cache::StackCache;
pub use compose::plane_of;

use super::draw::{pad_of, photo_of, upright_of};
use super::geometry::Dihedral;
use super::still::Wanted;
use super::Drawer;
use crate::rpc::{self, Fault};
use compose::{Doing, Place, Run};

/// The rows of the frame that the reach of a neighbourhood is said in.
const REFERENCE: f64 = 1080.0;

/// How far a warp whose field no drawer has read yet is taken to reach, as a share of the shorter
/// side of the picture.
const UNKNOWN_WARP: f64 = 0.1;

/// How far a beauty layer is taken to read about each pixel, as a share of the shorter side of
/// the picture: its faces' widest neighbourhoods (§13.5).
const BEAUTY_READS: f64 = 0.05;

/// The level pixels that a warp reads beyond its displacement: the bicubic's four by four.
const WARP_MARGIN: f64 = 3.0;

/// How many legs maps are kept, those made last.
const LEGS_KEPT: usize = 8;

/// The picture of a version that zone L is made of: its size as it is stored, and how its media
/// puts it upright.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub picture: (u32, u32),
    pub upright: Dihedral,
}

/// What the stack reads with: the store, a drawer (its still library for the background, its
/// compositor for adjust grades), and the photo and look composited. Made on the monitor's
/// thread from a `ToolContext`, in a job inside `parts.prober.with(|drawer| …)`.
pub struct StackParts<'a> {
    pub store: &'a Store,
    pub drawer: &'a mut Drawer,
    pub project: &'a Project,
    pub photo: &'a str,
    pub look: &'a Look,
}

impl<'a> StackParts<'a> {
    /// The parts of the photo and the look of a bound tool: its store, and the monitor's drawer.
    pub fn of(context: &'a mut crate::photo::tools::ToolContext<'_>) -> StackParts<'a> {
        StackParts {
            store: context.store.as_ref(),
            drawer: &mut *context.drawer,
            project: context.project.as_ref(),
            photo: context.photo,
            look: context.look,
        }
    }
}

impl Doing for StackParts<'_> {
    fn adjust(
        &mut self,
        layer: &str,
        grade: &Grade,
        c: &Plane<[f32; 4]>,
        place: Place,
        shape: Shape,
    ) -> Result<Option<Plane<[f32; 4]>>, Fault> {
        adjust::adjusted(self, layer, grade, c, place, shape)
    }

    fn beauty(
        &mut self,
        settings: &Beauty,
        c: &mut Plane<[f32; 4]>,
        place: Place,
        missing: &mut bool,
    ) -> Result<bool, Fault> {
        beauty::apply(self, settings, c, place.rect, place.level, missing, None)
    }

    fn reshape(&mut self, settings: &Reshape) -> Result<Option<Arc<reshape::ReshapeField>>, Fault> {
        reshape::field(self, settings)
    }

    fn picture_key(&mut self) -> Option<String> {
        crate::photo::store::analysis_key(self.project, self.photo)
    }
}

/// Whether `look` has a layer that is not the grade layer: a version drawn through the stack.
/// One of no layers, or of the grade layer alone, is drawn as it always was (§6.1 step 0).
#[must_use]
pub fn stacked(look: &Look) -> bool {
    look.layers
        .iter()
        .any(|layer| !matches!(layer.content, LayerContent::Grade))
}

/// Whether the grade of `look` is drawn: it has no layers, or its grade layer is shown.
#[must_use]
pub fn graded(look: &Look) -> bool {
    look.layers
        .iter()
        .find(|layer| matches!(layer.content, LayerContent::Grade))
        .is_none_or(|layer| layer.visible)
}

/// The place of the grade layer of `look`: its stack's length where it has none.
fn grade_at(look: &Look) -> usize {
    clavilux_model::layers::grade_index(&look.layers).unwrap_or(look.layers.len())
}

/// The layers of `look` below its grade layer that are shown, from the bottom up.
#[must_use]
pub fn below(look: &Look) -> Vec<&Layer> {
    look.layers[..grade_at(look)]
        .iter()
        .filter(|layer| layer.visible)
        .collect()
}

/// The pixel layers of `look` above its grade layer that are shown, from the bottom up.
#[must_use]
pub fn above_grade(look: &Look) -> Vec<&Layer> {
    look.layers
        .get(grade_at(look) + 1..)
        .unwrap_or_default()
        .iter()
        .filter(|layer| layer.visible && matches!(layer.content, LayerContent::Pixel { .. }))
        .collect()
}

/// The reshape layer of `look` that is shown, below its grade layer.
fn shown_reshape(look: &Look) -> Option<&Reshape> {
    below(look)
        .into_iter()
        .find_map(|layer| match &layer.content {
            LayerContent::Reshape(reshape) => Some(&**reshape),
            _ => None,
        })
}

/// The size of a picture of `size` at `level` of its pyramid: each side halved so many times,
/// rounded up.
#[must_use]
pub fn level_size(size: (u32, u32), level: u32) -> (u32, u32) {
    let step = 1_u32 << level.min(30);
    (size.0.div_ceil(step).max(1), size.1.div_ceil(step).max(1))
}

/// The stored size of the grown picture of `look` (§6.7): what the frame frames. The still's
/// stored size, grown by the `grow()` rows of the upright picture of its shown reshape layer.
#[must_use]
pub fn canvas_size(still: (u32, u32), upright: Dihedral, look: &Look) -> (u32, u32) {
    legs(look, still, upright).map_or(still, |legs| legs.grown())
}

/// The rows of the grown upright picture taken back to the picture's
/// (`clavilux_warp::reshape::legs`), as the picture is stored.
pub struct LegsMap {
    /// The stored size of the picture.
    picture: (u32, u32),
    /// How its media puts it upright.
    upright: Dihedral,
    /// The band and the slider of the legs that it is made of.
    band: [f64; 2],
    legs: f64,
    /// The rows of the grown upright picture.
    rows: Rows,
}

impl fmt::Debug for LegsMap {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LegsMap")
            .field("picture", &self.picture)
            .field("upright", &self.upright)
            .field("band", &self.band)
            .field("legs", &self.legs)
            .field("grow", &self.rows.grow)
            .finish_non_exhaustive()
    }
}

impl LegsMap {
    /// Whether it is the map of these: compared to the bit.
    fn is_of(&self, picture: (u32, u32), upright: Dihedral, band: [f64; 2], legs: f64) -> bool {
        self.picture == picture
            && self.upright == upright
            && self.band.map(f64::to_bits) == band.map(f64::to_bits)
            && self.legs.to_bits() == legs.to_bits()
    }

    fn picture_f(&self) -> (f64, f64) {
        (f64::from(self.picture.0), f64::from(self.picture.1))
    }

    fn grown_f(&self) -> (f64, f64) {
        let grown = self.grown();
        (f64::from(grown.0), f64::from(grown.1))
    }

    /// The stored size of the grown picture.
    #[must_use]
    pub fn grown(&self) -> (u32, u32) {
        let (width, height) = self.upright.size(self.picture);
        let rows = u32::try_from(self.rows.source.len()).unwrap_or(height);
        self.upright.inverse().size((width, rows.max(height)))
    }

    /// Whether the rows of the upright picture that it stretches are columns of the picture as it
    /// is stored.
    #[must_use]
    pub fn stretches_columns(&self) -> bool {
        self.upright.swaps()
    }

    /// The point of the picture (stored orientation, its own pixels) that point `stored` of the
    /// grown picture shows.
    #[must_use]
    pub fn picture_of_grown(&self, stored: (f64, f64)) -> (f64, f64) {
        let up = self.upright.apply(stored, self.grown_f());
        let up = (up.0, self.rows.picture_of(up.1));
        let size = self.upright.size(self.picture_f());
        self.upright.inverse().apply(up, size)
    }

    /// The point of the grown picture that shows point `stored` of the picture: the inverse of
    /// [`LegsMap::picture_of_grown`] (its rows are monotonic).
    #[must_use]
    pub fn grown_of_picture(&self, stored: (f64, f64)) -> (f64, f64) {
        let up = self.upright.apply(stored, self.picture_f());
        let up = (up.0, self.rows.grown_of(up.1));
        let size = self.upright.size(self.grown_f());
        self.upright.inverse().apply(up, size)
    }

    /// The rows (or columns, by the dihedral) of the picture at `level` that `rect` of the grown
    /// picture at `level` is made from, and a pixel more each way for what is read between them.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "pixels of a level, far below 2^52"
    )]
    pub fn picture_rect(&self, rect: Rect, level: u32) -> Rect {
        let factor = f64::from(level.min(30)).exp2();
        let grown = self.grown_f();
        let corners = [
            self.upright
                .apply((rect.x0 as f64 * factor, rect.y0 as f64 * factor), grown),
            self.upright
                .apply((rect.x1 as f64 * factor, rect.y1 as f64 * factor), grown),
        ];
        let (left, right) = (
            corners[0].0.min(corners[1].0),
            corners[0].0.max(corners[1].0),
        );
        let (top, bottom) = (
            corners[0].1.min(corners[1].1),
            corners[0].1.max(corners[1].1),
        );
        let (top, bottom) = (self.rows.picture_of(top), self.rows.picture_of(bottom));
        let size = self.upright.size(self.picture_f());
        let back = [
            self.upright.inverse().apply((left, top), size),
            self.upright.inverse().apply((right, bottom), size),
        ];
        let low = (back[0].0.min(back[1].0), back[0].1.min(back[1].1));
        let high = (back[0].0.max(back[1].0), back[0].1.max(back[1].1));
        let whole = |value: f64| {
            if value.is_finite() {
                value as i64
            } else {
                0
            }
        };
        Rect {
            x0: whole((low.0 / factor).floor()) - 1,
            y0: whole((low.1 / factor).floor()) - 1,
            x1: whole((high.0 / factor).ceil()) + 1,
            y1: whole((high.1 / factor).ceil()) + 1,
        }
    }
}

/// The legs maps made last.
fn legs_kept() -> &'static Mutex<Vec<Arc<LegsMap>>> {
    static KEPT: OnceLock<Mutex<Vec<Arc<LegsMap>>>> = OnceLock::new();
    KEPT.get_or_init(Mutex::default)
}

/// The legs map of `look` (§6.7) over a picture of `picture` pixels as it is stored, that its
/// media puts upright by `upright`: none where its reshape layer is hidden, or grows nothing.
/// The layer's opacity and mask do not change it.
#[must_use]
pub fn legs(look: &Look, picture: (u32, u32), upright: Dihedral) -> Option<Arc<LegsMap>> {
    let reshape = shown_reshape(look)?;
    let band = reshape.band?;
    if reshape.grow() == 0 {
        return None;
    }
    let legs = reshape.legs;
    {
        let mut kept = legs_kept().lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = kept
            .iter()
            .position(|map| map.is_of(picture, upright, band, legs))
        {
            let map = kept.remove(at);
            kept.push(Arc::clone(&map));
            return Some(map);
        }
    }
    let height = upright.size(picture).1;
    let rows = clavilux_warp::reshape::legs::rows(band, legs, height);
    if rows.grow == 0 {
        return None;
    }
    let map = Arc::new(LegsMap {
        picture,
        upright,
        band,
        legs,
        rows,
    });
    let mut kept = legs_kept().lock().unwrap_or_else(PoisonError::into_inner);
    kept.push(Arc::clone(&map));
    if kept.len() > LEGS_KEPT {
        kept.remove(0);
    }
    Some(map)
}

/// The level pixels that `layers` read about each pixel at `level`, `units` level pixels to a
/// pixel of the reference frame, one after another.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a count of pixels, held to 65536"
)]
fn reach_of(layers: &[&Layer], level: u32, units: f32) -> u32 {
    let short = f64::from(units.max(0.0)) * REFERENCE;
    let scale = f64::from(level.min(30)).exp2().recip();
    let warp_reach = |known: Option<f64>| match known {
        Some(largest) if largest <= 0.0 => 0.0,
        Some(largest) => (largest * scale).ceil() + WARP_MARGIN,
        None => (UNKNOWN_WARP * short).ceil() + WARP_MARGIN,
    };
    let total: f64 = layers
        .iter()
        .map(|layer| match &layer.content {
            LayerContent::Grade | LayerContent::Pixel { .. } => 0.0,
            LayerContent::Adjust { grade } => {
                if grade.nodes.is_empty() {
                    0.0
                } else {
                    let stage = stage_of(grade, 0.0, &GradeOptions::default(), &NoLuts);
                    f64::from(pad_of(&[&stage], units))
                }
            }
            LayerContent::Smooth(settings) => f64::from(smooth::reach(settings, level)),
            LayerContent::Liquify { field, .. } => {
                warp_reach(cache::known_reach(&cache::field_key(field)))
            }
            LayerContent::Beauty(_) => (BEAUTY_READS * short).ceil(),
            LayerContent::Reshape(settings) => {
                warp_reach(cache::known_reach(&cache::reshape_key(settings)))
            }
        })
        .sum();
    total.clamp(0.0, 65536.0) as u32
}

/// The reach of `look`'s stack at `level`, in level pixels: the sum of what its layers below the
/// grade layer read about each pixel (the largest displacement of its warps, three standard
/// deviations and more of its smoothing, the neighbourhoods of its adjustment grades), `units`
/// level pixels to a pixel of the reference frame (`Framing::units`).
#[must_use]
pub fn reach(look: &Look, level: u32, units: f32) -> u32 {
    reach_of(&below(look), level, units)
}

/// Where the stack of a picture drawn is put together, at a level of its pyramid.
#[derive(Clone, Debug)]
pub struct Zone {
    /// The rectangle of the picture (its pixels at the level) that zone L is made over: what the
    /// part drawn is made of, grown by the reach of the stack, within the picture.
    pub rect: Rect,
    /// The rectangle of the grown picture (its pixels at the level) that is drawn:
    /// `placed.source`.
    pub source: [u32; 4],
    /// Whether the picture drawn is mirrored before it is turned: `placed.mirror`.
    pub mirror: bool,
    /// The legs map of the version, where its legs grow the picture.
    pub legs: Option<Arc<LegsMap>>,
    /// The picture.
    pub shape: Shape,
}

impl Zone {
    /// The zone of `source` (of the grown picture at `level`) of the version of `look` whose
    /// picture is `shape`: the rectangle of the picture that the legs map takes it from, grown
    /// by the reach of the stack (`units` level pixels to a pixel of the reference frame), within
    /// the picture at that level.
    #[must_use]
    pub fn of(
        look: &Look,
        shape: Shape,
        source: [u32; 4],
        mirror: bool,
        legs: Option<Arc<LegsMap>>,
        level: u32,
        units: f32,
    ) -> Zone {
        let wanted = Rect {
            x0: i64::from(source[0]),
            y0: i64::from(source[1]),
            x1: i64::from(source[2]),
            y1: i64::from(source[3]),
        };
        let from = legs
            .as_ref()
            .map_or(wanted, |legs| legs.picture_rect(wanted, level));
        let reach = i64::from(reach(look, level, units));
        let (width, height) = level_size(shape.picture, level);
        let (width, height) = (i64::from(width), i64::from(height));
        let x0 = (from.x0 - reach).clamp(0, width - 1);
        let y0 = (from.y0 - reach).clamp(0, height - 1);
        let rect = Rect {
            x0,
            y0,
            x1: (from.x1 + reach).clamp(x0 + 1, width),
            y1: (from.y1 + reach).clamp(y0 + 1, height),
        };
        Zone {
            rect,
            source,
            mirror,
            legs,
            shape,
        }
    }

    /// The pixels of the level that the background of zone L is read from: x0, y0, x1, y1.
    #[must_use]
    pub fn read(&self) -> [u32; 4] {
        let side = |value: i64| u32::try_from(value.max(0)).unwrap_or(u32::MAX);
        [
            side(self.rect.x0),
            side(self.rect.y0),
            side(self.rect.x1),
            side(self.rect.y1),
        ]
    }
}

/// Zone L put together and made the pictures of the scene (§6.1 step 4).
pub struct Stacked {
    /// The picture of the photo's layer: zone L over what is drawn, stretched by the legs, its
    /// alpha straight, mirrored as the photo's layer is.
    pub picture: NativePicture,
    /// The pictures of the pixel layers above the grade layer that are shown, from the bottom up.
    pub above: Vec<Above>,
    /// Whether a tile, a set or an analysis could not be read.
    pub missing: bool,
}

/// Zone L of the version of `parts` over `zone` at `level` (§6.2), its background `background`
/// (premultiplied, over `zone.rect`): put together, stretched by the legs map (§6.7), cut to
/// what is drawn; with the pictures of the layers above the grade layer (§6.5), and whether
/// something could not be read.
///
/// # Errors
/// An adjustment layer cannot be drawn (the card was lost), or a beauty or reshape layer cannot
/// be done.
pub fn compose(
    parts: &mut StackParts<'_>,
    background: Plane<[f32; 4]>,
    zone: &Zone,
    level: u32,
) -> Result<Stacked, Fault> {
    let look = parts.look;
    let below = below(look);
    let above = above_grade(look);
    let store = parts.store;
    let mut cache = parts.drawer.take_stack();
    let made = {
        let mut run = Run::new(store, &mut cache, zone.shape);
        composed(
            &mut run,
            parts,
            (below.as_slice(), above.as_slice()),
            background,
            zone,
            level,
        )
    };
    parts.drawer.put_stack(cache);
    made
}

/// What [`compose()`] makes, with what it reads with.
fn composed(
    run: &mut Run<'_>,
    parts: &mut StackParts<'_>,
    (below, above): (&[&Layer], &[&Layer]),
    background: Plane<[f32; 4]>,
    zone: &Zone,
    level: u32,
) -> Result<Stacked, Fault> {
    let place = Place {
        rect: zone.rect,
        level,
    };
    let c = compose::layers(run, parts, below, background, place)?;
    let picture = compose::finish(&c, zone, level);
    let above = above::planes(run, above, place)
        .into_iter()
        .map(|(plane, blend)| Above {
            picture: compose::finish(&plane, zone, level),
            blend,
        })
        .collect();
    Ok(Stacked {
        picture,
        above,
        missing: run.missing,
    })
}

/// What the picture of the version of `parts` is (its size as stored, how its media puts it
/// upright), read as the background of zone L is drawn at `level` (`u32::MAX`: any picture of it
/// that is kept, or the least that is made).
///
/// # Errors
/// There is no such photo, or its picture cannot be read (`-32002`).
pub fn shape_of(parts: &StackParts<'_>, level: u32) -> Result<Shape, Fault> {
    let (_, media) = photo_of(parts.project, parts.photo)?;
    let picture = parts.drawer.library().picture(&Wanted {
        media,
        raw: parts.look.raw.as_ref(),
        level,
        draft: false,
    })?;
    Ok(Shape {
        picture: picture.still.size(),
        upright: upright_of(media),
    })
}

/// The background of the version of `parts` over `rect` (picture pixels at `level`, within the
/// picture at that level), premultiplied linear Rec.2020: the picture that it starts from, its
/// camera raw developed and its lenses corrected, as the photo's layer draws it.
///
/// # Errors
/// There is no such photo, or its picture cannot be read (`-32002`).
pub fn background(
    parts: &mut StackParts<'_>,
    rect: Rect,
    level: u32,
) -> Result<Plane<[f32; 4]>, Fault> {
    let (_, media) = photo_of(parts.project, parts.photo)?;
    let look = parts.look;
    let picture = parts.drawer.library().picture(&Wanted {
        media,
        raw: look.raw.as_ref(),
        level,
        draft: false,
    })?;
    let still = picture.still;
    let held = level.clamp(still.finest(), still.coarsest());
    let correction = super::lens::correction(media, &still, look);
    let side = |value: i64| u32::try_from(value.max(0)).unwrap_or(u32::MAX);
    if held >= level {
        let source = [side(rect.x0), side(rect.y0), side(rect.x1), side(rect.y1)];
        let part = parts
            .drawer
            .picture_part(&still, held, source, false, correction.as_ref());
        return Ok(plane_of(&part));
    }
    // Coarser than the pyramid of the picture goes: the means of its coarsest level.
    let times = level - held;
    let source = [
        side(rect.x0 << times),
        side(rect.y0 << times),
        side(rect.x1 << times),
        side(rect.y1 << times),
    ];
    let part = parts
        .drawer
        .picture_part(&still, held, source, false, correction.as_ref());
    let mut plane = plane_of(&part);
    for _ in 0..times {
        plane = halved(&plane);
    }
    let made = Rect {
        x0: rect.x0,
        y0: rect.y0,
        x1: rect.x0 + i64::from(plane.width),
        y1: rect.y0 + i64::from(plane.height),
    };
    Ok(compose::cut(&plane, made, rect))
}

/// `plane` halved across and down, each sample the mean of the two by two that it covers (fewer
/// at its right and bottom edges), as the levels of a picture are made.
#[allow(
    clippy::cast_precision_loss,
    reason = "a count of four samples at most"
)]
fn halved(plane: &Plane<[f32; 4]>) -> Plane<[f32; 4]> {
    let (width, height) = (
        plane.width.div_ceil(2).max(1),
        plane.height.div_ceil(2).max(1),
    );
    let mut made = Plane::new(width, height, [0.0_f32; 4]);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0_f32; 4];
            let mut count = 0_u32;
            for row in 2 * y..(2 * y + 2).min(plane.height) {
                for column in 2 * x..(2 * x + 2).min(plane.width) {
                    let sample = plane.at(column, row);
                    for (total, value) in sum.iter_mut().zip(sample) {
                        *total += value;
                    }
                    count += 1;
                }
            }
            let count = count.max(1) as f32;
            *made.at_mut(x, y) = sum.map(|total| total / count);
        }
    }
    made
}

/// How many level pixels at `level` of the picture of `shape` make a pixel of the reference
/// frame.
#[allow(clippy::cast_possible_truncation, reason = "a ratio of sizes")]
fn units_of(shape: Shape, level: u32) -> f32 {
    let short = f64::from(shape.picture.0.min(shape.picture.1).max(1));
    (short / REFERENCE / f64::from(level.min(30)).exp2()) as f32
}

/// The zone-L composite of the background and `look.layers[..until]` (the grade layer excluded;
/// a visible layer each as §6.2 says) over `rect` (picture pixels at `level`), premultiplied linear
/// Rec.2020, not stretched by the legs: what retouching samples, what AI reads. What cannot be
/// read of the layers is left out, as a draw leaves it out. Where `rect` reaches beyond the
/// picture, the pixels of its edge are repeated.
///
/// # Errors
/// There is no such photo, its picture cannot be read, or an adjustment layer cannot be drawn.
pub fn composite_until(
    parts: &mut StackParts<'_>,
    until: usize,
    rect: Rect,
    level: u32,
) -> Result<Plane<[f32; 4]>, Fault> {
    composited(parts, until, rect, level).map(|(composite, _)| composite)
}

/// As [`composite_until`], where all of the layers can be read: what flatten writes, which takes
/// them away. It reads as far about `rect` as the fields of its warps displace, so that a part of
/// the picture is that part of the whole.
///
/// # Errors
/// As [`composite_until`]; or a tile, a set or an analysis of the layers, or a mask of such an
/// analysis, cannot be read (`missing_pixels`).
pub fn composite_complete(
    parts: &mut StackParts<'_>,
    until: usize,
    rect: Rect,
    level: u32,
) -> Result<Plane<[f32; 4]>, Fault> {
    let layers = shown_until(parts.look, until);
    look_again(parts, &layers)?;
    // The warps alone are done to one pixel first, which reads their fields and remembers how far
    // each reaches: that may be forgotten by now, or be what a drawer that lacked a tile found.
    let warps: Vec<&Layer> = layers
        .iter()
        .copied()
        .filter(|layer| layer.content.is_warp())
        .collect();
    let pixel = Plane::new(1, 1, [0.0_f32; 4]);
    applied(parts, pixel, &warps, Rect::of_size(1, 1), level)?;
    composited(parts, until, rect, level).and_then(complete)
}

/// Look again at what `layers`, about to be put together whole, are read from: the drawer lets go
/// of what it keeps as not read, which may be there by now; and the masks of their analyses are
/// looked for, which a draw does without and does not tell of.
///
/// # Errors
/// An analysis that one of `layers` names, or a mask of it that the layer is done by, cannot be
/// read (`missing_pixels`).
fn look_again(parts: &mut StackParts<'_>, layers: &[&Layer]) -> Result<(), Fault> {
    let mut kept = parts.drawer.take_stack();
    kept.forget_lost();
    parts.drawer.put_stack(kept);
    let key = crate::photo::store::analysis_key(parts.project, parts.photo);
    for layer in layers {
        let Some(hash) = layer.content.analysis() else {
            continue;
        };
        let analysis = beauty::analysis_of(parts.store, hash)
            .ok_or_else(|| unread_of(layer, "analysis", hash))?;
        // One of another picture than the version's now is not drawn from.
        if key.as_deref() != Some(analysis.key.as_str()) {
            continue;
        }
        let masks = match &layer.content {
            LayerContent::Beauty(settings) => beauty::masks(&analysis, settings),
            LayerContent::Reshape(settings) => reshape::masks(&analysis, settings),
            _ => Vec::new(),
        };
        let gone = masks
            .into_iter()
            .find(|mask| !cache::readable(parts.store, mask));
        if let Some(mask) = gone {
            return Err(unread_of(layer, "mask of the analysis", mask));
        }
    }
    Ok(())
}

/// The fault of layers that cannot be read whole (`missing_pixels`).
fn unread() -> Fault {
    Fault::new(
        rpc::CANNOT_READ,
        "some of the layers cannot be read whole, and what cannot be read would be lost",
    )
    .with_data(json!({"reason": "missing_pixels"}))
}

/// The fault of `layer`, whose `what` that `hash` names cannot be read (`missing_pixels`): it
/// says which and is logged, since a draw may do without and say nothing of it.
fn unread_of(layer: &Layer, what: &str, hash: &Hash) -> Fault {
    crate::log::log(
        "pixels_missing",
        &json!({"hash": hash.0, "what": what, "layer": layer.id}),
    );
    Fault::new(
        rpc::CANNOT_READ,
        format!(
            "the {what} of layer {} cannot be read ({}), and what the layer does would be lost",
            layer.id, hash.0
        ),
    )
    .with_data(json!({"reason": "missing_pixels", "hash": hash.0, "layer": layer.id, "what": what}))
}

/// `made`, put together of layers, where nothing of them was `missing`.
///
/// # Errors
/// Something was (`missing_pixels`).
fn complete((made, missing): (Plane<[f32; 4]>, Option<Fault>)) -> Result<Plane<[f32; 4]>, Fault> {
    if let Some(problem) = missing {
        return Err(problem);
    }
    Ok(made)
}

/// The layers of `look.layers[..until]` that are put together: those shown, but the grade layer.
fn shown_until(look: &Look, until: usize) -> Vec<&Layer> {
    look.layers
        .iter()
        .take(until)
        .filter(|layer| layer.visible && !matches!(layer.content, LayerContent::Grade))
        .collect()
}

/// What [`composite_until`] makes, and whether a tile, a set or an analysis could not be read.
///
/// # Errors
/// As [`composite_until`].
fn composited(
    parts: &mut StackParts<'_>,
    until: usize,
    rect: Rect,
    level: u32,
) -> Result<(Plane<[f32; 4]>, Option<Fault>), Fault> {
    let layers = shown_until(parts.look, until);
    let shape = shape_of(parts, level)?;
    let reach = i64::from(reach_of(&layers, level, units_of(shape, level)));
    let (width, height) = level_size(shape.picture, level);
    let (width, height) = (i64::from(width), i64::from(height));
    let x0 = (rect.x0 - reach).clamp(0, width - 1);
    let y0 = (rect.y0 - reach).clamp(0, height - 1);
    let made = Rect {
        x0,
        y0,
        x1: (rect.x1 + reach).clamp(x0 + 1, width),
        y1: (rect.y1 + reach).clamp(y0 + 1, height),
    };
    let base = background(parts, made, level)?;
    let store = parts.store;
    let mut cache = parts.drawer.take_stack();
    let (composite, missing) = {
        let mut run = Run::new(store, &mut cache, shape);
        let place = Place { rect: made, level };
        let composite = compose::layers(&mut run, parts, &layers, base, place);
        (composite, run.problem)
    };
    parts.drawer.put_stack(cache);
    Ok((compose::cut(&composite?, made, rect), missing))
}

/// `layers` done in order over `base` (§6.2: a pixel layer composited over it by its blend, mask
/// and opacity; an adjust, smooth or beauty layer done to it; a warp warping it), over `rect`
/// (picture pixels at `level`, `base` of its size), whether or not they are shown: what retouching
/// samples of one layer. What cannot be read of them is left out, as a draw leaves it out. A warp
/// or a neighbourhood reads `base` alone, its edge repeated.
///
/// # Errors
/// There is no such photo, its picture cannot be read, or an adjustment layer cannot be drawn.
pub fn apply_layers(
    parts: &mut StackParts<'_>,
    base: Plane<[f32; 4]>,
    layers: &[&Layer],
    rect: Rect,
    level: u32,
) -> Result<Plane<[f32; 4]>, Fault> {
    applied(parts, base, layers, rect, level).map(|(done, _)| done)
}

/// As [`apply_layers`], where all of the layers can be read: what merge down writes into the lower
/// layer, the upper taken away.
///
/// # Errors
/// As [`apply_layers`]; or a tile, a set or an analysis of the layers, or of those that a beauty
/// layer reads below it, or a mask of an analysis of `layers` cannot be read (`missing_pixels`).
pub fn apply_complete(
    parts: &mut StackParts<'_>,
    base: Plane<[f32; 4]>,
    layers: &[&Layer],
    rect: Rect,
    level: u32,
) -> Result<Plane<[f32; 4]>, Fault> {
    look_again(parts, layers)?;
    applied(parts, base, layers, rect, level).and_then(complete)
}

struct Pair<'a, 'b> {
    parts: &'a mut StackParts<'b>,
    lower: &'a Layer,
}

impl Doing for Pair<'_, '_> {
    fn adjust(
        &mut self,
        layer: &str,
        grade: &Grade,
        c: &Plane<[f32; 4]>,
        place: Place,
        shape: Shape,
    ) -> Result<Option<Plane<[f32; 4]>>, Fault> {
        self.parts.adjust(layer, grade, c, place, shape)
    }

    fn beauty(
        &mut self,
        settings: &Beauty,
        c: &mut Plane<[f32; 4]>,
        place: Place,
        missing: &mut bool,
    ) -> Result<bool, Fault> {
        beauty::apply(
            self.parts,
            settings,
            c,
            place.rect,
            place.level,
            missing,
            Some(self.lower),
        )
    }

    fn reshape(&mut self, settings: &Reshape) -> Result<Option<Arc<reshape::ReshapeField>>, Fault> {
        self.parts.reshape(settings)
    }

    fn picture_key(&mut self) -> Option<String> {
        self.parts.picture_key()
    }
}

/// Apply the upper layer to this lower layer alone, even for face processing
/// that requests another rectangle or sampling level.
pub(super) fn merge_complete(
    parts: &mut StackParts<'_>,
    lower: &Layer,
    upper: &Layer,
    base: Plane<[f32; 4]>,
    rect: Rect,
) -> Result<Plane<[f32; 4]>, Fault> {
    look_again(parts, &[upper])?;
    let shape = shape_of(parts, 0)?;
    let store = parts.store;
    let mut cache = parts.drawer.take_stack();
    let (done, problem) = {
        let mut run = Run::new(store, &mut cache, shape);
        let mut pair = Pair { parts, lower };
        let done = compose::layers(
            &mut run,
            &mut pair,
            &[upper],
            base,
            Place { rect, level: 0 },
        );
        (done, run.problem)
    };
    parts.drawer.put_stack(cache);
    complete((done?, problem))
}

/// What [`apply_layers`] makes, and whether a tile, a set or an analysis could not be read.
///
/// # Errors
/// As [`apply_layers`].
fn applied(
    parts: &mut StackParts<'_>,
    base: Plane<[f32; 4]>,
    layers: &[&Layer],
    rect: Rect,
    level: u32,
) -> Result<(Plane<[f32; 4]>, Option<Fault>), Fault> {
    let shape = shape_of(parts, level)?;
    let store = parts.store;
    let mut cache = parts.drawer.take_stack();
    let (done, missing) = {
        let mut run = Run::new(store, &mut cache, shape);
        let done = compose::layers(&mut run, parts, layers, base, Place { rect, level });
        (done, run.problem)
    };
    parts.drawer.put_stack(cache);
    Ok((done?, missing))
}
