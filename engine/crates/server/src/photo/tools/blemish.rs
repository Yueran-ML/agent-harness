//! The blemish tool of the Photo page (photo spec §7.7, §13.5 item 6): the spots that the beauty
//! layer heals, added and taken away by hand.
//!
//! - A click adds a spot of the tool's `size` (its diameter, picture pixels; 20 unless set) where
//!   it is.
//! - Alt and a click takes away the spot nearest it (within twice that spot's radius, or the
//!   tool's own, whichever is larger) and keeps it among the layer's `rejected`, which a search for
//!   blemishes does not bring back.
//!
//! Each click is one step: a `set_layer` of the beauty layer's content, or, where the version has
//! no beauty layer, an `add_layer` of one that heals the spot and does nothing else, of no
//! analysis, which the engine fills in (§13.2.5), named as the binding asked (`name`). A locked
//! beauty layer refuses the click (`layer_locked`).
//!
//! The beauty layer lies below the warps of the stack (reshape and liquify layers), which move
//! what it heals with the picture; so a click is taken back through every warp layer shown above
//! it and below the grade layer, top down (`u = x + k(x)·D(x)`, k the layer's opacity times its
//! mask), to the place of the picture that the layer heals, and the spots and the spots taken away
//! are drawn as rings where the warps show them (a few steps of `x = s − k(x)·D(x)`), the
//! rejected ones crossed. The tool draws its own cursor: a ring of its size.

use std::sync::Arc;

use clavilux_model::beauty::{Beauty, Blemishes, Spot, Style};
use clavilux_model::layers::{grade_index, Hash, Layer, LayerContent};
use clavilux_model::{Look, Project};
use clavilux_pixels::{read_field, read_r8, Digest, Rect, Store, TileSet};
use clavilux_view::{Button, Cursor, PointerKind};
use clavilux_warp::Field;
use serde_json::{json, Value};

use super::{
    Action, Changed, Commit, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec,
};
use crate::photo::jobs::EngineParts;
use crate::photo::stack::reshape::ReshapeField;
use crate::photo::stack::StackParts;

/// The size of a spot that a click adds (its diameter, picture pixels), unless one is set.
pub const SIZE: f64 = 20.0;

/// The least and the most size that the tool takes.
const SIZES: (f64, f64) = (1.0, 1000.0);

/// How far from a spot an Alt-click takes it away, in its radii (or the tool's own radius,
/// where that is further).
const TAKEN_WITHIN: f64 = 2.0;

/// How many steps a point below a warp is followed up to where the warp shows it.
const STEPS: usize = 8;

/// The most spots that a beauty layer heals, and the most that it keeps as taken away (the
/// model's bound).
const MOST_SPOTS: usize = 10_000;

/// How far the arms of the cross over a spot taken away reach, in its radii.
const CROSS: f64 = 0.7;

/// The blemish tool `spec` asks for, on the photo of `context`.
///
/// # Errors
/// Its options are not the tool's (`options`).
pub fn make(spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    let mut tool = Blemish {
        size: SIZE,
        name: spec.name.clone(),
        hover: None,
        warps: Warps::default(),
    };
    tool.set(&spec.options)?;
    tool.warps = Warps::of(context);
    Ok(Box::new(tool))
}

/// The blemish tool, bound.
struct Blemish {
    /// The diameter of a spot added, picture pixels.
    size: f64,
    /// The name of a beauty layer that it makes, in the page's language.
    name: Option<String>,
    /// Where the pointer is, picture pixels: where its ring is drawn.
    hover: Option<[f64; 2]>,
    /// The warps above the beauty layer, as they were read last.
    warps: Warps,
}

impl Blemish {
    /// `options` taken: only those given change.
    ///
    /// # Errors
    /// The size is not a number of pixels more than 0 (`options`).
    fn set(&mut self, options: &Value) -> Result<(), ToolRefusal> {
        let Some(size) = options.get("size") else {
            return Ok(());
        };
        let Some(size) = size.as_f64().filter(|size| size.is_finite() && *size > 0.0) else {
            return Err(refusal(
                "options",
                "the size of the blemish tool is a number of pixels more than 0",
            ));
        };
        self.size = size.clamp(SIZES.0, SIZES.1);
        Ok(())
    }

    /// A click at `at` (picture pixels at the place of the beauty layer), Alt held or not.
    ///
    /// # Errors
    /// The beauty layer is locked (`layer_locked`).
    fn click(
        &self,
        context: &ToolContext<'_>,
        at: [f64; 2],
        alt: bool,
    ) -> Result<Changed, ToolRefusal> {
        let Some(after) = clicked(
            beauty_of(context.look).map(|(_, beauty)| beauty),
            at,
            self.size / 2.0,
            alt,
        ) else {
            return Ok(Changed::Nothing);
        };
        self.replace(context, after)
    }

