//! The operations that the tools apply to the current version of a photo, as JSON (spec §4.1):
//! a layer added, a layer's content or mask set, and the selection set. A stroke's commit
//! returns them from its `finish`, all in the one transaction of the stroke.

use columbina_model::layers::{Hash, Layer, LayerContent, Mask};
use serde_json::{json, Value};

/// `add_layer` of `layer` to the current version of `photo`, at `index` among its layers as they
/// are once it is in, or, where none, where a layer of its kind goes (spec §3.11). Its id may be
/// empty, for the engine to make one.
#[must_use]
pub fn add_layer_json(photo: &str, layer: &Layer, index: Option<usize>) -> Value {
    let mut op = json!({"op": "add_layer", "photo": photo, "layer": layer});
    if let Some(index) = index {
        op["index"] = json!(index);
    }
    op
}

/// `set_layer` of the content of layer `layer` of the current version of `photo`, whole.
#[must_use]
pub fn set_content_json(photo: &str, layer: &str, content: &LayerContent) -> Value {
    json!({"op": "set_layer", "photo": photo, "layer": layer, "content": content})
}

/// `set_layer` of the mask of layer `layer` of the current version of `photo`: `mask`, or none
/// (`null`), which takes its mask away.
#[must_use]
pub fn set_mask_json(photo: &str, layer: &str, mask: Option<&Mask>) -> Value {
    json!({"op": "set_layer", "photo": photo, "layer": layer, "mask": mask})
}

/// `set_photo_selection` of the current version of `photo`: what `mask` selects, or nothing
/// (`null`).
#[must_use]
#[allow(dead_code, reason = "applied by the selection tools of wave 3")]
pub fn set_selection_json(photo: &str, mask: Option<&Hash>) -> Value {
    json!({
        "op": "set_photo_selection",
        "photo": photo,
        "selection": mask.map(|mask| json!({"mask": mask})),
    })
}
