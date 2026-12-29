//! Where a pointer of the view is on the photo, as a bound tool takes it (spec §7.4), and where a
//! point of the picture is drawn on the view, for the marks.
//!
//! A pointer's `picture` is in grid space: the photo's output pixels times `shown_scale` (1
//! unless the photo is longer than 16384 pixels). From there:
//!
//! 1. grid → output: divided by `shown_scale` (`ToolEvent::output`);
//! 2. output → the grown picture: the framing of the look drawn undone
//!    (`Framing::stored_of_output`: straightening, crop, turns and flips, the media's turn);
//! 3. the grown picture → the picture: the legs map undone, where there is one
//!    (`LegsMap::picture_of_grown`) (`ToolEvent::at`);
//! 4. through every warp layer above the target and below the grade layer, top down, each
//!    `u = x + k(x)·D(x)` with `k` its opacity times its mask (`ToolEvent::at_target`): what
//!    lies under the pointer as the picture is drawn lies there on the target's place in the
//!    stack;
//! 5. through the inverse of a target pixel layer's transform (`ToolEvent::on_layer`).
//!
//! Liquify fields are read from the pixel store. Reshape uses the field already prepared by
//! drawing, binding the tool or starting the stroke, through `stack::reshape::field`. Moving a
//! pointer neither reads an analysis nor constructs a field.

use clavilux_model::layers::{self, Hash, Layer, LayerContent};
use clavilux_model::Look;
use clavilux_pixels::{read_field, read_r8, Digest, Rect, Store};
use clavilux_view::{Pointer, PointerKind};
use clavilux_warp::Field;

use super::{ToolContext, ToolEvent};
use crate::photo::geometry::{self, Framing};
use crate::photo::stack::{self, LegsMap};

/// What the mapping reads: the look drawn, how it is framed (over the grown picture), its legs
/// map and the pixel store that its warps' fields are read from.
#[derive(Clone, Copy)]
pub struct Mapping<'a> {
    pub look: &'a Look,
    pub framing: &'a Framing,
    pub legs: Option<&'a LegsMap>,
    pub store: &'a Store,
    /// The visible reshape's field, prepared through the drawing cache.
    pub reshape: Option<&'a Field>,
}

impl<'a> Mapping<'a> {
    /// The mapping of the look that `context` draws.
    #[must_use]
    pub fn of(context: &'a ToolContext<'_>) -> Mapping<'a> {
        Mapping {
            look: context.look,
            framing: context.framing,
            legs: context.legs,
            store: context.store,
            reshape: stack::below(context.look).into_iter().find_map(|layer| {
                let LayerContent::Reshape(settings) = &layer.content else {
                    return None;
                };
                context
                    .drawer
                    .reshape
                    .as_ref()?
                    .field(context.project, context.photo, settings)
            }),
        }
    }

    /// How many pixels of the grid a pixel of the photo is: 1, unless the photo is longer than
    /// 16384 pixels.
    #[must_use]
    pub fn shown_scale(&self) -> f64 {
        geometry::shown_scale(self.framing.output)
    }

    /// The point of the picture that `output` (output pixels) shows.
    #[must_use]
    pub fn picture_of_output(&self, output: [f64; 2]) -> [f64; 2] {
        let grown = self.framing.stored_of_output((output[0], output[1]));
        let picture = self.legs.map_or(grown, |legs| legs.picture_of_grown(grown));
        [picture.0, picture.1]
    }

    /// The output point where `picture` (picture pixels) is shown.
    #[must_use]
    pub fn output_of_picture(&self, picture: [f64; 2]) -> [f64; 2] {
        let point = (picture[0], picture[1]);
        let grown = self.legs.map_or(point, |legs| legs.grown_of_picture(point));
        let output = self
            .framing
            .output_of_shown(self.framing.shown_of_stored(grown));
        [output.0, output.1]
    }

    /// The grid point where `picture` (picture pixels) is shown, the grid being the output times
    /// `shown_scale`.
    #[must_use]
    pub fn grid_point(&self, picture: [f64; 2], shown_scale: f64) -> [f64; 2] {
        let output = self.output_of_picture(picture);
        [output[0] * shown_scale, output[1] * shown_scale]
    }

    /// The size of the picture (the still's stored size): the framing's, less the rows that the
    /// legs map adds at the bottom of the upright picture (along the stored width where the
    /// media's turn swaps the sides).
    #[must_use]
    pub fn picture_size(&self) -> (u32, u32) {
        let (width, height) = self.framing.stored;
        if self.legs.is_none() {
            return (width, height);
        }
        let grow = layers::growth(self.look);
        if self.framing.upright.swaps() {
            (width.saturating_sub(grow).max(1), height)
        } else {
            (width, height.saturating_sub(grow).max(1))
        }
    }

    /// `point` (picture pixels, as the picture is drawn) taken through the warp layers of the
    /// look at the places from `from` up to the grade layer, top down: where it is at place
    /// `from` of the stack. A hidden layer warps nothing.
    #[must_use]
    pub fn through_warps(&self, point: [f64; 2], from: usize) -> [f64; 2] {
        let stack = &self.look.layers;
        let grade = layers::grade_index(stack).unwrap_or(0);
        let mut at = point;
        for layer in stack[from.min(grade)..grade].iter().rev() {
            if !layer.visible {
                continue;
            }
            let moved = match &layer.content {
                LayerContent::Liquify { field, .. } => self.field_at(field, at),
                LayerContent::Reshape(_) => self
                    .reshape
                    .map_or([0.0; 2], |field| field.at(at[0], at[1])),
                _ => continue,
            };
            let k = layer.opacity * self.mask_at(layer, at);
            at = [at[0] + k * moved[0], at[1] + k * moved[1]];
        }
        at
    }

    /// The share of `layer` that its mask lets through at `at` (picture pixels): 1 without a
    /// mask, or with one that is not enabled or cannot be read.
    fn mask_at(&self, layer: &Layer, at: [f64; 2]) -> f64 {
        layer
            .mask
            .as_ref()
            .filter(|mask| mask.enabled)
            .and_then(|mask| mask_value(self.store, &mask.pixels, at))
            .map_or(1.0, |value| value / 255.0)
    }

    /// The displacement of the liquify field `field` at `at` (picture pixels), read between its
    /// corner samples; none where it cannot be read.
    fn field_at(&self, field: &Hash, at: [f64; 2]) -> [f64; 2] {
        field_value(self.store, field, at).unwrap_or([0.0; 2])
    }
}