    fn replace(&self, context: &ToolContext<'_>, after: Beauty) -> Result<Changed, ToolRefusal> {
        let found = beauty_of(context.look);
        if found.is_some_and(|(layer, _)| !layer.visible) {
            return Err(refusal(
                "layer_hidden",
                "show the beauty layer before editing it",
            ));
        }
        if found.is_some_and(|(layer, _)| layer.locked) {
            return Err(refusal("layer_locked", "the beauty layer is locked"));
        }
        let op = changed_op(
            context.photo,
            found.map(|(layer, _)| layer.id.as_str()),
            after,
            self.name.as_deref(),
        )?;
        let read = found.map(|(layer, beauty)| (layer.id.clone(), beauty.clone()));
        let photo = context.photo.to_owned();
        Ok(Changed::Commit(Commit {
            finish: Box::new(move |_: &EngineParts| Ok(vec![op])),
            check: Box::new(move |project: &Project| beauty_now(project, &photo) == read),
            staged: Vec::new(),
        }))
    }
}

impl Tool for Blemish {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        match event.kind {
            PointerKind::Leave => {
                self.hover = None;
                Ok(Changed::Marks)
            }
            PointerKind::Move => {
                self.hover = Some(event.at);
                // The rings follow the warps as they are now, where they changed since the
                // click before (a slider of the reshape layer, an undo).
                self.warps.refresh(context);
                Ok(Changed::Marks)
            }
            PointerKind::Down if event.button == Some(Button::Left) => {
                let (width, height) = context.framing.output;
                if !(0.0..f64::from(width)).contains(&event.output[0])
                    || !(0.0..f64::from(height)).contains(&event.output[1])
                {
                    return Ok(Changed::Nothing);
                }
                self.hover = Some(event.at);
                self.warps.refresh(context);
                let at = self.warps.beneath(context.store, event.at);
                self.click(context, at, event.alt)
            }
            _ => Ok(Changed::Nothing),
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
        if action == Action::Reset {
            if let Some((_, beauty)) = beauty_of(context.look) {
                if !beauty.rejected.is_empty() {
                    let mut after = beauty.clone();
                    after.rejected.clear();
                    return self.replace(context, after);
                }
            }
        }
        Ok(Changed::Nothing)
    }

    fn marks(&self, context: &ToolContext<'_>) -> ToolMarks {
        let mut marks = ToolMarks::default();
        if let Some((_, beauty)) = beauty_of(context.look) {
            for spot in &beauty.spots {
                let centre = self.warps.above(context.store, [spot.x, spot.y]);
                marks.rings.push((centre, spot.radius));
            }
            for spot in &beauty.rejected {
                let centre = self.warps.above(context.store, [spot.x, spot.y]);
                marks.rings.push((centre, spot.radius));
                marks.lines.extend(cross(centre, spot.radius));
            }
        }
        if let Some(at) = self.hover {
            marks.rings.push((at, self.size / 2.0));
        }
        marks
    }

    fn cursor(&self) -> Cursor {
        Cursor::None
    }
}

/// The beauty layer of `look` and its settings.
fn beauty_of(look: &Look) -> Option<(&Layer, &Beauty)> {
    look.layers.iter().find_map(|layer| {
        if let LayerContent::Beauty(beauty) = &layer.content {
            Some((layer, &**beauty))
        } else {
            None
        }
    })
}

/// The beauty layer of the current version of photo `photo` of `project`, its id and its
/// settings: what a click's commit checks is as the click found it.
fn beauty_now(project: &Project, photo: &str) -> Option<(String, Beauty)> {
    let found = project.photos.iter().find(|found| found.id == photo)?;
    let (layer, beauty) = beauty_of(found.current()?)?;
    Some((layer.id.clone(), beauty.clone()))
}

/// The beauty layer's settings after a click at `at` of a spot of `radius`: with a spot added
/// there (to a layer that heals that spot alone where there is none); or, Alt held, with the spot
/// nearest it taken away and kept as rejected. None where the click changes nothing.
#[must_use]
fn clicked(before: Option<&Beauty>, at: [f64; 2], radius: f64, alt: bool) -> Option<Beauty> {
    if alt {
        let beauty = before?;
        let nearest = nearest(&beauty.spots, at, radius)?;
        let mut after = beauty.clone();
        let spot = after.spots.remove(nearest);
        if after.rejected.len() < MOST_SPOTS {
            after.rejected.push(spot);
        }
        return Some(after);
    }
    let mut after = before.cloned().unwrap_or_else(plain);
    if after.spots.len() >= MOST_SPOTS {
        return None;
    }
    if let Some(index) = nearest(&after.rejected, at, radius) {
        after.spots.push(after.rejected.remove(index));
        return Some(after);
    }
    after.spots.push(Spot {
        x: at[0],
        y: at[1],
        radius,
    });
    Some(after)
}

