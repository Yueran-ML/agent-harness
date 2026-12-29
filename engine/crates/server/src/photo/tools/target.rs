//! The layers that the painting and retouching tools work on (spec §7.7, §3.11): the pixel layer
//! that the brush paints, the layer whose mask it paints, and the Retouch layer that the
//! retouching tools and AI remove paint into, found in the look or planned where a new one goes.
//!
//! - **Pixels** ([`pixel_target`]): the layer given, a pixel layer that is not locked.
//! - **A mask** ([`mask_target`]): the layer given, any layer but the grade layer that is not
//!   locked. One without a mask is painted from a mask of 255 of the picture's size (Reveal All,
//!   [`reveal_all`]), which the stroke's commit sets on it in the same step.
//! - **The Retouch layer** ([`retouch_layer`]): the layer given where it is a pixel layer that is
//!   not locked; else the topmost pixel layer marked `retouch` below the grade layer that is not
//!   locked; else a new one, made with the first stroke, directly below the lowest warp layer
//!   (liquify or reshape) below the grade layer, so that what it repairs is warped with the
//!   picture, or directly below the grade layer where there is none.

use clavilux_model::grade::Composite;
use clavilux_model::layers::{self, Affine, Hash, Layer, LayerContent, Mask};
use clavilux_model::Look;
use clavilux_pixels::{Format, TileSet};

use super::{ToolRefusal, ToolSpec};

/// The name of a Retouch layer that a tool makes where the page gives none.
#[allow(dead_code, reason = "named by the retouching tools of wave 3")]
pub const RETOUCH: &str = "Retouch";

/// A layer that a tool paints into: one of the look, or one that the tool makes with its first
/// stroke.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetLayer {
    /// The layer as it is; none for one to be made.
    pub layer: Option<Layer>,
    /// Its place in the look's layers: where it is, or, of one to be made, the place that it has
    /// once it is added (spec §3.11), the layers from there up moved up by one.
    pub index: usize,
}

impl TargetLayer {
    /// Its id; none for a layer to be made.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.layer.as_ref().map(|layer| layer.id.as_str())
    }

    /// Its pixels and where they lie on the picture; none for a layer to be made.
    #[must_use]
    #[allow(dead_code, reason = "read by the retouching tools of wave 3")]
    pub fn pixels(&self) -> Option<(&Hash, &Affine)> {
        let content = self.layer.as_ref().map(|layer| &layer.content);
        if let Some(LayerContent::Pixel {
            pixels, transform, ..
        }) = content
        {
            Some((pixels, transform))
        } else {
            None
        }
    }
}

/// The layer whose mask a tool paints, and the mask it starts from.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    dead_code,
    reason = "the mask is read by the fill and gradient tools of wave 3"
)]
pub struct MaskTarget {
    /// The layer, as it is.
    pub layer: Layer,
    /// Its place in the look's layers.
    pub index: usize,
    /// The mask it has; none, where a stroke starts from Reveal All ([`reveal_all`]) and its
    /// commit sets the mask in the same step.
    pub mask: Option<Mask>,
}

/// The Retouch layer of `look` for the tool `spec` (spec §7.7): see the module.
#[must_use]
#[allow(dead_code, reason = "called by the retouching tools of wave 3")]
pub fn retouch_layer(look: &Look, spec: &ToolSpec) -> TargetLayer {
    retouch_layer_of(look, spec.layer.as_deref())
}

/// The Retouch layer of `look` where the page gives the layer `given`, or none.
#[must_use]
pub fn retouch_layer_of(look: &Look, given: Option<&str>) -> TargetLayer {
    if let Some((index, layer)) = given.and_then(|id| layers::find(&look.layers, id)) {
        if is_pixels(layer) && layer.visible && !layer.locked {
            return TargetLayer {
                layer: Some(layer.clone()),
                index,
            };
        }
    }
    let grade = layers::grade_index(&look.layers).unwrap_or(look.layers.len());
    let marked = look.layers[..grade]
        .iter()
        .enumerate()
        .rev()
        .find(|(_, layer)| {
            layer.visible
                && !layer.locked
                && matches!(layer.content, LayerContent::Pixel { retouch: true, .. })
        });
    if let Some((index, layer)) = marked {
        return TargetLayer {
            layer: Some(layer.clone()),
            index,
        };
    }
    TargetLayer {
        layer: None,
        index: planned_retouch(&look.layers),
    }
}