/// `pointer` as the bound tool takes it (the warps' fields read from `context.store`); the
/// target layer is the spec's, or none. Its `grid` is the view's picture point.
#[must_use]
pub fn event_of(
    pointer: &Pointer,
    context: &mut ToolContext<'_>,
    target: Option<&str>,
) -> ToolEvent {
    if pointer.kind == PointerKind::Down {
        prepare(context);
    }
    mapped(pointer, &Mapping::of(context), target)
}

/// Prepare through the drawing code at binding and stroke start. A cached field is shared;
/// a missing/mismatched analysis stays identity and never starts an analysis job.
pub fn prepare(context: &mut ToolContext<'_>) {
    let look = context.look;
    for layer in stack::below(look) {
        if let LayerContent::Reshape(settings) = &layer.content {
            let _ = stack::reshape::field(&mut stack::StackParts::of(context), settings);
        }
    }
}

/// The grid point of a picture point (for the marks), through the legs map and the framing.
#[must_use]
#[allow(
    dead_code,
    reason = "called by the photo monitor and the tools of wave 3"
)]
pub fn grid_of(point: [f64; 2], context: &ToolContext<'_>, shown_scale: f64) -> [f64; 2] {
    Mapping::of(context).grid_point(point, shown_scale)
}

/// `at` (picture pixels, as the picture is drawn) at the place `place` of the stack of the look
/// that `context` draws: through the warps from there up to the grade layer. Where a tool paints
/// a layer that it is yet to make (the first stroke of the Retouch layer), `place` is where that
/// layer goes.
#[must_use]
#[allow(dead_code, reason = "called by the retouching tools of wave 3")]
pub fn at_place(context: &ToolContext<'_>, at: [f64; 2], place: usize) -> [f64; 2] {
    Mapping::of(context).through_warps(at, place)
}