/// The place among `spots` of the one nearest `at`, where it lies within twice its radius of it
/// (or `radius`, where that is further).
fn nearest(spots: &[Spot], at: [f64; 2], radius: f64) -> Option<usize> {
    spots
        .iter()
        .enumerate()
        .map(|(index, spot)| (index, (spot.x - at[0]).hypot(spot.y - at[1]), spot.radius))
        .filter(|&(_, distance, own)| distance <= (TAKEN_WITHIN * own).max(radius))
        .min_by(|first, second| first.1.total_cmp(&second.1))
        .map(|(index, _, _)| index)
}

/// A beauty layer that heals spots alone: every item 0, its blemishes off (a search for them is
/// the job's), of no style and no analysis.
fn plain() -> Beauty {
    Beauty {
        style: None,
        strength: 1.0,
        blemishes: Blemishes::Off,
        ..Beauty::styled(Style::Natural, 0.0)
    }
}

/// The operation of a click: `set_layer` of the content of beauty layer `layer` of the current
/// version of `photo`, or `add_layer` of a new one (its id made by the engine, at the bottom of
/// the stack, §3.11), named `name` where one is given.
///
/// # Errors
/// The content cannot be written as JSON (`options`).
fn changed_op(
    photo: &str,
    layer: Option<&str>,
    beauty: Beauty,
    name: Option<&str>,
) -> Result<Value, ToolRefusal> {
    let content = serde_json::to_value(LayerContent::Beauty(Box::new(beauty)))
        .map_err(|error| refusal("options", error.to_string()))?;
    Ok(if let Some(id) = layer {
        json!({"op": "set_layer", "photo": photo, "layer": id, "content": content})
    } else {
        let mut layer = json!({"id": "", "content": content});
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            layer["name"] = json!(name);
        }
        json!({"op": "add_layer", "photo": photo, "layer": layer})
    })
}

/// The two lines that cross a spot taken away, about `centre`.
fn cross([x, y]: [f64; 2], radius: f64) -> [Vec<[f64; 2]>; 2] {
    let arm = CROSS * radius;
    [
        vec![[x - arm, y - arm], [x + arm, y + arm]],
        vec![[x - arm, y + arm], [x + arm, y - arm]],
    ]
}

/// A refusal of `reason`.
fn refusal(reason: &'static str, message: impl Into<String>) -> ToolRefusal {
    ToolRefusal {
        reason,
        message: message.into(),
    }
}

/// The warp layers shown above the beauty layer (above the background, where there is none) and
/// below the grade layer, top down, as a click is taken through them.
#[derive(Default)]
pub(super) struct Warps {
    /// The layers that they were read from, as they were.
    read: Vec<Layer>,
    warps: Vec<Warp>,
}

/// A warp layer: its displacement, scaled by its opacity and its mask.
struct Warp {
    displacement: Displacement,
    opacity: f64,
    /// Its mask (`r8`, cell 1), where it has one that is enabled.
    mask: Option<Arc<TileSet>>,
}

/// What a warp layer displaces by.
enum Displacement {
    /// The field of a liquify layer.
    Liquify(Field),
    /// The field of a reshape layer.
    Reshape(Arc<ReshapeField>),
}

impl Displacement {
    /// The displacement at picture point `at`.
    fn at(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        match self {
            Displacement::Liquify(field) => field.at(x, y),
            Displacement::Reshape(made) => made.field.at(x, y),
        }
    }
}

impl Warps {
    /// The warps of the look of `context`, read now.
    fn of(context: &mut ToolContext<'_>) -> Warps {
        let look: &Look = context.look;
        let store: &Store = context.store;
        let read = warps_above(look);
        let mut warps = Vec::new();
        for layer in &read {
            let displacement = match &layer.content {
                LayerContent::Liquify { field, .. } => {
                    liquify(store, field).map(Displacement::Liquify)
                }
                LayerContent::Reshape(reshape) => {
                    let mut parts = StackParts::of(context);
                    crate::photo::stack::reshape::field(&mut parts, reshape)
                        .ok()
                        .flatten()
                        .map(Displacement::Reshape)
                }
                _ => None,
            };
            let Some(displacement) = displacement else {
                continue;
            };
            let mask = layer
                .mask
                .as_ref()
                .filter(|mask| mask.enabled)
                .and_then(|mask| set_of(store, &mask.pixels));
            warps.push(Warp {
                displacement,
                opacity: layer.opacity,
                mask,
            });
        }
        Warps { read, warps }
    }

