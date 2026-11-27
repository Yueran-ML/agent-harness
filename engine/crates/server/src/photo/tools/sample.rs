//! What the retouching tools sample (spec §9.1): "current and below", the zone-L composite of the
//! background and the layers up to and including the target layer (the grade layer, and the
//! layers above the target, left out), at full resolution in linear Rec.2020, premultiplied; of
//! a target above the grade layer, the zone-L composite and the pixel layers above the grade layer
//! up to the target, ungraded. `current` samples the target layer alone; `all`, the composite of
//! zone L whole. The stack draws them (`stack::composite_until`, `stack::apply_layers`).

#![allow(
    dead_code,
    reason = "what the retouching tools of wave 3 and the AI remove job sample, written in wave 2"
)]

use columbina_model::layers;
use columbina_pixels::{Plane, Rect};

use super::target::TargetLayer;
use super::{ToolContext, ToolRefusal};
use crate::photo::stack::{self, StackParts};
use crate::rpc::Fault;

/// What a retouching tool samples (its option `sample`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sample {
    /// The target layer and what is below it.
    CurrentAndBelow,
    /// The target layer alone.
    Current,
    /// Zone L whole: every layer below the grade layer.
    All,
}

impl Sample {
    /// The sample of the name `name` (`current_and_below`, `current`, `all`).
    #[must_use]
    pub fn named(name: &str) -> Option<Sample> {
        match name {
            "current_and_below" => Some(Sample::CurrentAndBelow),
            "current" => Some(Sample::Current),
            "all" => Some(Sample::All),
            _ => None,
        }
    }
}

/// What `sample` takes of the look that `context` draws for the target `target`, over `rect`
/// (picture pixels at `level`): premultiplied linear Rec.2020, of the size of `rect`.
///
/// # Errors
/// The stack cannot draw it (`draw`): the background cannot be read, or an adjustment layer
/// cannot be drawn.
pub fn sampled(
    context: &mut ToolContext<'_>,
    sample: Sample,
    target: &TargetLayer,
    rect: Rect,
    level: u32,
) -> Result<Plane<[f32; 4]>, ToolRefusal> {
    let mut parts = StackParts::of(context);
    sampled_in(&mut parts, sample, target, rect, level)
}

/// As [`sampled`], with the stack's parts as they are given: in a job, or in a commit's `finish`
/// through the prober's drawer.
///
/// # Errors
/// As [`sampled`].
pub fn sampled_in(
    parts: &mut StackParts<'_>,
    sample: Sample,
    target: &TargetLayer,
    rect: Rect,
    level: u32,
) -> Result<Plane<[f32; 4]>, ToolRefusal> {
    let look = parts.look;
    let until = match sample {
        // Up to and including the target; of one to be made, what is below its place.
        Sample::CurrentAndBelow => target.index + usize::from(target.layer.is_some()),
        Sample::All => layers::grade_index(&look.layers).unwrap_or(look.layers.len()),
        Sample::Current => {
            let (width, height) = size_of(rect);
            let empty = Plane::new(width, height, [0.0; 4]);
            let Some(layer) = &target.layer else {
                return Ok(empty);
            };
            return stack::apply_layers(parts, empty, &[layer], rect, level).map_err(drawing);
        }
    };
    stack::composite_until(parts, until, rect, level).map_err(drawing)
}

/// How many samples `rect` holds across and down (none where it ends before it starts).
fn size_of(rect: Rect) -> (u32, u32) {
    let side = |from: i64, to: i64| u32::try_from(to.saturating_sub(from).max(0)).unwrap_or(0);
    (side(rect.x0, rect.x1), side(rect.y0, rect.y1))
}

/// The refusal of what the stack could not draw.
fn drawing(fault: Fault) -> ToolRefusal {
    ToolRefusal::new("draw", fault.message)
}