/// `pointer` mapped by `mapping` for a tool whose target layer is `target` (see the module). A
/// pointer with no place on the picture is at no number (NaN) everywhere.
#[must_use]
pub fn mapped(pointer: &Pointer, mapping: &Mapping<'_>, target: Option<&str>) -> ToolEvent {
    let nowhere = [f64::NAN; 2];
    let placed = pointer
        .picture
        .filter(|(x, y)| x.is_finite() && y.is_finite());
    let (output, at, at_target, on_layer) = if let Some((x, y)) = placed {
        let scale = mapping.shown_scale();
        let output = [x / scale, y / scale];
        let at = mapping.picture_of_output(output);
        let found = target.and_then(|id| layers::find(&mapping.look.layers, id));
        let at_target = found.map_or(at, |(index, _)| mapping.through_warps(at, index + 1));
        let on_layer = found
            .and_then(|(_, layer)| on_pixels(layer, at_target))
            .unwrap_or(at_target);
        (output, at, at_target, on_layer)
    } else {
        (nowhere, nowhere, nowhere, nowhere)
    };
    let pen = pointer.pen;
    ToolEvent {
        kind: pointer.kind,
        output,
        at,
        at_target,
        on_layer,
        pressure: pen.map_or(1.0, |pen| pen.pressure.clamp(0.0, 1.0)),
        tilt: pen.map_or([0.0; 2], |pen| pen.tilt),
        eraser: pen.is_some_and(|pen| pen.eraser),
        button: pointer.button,
        shift: pointer.shift,
        ctrl: pointer.ctrl,
        alt: pointer.alt,
        clicks: pointer.clicks,
    }
}

/// `at` (picture pixels) in the own pixels of `layer`, where it is a pixel layer: through the
/// inverse of its transform.
fn on_pixels(layer: &Layer, at: [f64; 2]) -> Option<[f64; 2]> {
    let LayerContent::Pixel { transform, .. } = &layer.content else {
        return None;
    };
    let (x, y) = transform.inverse()?.apply((at[0], at[1]));
    Some([x, y])
}

/// The whole number at or below `value`, held within ±2^40.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a place among samples, held within ±2^40 first"
)]
fn floor_of(value: f64) -> i64 {
    const MOST: f64 = 1_099_511_627_776.0;
    value.floor().clamp(-MOST, MOST) as i64
}

/// The value (0 to 255) of the mask `mask` (an `r8` set of cell 1, its samples at the centres of
/// the pixels) at `at`, read between its four samples about it; outside it, its fill. None where
/// it cannot be read.
fn mask_value(store: &Store, mask: &Hash, at: [f64; 2]) -> Option<f64> {
    if !at.iter().all(|value| value.is_finite()) {
        return None;
    }
    let set = store.set(&Digest::parse(&mask.0)?).ok()?;
    let (u, v) = (at[0] - 0.5, at[1] - 0.5);
    let (x, y) = (floor_of(u), floor_of(v));
    let rect = Rect {
        x0: x,
        y0: y,
        x1: x + 2,
        y1: y + 2,
    };
    let plane = read_r8(store, &set, rect, 0).ok()?;
    let values: Vec<f64> = plane.data.iter().map(|value| f64::from(*value)).collect();
    let (fx, fy) = (u - u.floor(), v - v.floor());
    Some(bilinear(
        [values[0], values[1], values[2], values[3]],
        fx,
        fy,
    ))
}

/// The displacement of the liquify field `field` (an `rg16f` set of corner samples, its sample
/// (i, j) at picture (i·cell, j·cell)) at `at`, read between its four samples about it; none
/// where it cannot be read.
fn field_value(store: &Store, field: &Hash, at: [f64; 2]) -> Option<[f64; 2]> {
    if !at.iter().all(|value| value.is_finite()) {
        return None;
    }
    let set = store.set(&Digest::parse(&field.0)?).ok()?;
    let cell = f64::from(set.cell.max(1));
    let (u, v) = (at[0] / cell, at[1] / cell);
    let (x, y) = (floor_of(u), floor_of(v));
    let rect = Rect {
        x0: x,
        y0: y,
        x1: x + 2,
        y1: y + 2,
    };
    let plane = read_field(store, &set, rect).ok()?;
    let (fx, fy) = (u - u.floor(), v - v.floor());
    let across = |channel: usize| {
        let values: Vec<f64> = plane
            .data
            .iter()
            .map(|sample| f64::from(sample[channel]))
            .collect();
        bilinear([values[0], values[1], values[2], values[3]], fx, fy)
    };
    Some([across(0), across(1)])
}

/// The value between four samples, top left, top right, bottom left and bottom right, at `fx`
/// across and `fy` down from the first.
fn bilinear(samples: [f64; 4], fx: f64, fy: f64) -> f64 {
    let top = samples[0] + fx * (samples[1] - samples[0]);
    let bottom = samples[2] + fx * (samples[3] - samples[2]);
    top + fy * (bottom - top)
}