    /// Read again where the warp layers of the look of `context` changed.
    pub(super) fn refresh(&mut self, context: &mut ToolContext<'_>) {
        if warps_above(context.look) != self.read {
            *self = Warps::of(context);
        }
    }

    /// The point of the picture below every warp that point `at` (seen) shows.
    pub(super) fn beneath(&self, store: &Store, at: [f64; 2]) -> [f64; 2] {
        self.warps.iter().fold(at, |at, warp| warp.taken(store, at))
    }

    /// Where point `at` of the picture below every warp is seen.
    pub(super) fn above(&self, store: &Store, at: [f64; 2]) -> [f64; 2] {
        self.warps
            .iter()
            .rev()
            .fold(at, |at, warp| warp.shown(store, at))
    }
}

impl Warp {
    /// How much of its displacement it moves by at `at`: its opacity times its mask there.
    fn k(&self, store: &Store, at: [f64; 2]) -> f64 {
        self.opacity
            * self
                .mask
                .as_ref()
                .map_or(1.0, |mask| mask_at(store, mask, at))
    }

    /// The point below it that `at` shows: `u = x + k(x)·D(x)`.
    fn taken(&self, store: &Store, at: [f64; 2]) -> [f64; 2] {
        let k = self.k(store, at);
        let displacement = self.displacement.at(at);
        [at[0] + k * displacement[0], at[1] + k * displacement[1]]
    }

    /// The point that shows point `at` below it: x with `x + k(x)·D(x) = at`, by a few steps of
    /// `x = at − k(x)·D(x)` from `at`.
    fn shown(&self, store: &Store, at: [f64; 2]) -> [f64; 2] {
        let mut x = at;
        for _ in 0..STEPS {
            let k = self.k(store, x);
            let displacement = self.displacement.at(x);
            x = [at[0] - k * displacement[0], at[1] - k * displacement[1]];
        }
        x
    }
}

/// The warp layers shown of `look` above its beauty layer (all, where it has none) and below its
/// grade layer, top down.
fn warps_above(look: &Look) -> Vec<Layer> {
    let Some(grade) = grade_index(&look.layers) else {
        return Vec::new();
    };
    let start = look
        .layers
        .iter()
        .position(|layer| matches!(layer.content, LayerContent::Beauty(_)))
        .map_or(0, |at| at + 1);
    look.layers
        .get(start..grade)
        .unwrap_or_default()
        .iter()
        .rev()
        .filter(|layer| {
            layer.visible
                && matches!(
                    layer.content,
                    LayerContent::Liquify { .. } | LayerContent::Reshape(_)
                )
        })
        .cloned()
        .collect()
}

/// The set named by `hash`, where it can be read.
fn set_of(store: &Store, hash: &Hash) -> Option<Arc<TileSet>> {
    store.set(&Digest::parse(&hash.0)?).ok()
}

/// The field of a liquify layer, whole, where it can be read.
fn liquify(store: &Store, field: &Hash) -> Option<Field> {
    let set = set_of(store, field)?;
    let data = read_field(store, &set, Rect::of_size(set.width, set.height)).ok()?;
    Some(Field {
        cell: f32::from(u16::try_from(set.cell).ok()?),
        data,
    })
}

/// The value (0 to 1) of mask `set` (`r8`, cell 1: sample (i, j) at picture (i + ½, j + ½)) at
/// picture point `at`, bilinear; 1 where it cannot be read.
#[allow(
    clippy::cast_possible_truncation,
    clippy::similar_names,
    reason = "a pixel of the picture, floored, and its two axes"
)]
fn mask_at(store: &Store, set: &TileSet, [x, y]: [f64; 2]) -> f64 {
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (left, top) = (fx.floor(), fy.floor());
    let (column, row) = (left as i64, top as i64);
    let Ok(plane) = read_r8(store, set, Rect::new(column, row, column + 2, row + 2), 0) else {
        return 1.0;
    };
    if plane.width < 2 || plane.height < 2 {
        return 1.0;
    }
    let (tx, ty) = (fx - left, fy - top);
    let value = |column: u32, row: u32| f64::from(plane.at(column, row)) / 255.0;
    let upper = value(0, 0) + (value(1, 0) - value(0, 0)) * tx;
    let lower = value(0, 1) + (value(1, 1) - value(0, 1)) * tx;
    upper + (lower - upper) * ty
}