/// Where a new Retouch layer goes among `layers` (spec §3.11): directly below the lowest warp
/// layer below the grade layer, else directly below the grade layer; 0 in an empty stack, which
/// adding it makes `[it, grade]`.
#[must_use]
pub fn planned_retouch(layers: &[Layer]) -> usize {
    let grade = layers::grade_index(layers).unwrap_or(layers.len());
    layers[..grade]
        .iter()
        .position(|layer| is_warp(&layer.content))
        .unwrap_or(grade)
}

/// The pixel layer that the tool `spec` paints (its `layer`): one of `look` that is not locked.
///
/// # Errors
/// No layer is given, or there is no such layer (`layer`); it is not a pixel layer
/// (`layer_kind`); it is locked (`layer_locked`).
pub fn pixel_target(look: &Look, spec: &ToolSpec) -> Result<TargetLayer, ToolRefusal> {
    pixel_target_of(look, spec.layer.as_deref())
}

/// The pixel layer `layer` of `look` that a tool paints, as [`pixel_target`] finds it.
///
/// # Errors
/// As [`pixel_target`].
pub fn pixel_target_of(look: &Look, layer: Option<&str>) -> Result<TargetLayer, ToolRefusal> {
    let (index, found) = given(look, layer)?;
    if !is_pixels(found) {
        return Err(ToolRefusal::new(
            "layer_kind",
            format!(
                "layer {} is not a pixel layer, whose pixels a tool paints",
                found.id
            ),
        ));
    }
    unlocked(found)?;
    Ok(TargetLayer {
        layer: Some(found.clone()),
        index,
    })
}

/// The layer whose mask the tool `spec` paints (its `layer`): one of `look` that is not the
/// grade layer and not locked, and the mask it has.
///
/// # Errors
/// No layer is given, or there is no such layer (`layer`); it is the grade layer, which has no
/// mask (`layer_kind`); it is locked (`layer_locked`).
pub fn mask_target(look: &Look, spec: &ToolSpec) -> Result<MaskTarget, ToolRefusal> {
    mask_target_of(look, spec.layer.as_deref())
}

/// The layer `layer` of `look` whose mask a tool paints, as [`mask_target`] finds it.
///
/// # Errors
/// As [`mask_target`].
pub fn mask_target_of(look: &Look, layer: Option<&str>) -> Result<MaskTarget, ToolRefusal> {
    let (index, found) = given(look, layer)?;
    if matches!(found.content, LayerContent::Grade) {
        return Err(ToolRefusal::new(
            "layer_kind",
            "the grade layer has no mask for a tool to paint",
        ));
    }
    unlocked(found)?;
    Ok(MaskTarget {
        layer: found.clone(),
        index,
        mask: found.mask.clone(),
    })
}

/// The mask that a stroke on a layer without one starts from: 255 over the whole picture of
/// `picture` pixels (Reveal All), an `r8` set of cell 1 that holds no tile.
#[must_use]
pub fn reveal_all(picture: (u32, u32)) -> TileSet {
    TileSet {
        fill: 255,
        ..TileSet::new(Format::R8, picture.0.max(1), picture.1.max(1), 1)
    }
}

/// The Retouch layer that a tool adds with its first stroke, named `name`, of `content`: its id
/// empty, for the engine to give it one, and nothing else set.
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

/// Whether a layer of `content` warps what is below it: a liquify or a reshape layer.
#[must_use]
pub fn is_warp(content: &LayerContent) -> bool {
    matches!(
        content,
        LayerContent::Liquify { .. } | LayerContent::Reshape(_)
    )
}

/// Whether `layer` is a pixel layer.
fn is_pixels(layer: &Layer) -> bool {
    matches!(layer.content, LayerContent::Pixel { .. })
}

/// The layer `layer` of `look`, with its place.
fn given<'a>(look: &'a Look, layer: Option<&str>) -> Result<(usize, &'a Layer), ToolRefusal> {
    let id = layer.ok_or_else(|| ToolRefusal::new("layer", "the tool paints a layer: name one"))?;
    layers::find(&look.layers, id).ok_or_else(|| {
        ToolRefusal::new(
            "layer",
            format!("the current version of the photo has no layer {id}"),
        )
    })
}

/// `layer`, refused where it is locked.
fn unlocked(layer: &Layer) -> Result<(), ToolRefusal> {
    if !layer.visible {
        Err(ToolRefusal::new(
            "layer_hidden",
            format!("show layer {} before painting it", layer.id),
        ))
    } else if layer.locked {
        Err(ToolRefusal::new(
            "layer_locked",
            format!("layer {} is locked: unlock it to paint it", layer.id),
        ))
    } else {
        Ok(())
    }
}