#[cfg(test)]
mod tests {
    use clavilux_model::beauty::Reshape;
    use clavilux_pixels::Plane;

    use super::*;

    fn spot(x: f64, y: f64, radius: f64) -> Spot {
        Spot { x, y, radius }
    }

    #[test]
    fn a_click_adds_a_spot_of_the_size_to_a_layer_made_for_it() {
        let after = clicked(None, [40.0, 60.0], 10.0, false).unwrap();
        assert_eq!(after.spots, vec![spot(40.0, 60.0, 10.0)]);
        assert_eq!(after.analysis, None);
        assert_eq!(after.blemishes, Blemishes::Off);
        after.check().unwrap();
        let again = clicked(Some(&after), [90.0, 60.0], 5.0, false).unwrap();
        assert_eq!(
            again.spots,
            vec![spot(40.0, 60.0, 10.0), spot(90.0, 60.0, 5.0)]
        );
    }

    #[test]
    fn an_alt_click_takes_the_nearest_spot_away_and_rejects_it() {
        let before = Beauty {
            spots: vec![spot(40.0, 60.0, 6.0), spot(70.0, 60.0, 6.0)],
            ..plain()
        };
        let after = clicked(Some(&before), [66.0, 62.0], 10.0, true).unwrap();
        assert_eq!(after.spots, vec![spot(40.0, 60.0, 6.0)]);
        assert_eq!(after.rejected, vec![spot(70.0, 60.0, 6.0)]);
    }

    #[test]
    fn an_alt_click_far_from_every_spot_changes_nothing() {
        let before = Beauty {
            spots: vec![spot(40.0, 60.0, 6.0)],
            ..plain()
        };
        assert_eq!(clicked(Some(&before), [140.0, 60.0], 10.0, true), None);
        assert_eq!(clicked(None, [140.0, 60.0], 10.0, true), None);
    }

    #[test]
    fn a_click_is_one_set_layer_or_one_add_layer() {
        let made = changed_op("p1", None, plain(), Some("Beauty")).unwrap();
        assert_eq!(made["op"], "add_layer");
        assert_eq!(made["layer"]["id"], "");
        assert_eq!(made["layer"]["name"], "Beauty");
        assert_eq!(made["layer"]["content"]["kind"], "beauty");
        let set = changed_op("p1", Some("y7"), plain(), Some("Beauty")).unwrap();
        assert_eq!(set["op"], "set_layer");
        assert_eq!(set["layer"], "y7");
        assert_eq!(set["content"]["kind"], "beauty");
    }

    #[test]
    fn a_point_seen_above_a_warp_is_taken_back_to_where_it_is_below() {
        let store = Store::in_memory();
        let mut data = Plane::new(26, 26, [0.0_f32, 0.0]);
        for (index, value) in data.data.iter_mut().enumerate() {
            let column = f32::from(u16::try_from(index % 26).unwrap());
            *value = [2.0 + 0.05 * column, -1.5];
        }
        let warp = Warp {
            displacement: Displacement::Liquify(Field { cell: 4.0, data }),
            opacity: 0.8,
            mask: None,
        };
        let warps = Warps {
            read: Vec::new(),
            warps: vec![warp],
        };
        let below = [41.0, 37.0];
        let seen = warps.above(&store, below);
        let back = warps.beneath(&store, seen);
        assert!((back[0] - below[0]).abs() < 1e-3 && (back[1] - below[1]).abs() < 1e-3);
        assert!((seen[0] - below[0]).abs() > 1.0);
    }

    #[test]
    fn the_warps_above_the_beauty_layer_are_listed_top_down() {
        let mut look = Look::new("v1");
        let layer = |id: &str, content: LayerContent| Layer {
            id: id.into(),
            name: String::new(),
            content,
            opacity: 1.0,
            blend: clavilux_model::grade::Composite::Normal,
            visible: true,
            locked: false,
            mask: None,
        };
        let field = Hash("1".repeat(64));
        look.layers = vec![
            layer(
                "y1",
                LayerContent::Liquify {
                    field: field.clone(),
                    freeze: None,
                },
            ),
            layer("y2", LayerContent::Beauty(Box::new(plain()))),
            layer(
                "y3",
                LayerContent::Reshape(Box::new(Reshape::styled(Style::Natural, 1.0))),
            ),
            layer(
                "y4",
                LayerContent::Liquify {
                    field,
                    freeze: None,
                },
            ),
            layer("grade", LayerContent::Grade),
        ];
        let ids: Vec<String> = warps_above(&look)
            .into_iter()
            .map(|layer| layer.id)
            .collect();
        assert_eq!(ids, ["y4", "y3"]);
    }
}
