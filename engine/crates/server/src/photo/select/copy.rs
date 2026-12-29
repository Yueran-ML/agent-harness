//! `photo.selection.copy` (spec §8.1): what the selection selects of a pixel layer, or of
//! everything below the grade layer (`merged`), made a new pixel layer whose tiles are written,
//! and answered, not added (the page adds it, Layer via Copy, or pastes it into another photo);
//! `cut` also clears it from the layer, by one `set_layer`, one step.
//!
//! A layer is copied in its own pixels, so that none is resampled: each takes the selection where
//! the layer's transform puts it on the picture (between the selection's pixels bilinearly), its
//! premultiplied colour and alpha times that (`alpha × mask`), and the new layer keeps the
//! transform; `cut` leaves the layer each pixel times what is not selected. A merged copy is of
//! the picture, the zone-L composite (`stack::composite_until`) times the selection, and has no
//! transform. With no selection, the whole is copied. The new layer is Normal, opaque, shown and
//! not locked, has no name and no mask, and is `generated` where what it was copied from holds
//! pixels that a generative model made.

use std::sync::Arc;

use clavilux_model::grade::Composite;
use clavilux_model::layers::{self, Affine, Hash, Layer, LayerContent};
use clavilux_model::{Look, Project};
use clavilux_pixels::{read_r8, read_rgba, write_rgba, Format, Plane, Store, TileSet, TILE};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::{
    begun, bilinear_u8, blocking, byte, current_look, digest_of, hash_of, layer_of, picture_size,
    pixels_fault, rect_through, refused, unchanged, Block,
};
use crate::photo::stack::{self, StackParts};
use crate::photo::Drawer;
use crate::rpc::{self, Fault};
use crate::session::{self, Engine};

/// What `photo.selection.copy` takes, as its refusals show it.
const TAKES: &str =
    r#"{"photo": "p1", "layer"?: "y3", "merged"?: false, "cut"?: false, "revision"?: 7}"#;

/// The params of `photo.selection.copy`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    photo: String,
    #[serde(default)]
    layer: Option<String>,
    #[serde(default)]
    merged: bool,
    #[serde(default)]
    cut: bool,
    #[serde(default)]
    add_layer: bool,
    #[serde(default)]
    revision: Option<u64>,
}

/// What is copied of.
enum Source {
    /// The pixel layer of this id.
    Layer(String),
    /// Everything below the grade layer.
    Merged,
}

/// What a copy made: the new layer, and, of a cut, the layer cut and its content as the cut
/// leaves it.
pub(super) struct Copied {
    pub layer: Layer,
    pub cut: Option<(String, LayerContent)>,
}

/// What `asked` copies of.
///
/// # Errors
/// It names no layer and is not merged, or is merged and names a layer (`layer`), or is merged
/// and cut (`cut`) (`-32602`).
fn source_of(asked: &Asked) -> Result<Source, Fault> {
    match (&asked.layer, asked.merged, asked.cut) {
        (Some(_), true, _) => Err(refused(
            "layer",
            "a merged copy is of everything below the grade layer: it names no layer",
        )),
        (None, true, true) => Err(refused(
            "cut",
            "a merged copy is not cut: a cut names the pixel layer that it clears",
        )),
        (None, true, false) => Ok(Source::Merged),
        (Some(layer), false, _) => Ok(Source::Layer(layer.clone())),
        (None, false, _) => Err(refused(
            "layer",
            "a copy names the pixel layer whose selected pixels it takes, or is merged",
        )),
    }
}

/// `photo.selection.copy`: `{layer}` of the new layer, and `revision` after a cut.
pub(super) async fn call(
    engine: &Engine,
    kind: session::Kind,
    params: Option<&RawValue>,
) -> Result<Value, Fault> {
    let asked: Asked = rpc::params("photo.selection.copy", TAKES, params)?;
    let source = source_of(&asked)?;
    let parts = engine.parts();
    blocking(move || {
        let project = begun(&parts, asked.revision)?;
        let copied = match &source {
            Source::Merged => parts
                .prober
                .with(|drawer| merged(&parts.pixels, drawer, &project, &asked.photo))?,
            Source::Layer(id) => of_layer(
                &parts.pixels,
                current_look(&project, &asked.photo)?,
                id,
                asked.cut,
            )?,
        };
        let layer = json!(copied.layer);
        let Some((cut, content)) = copied.cut else {
            return Ok(json!({ "layer": layer }));
        };
        let mut state = parts.state.blocking_lock();
        unchanged(&project, &state.snapshot(), &asked.photo)?;
        let mut changes = vec![cut_op(&asked.photo, &cut, &content)];
        if asked.add_layer {
            let look = current_look(&project, &asked.photo)?;
            let index = layers::find(&look.layers, &cut)
                .ok_or_else(|| refused("layer", "the layer no longer exists"))?
                .0
                + 1;
            let mut added = layer.clone();
            added["id"] = json!("$cut");
            changes.push(json!({
                "op": "add_layer", "photo": asked.photo, "layer": added, "index": index
            }));
        }
        let revision = state.apply_for(kind, changes)?;
        Ok(json!({"layer": layer, "revision": revision}))
    })
    .await
}

/// `set_layer` of layer `layer` of `photo` to `content`, as JSON.
pub(super) fn cut_op(photo: &str, layer: &str, content: &LayerContent) -> Value {
    json!({"op": "set_layer", "photo": photo, "layer": layer, "content": content})
}

/// What the selection of `look` selects of its pixel layer `id`, as a new pixel layer whose tiles
/// are written; where `cut`, also the content of the layer with it cleared.
///
/// # Errors
/// There is no such layer (`missing`), or it is no pixel layer (`layer`); it is locked and cut
/// (`layer_locked`); nothing of it is selected (`empty`); a set is not in the store or not of its
/// kind (`missing_pixels`, `pixels_format`), or cannot be written (`-32002`).
pub(super) fn of_layer(store: &Store, look: &Look, id: &str, cut: bool) -> Result<Copied, Fault> {
    let layer = layer_of(look, id)?;
    let LayerContent::Pixel {
        pixels,
        transform,
        retouch,
        generated,
    } = &layer.content
    else {
        return Err(refused(
            "layer",
            format!("layer {id} is no pixel layer: only the pixels of a pixel layer are copied"),
        ));
    };
    if cut && layer.locked {
        return Err(refused(
            "layer_locked",
            format!("layer {id} is locked: its pixels are not cut"),
        ));
    }
    let set = store
        .set(&digest_of(pixels)?)
        .map_err(|error| pixels_fault(&error))?;
    let selection = selection_set(store, look)?;
    let mut copy = TileSet::new(Format::Rgba16f, set.width, set.height, 1);
    let mut left = cut.then(|| TileSet::clone(&set));
    for row in 0..set.rows() {
        if !set.tiles.iter().any(|placed| placed.1 == row) {
            continue;
        }
        let band = band_of(row, (set.width, set.height));
        let samples =
            read_rgba(store, &set, band.rect(), 0).map_err(|error| pixels_fault(&error))?;
        let mask = selection
            .as_ref()
            .map(|selection| mask_on_layer(store, selection, transform, band))
            .transpose()?;
        let origin = (i64::from(band.x0), i64::from(band.y0));
        let taken = scaled(&samples, mask.as_ref(), false);
        copy =
            write_rgba(store, &copy, origin, &taken, true).map_err(|error| pixels_fault(&error))?;
        if let Some(left) = left.as_mut() {
            let kept = scaled(&samples, mask.as_ref(), true);
            *left = write_rgba(store, left, origin, &kept, true)
                .map_err(|error| pixels_fault(&error))?;
        }
    }
    if copy.tiles.is_empty() {
        return Err(refused(
            "empty_layer",
            format!("nothing of layer {id} is selected"),
        ));
    }
    let copied = write_set(store, &copy)?;
    let cut = left
        .map(|left| {
            write_set(store, &left).map(|kept| {
                let content = LayerContent::Pixel {
                    pixels: kept,
                    transform: *transform,
                    retouch: *retouch,
                    generated: *generated,
                };
                (id.to_owned(), content)
            })
        })
        .transpose()?;
    Ok(Copied {
        layer: new_layer(copied, *transform, *generated),
        cut,
    })
}

/// What the selection of the current version of `photo` selects of everything below its grade
/// layer (the zone-L composite, the background where it has no layers), as a new pixel layer of
/// the picture whose tiles are written.
///
/// # Errors
/// There is no such photo (`-32602`); nothing is selected (`empty`); a set is not in the store
/// (`missing_pixels`); the picture cannot be read (`-32002`) or put together (`-32004`).
fn merged(
    store: &Store,
    drawer: &mut Drawer,
    project: &Project,
    photo: &str,
) -> Result<Copied, Fault> {
    let look = current_look(project, photo)?;
    let picture = picture_size(project, drawer, photo)?;
    let until = layers::grade_index(&look.layers).unwrap_or(0);
    let selection = selection_set(store, look)?;
    let mut copy = TileSet::new(Format::Rgba16f, picture.0, picture.1, 1);
    for row in 0..copy.rows() {
        let unselected = selection.as_ref().is_some_and(|selection| {
            selection.fill == 0 && !selection.tiles.iter().any(|placed| placed.1 == row)
        });
        if unselected {
            continue;
        }
        let band = band_of(row, picture);
        let mut parts = StackParts {
            store,
            drawer: &mut *drawer,
            project,
            photo,
            look,
        };
        let samples = stack::composite_until(&mut parts, until, band.rect(), 0)?;
        let mask = selection
            .as_ref()
            .map(|selection| read_r8(store, selection, band.rect(), 0))
            .transpose()
            .map_err(|error| pixels_fault(&error))?;
        let taken = scaled(&samples, mask.as_ref(), false);
        let origin = (i64::from(band.x0), i64::from(band.y0));
        copy =
            write_rgba(store, &copy, origin, &taken, true).map_err(|error| pixels_fault(&error))?;
    }
    if copy.tiles.is_empty() {
        return Err(refused(
            "empty",
            format!("nothing of photo {photo} is selected"),
        ));
    }
    let generated = look.generated
        || look.layers[..until].iter().any(|layer| {
            layer.visible
                && matches!(
                    layer.content,
                    LayerContent::Pixel {
                        generated: true,
                        ..
                    }
                )
        });
    Ok(Copied {
        layer: new_layer(write_set(store, &copy)?, Affine::IDENTITY, generated),
        cut: None,
    })
}

/// The set of the selection of `look`, or none.
///
/// # Errors
/// Its hash is not one (`hash`), or it is not in the store (`missing_pixels`).
fn selection_set(store: &Store, look: &Look) -> Result<Option<Arc<TileSet>>, Fault> {
    look.selection
        .as_ref()
        .map(|selection| {
            let digest = digest_of(&selection.mask)?;
            store.set(&digest).map_err(|error| pixels_fault(&error))
        })
        .transpose()
}

/// The band of the tiles of row `row` of a set of `size` samples: all its columns.
fn band_of(row: u32, size: (u32, u32)) -> Block {
    Block {
        x0: 0,
        y0: (row * TILE).min(size.1),
        x1: size.0,
        y1: ((row + 1) * TILE).min(size.1),
    }
}

/// The selection `selection` (a mask of the picture) where each sample of `band` of a layer
/// placed by `transform` lies on the picture: between its pixels bilinearly, 0 off it.
///
/// # Errors
/// A tile of it is not in the store (`missing_pixels`).
fn mask_on_layer(
    store: &Store,
    selection: &TileSet,
    transform: &Affine,
    band: Block,
) -> Result<Plane<u8>, Fault> {
    let mut mask = Plane::new(band.width(), band.height(), 0_u8);
    let Some(on_picture) = rect_through(transform, band, (selection.width, selection.height))
    else {
        return Ok(mask);
    };
    let read = read_r8(store, selection, on_picture, 0).map_err(|error| pixels_fault(&error))?;
    for row in 0..band.height() {
        for column in 0..band.width() {
            let sample = (
                f64::from(band.x0 + column) + 0.5,
                f64::from(band.y0 + row) + 0.5,
            );
            let (x, y) = transform.apply(sample);
            let value = bilinear_u8(&read, (on_picture.x0, on_picture.y0), x - 0.5, y - 0.5);
            *mask.at_mut(column, row) = byte(value);
        }
    }
    Ok(mask)
}

/// `samples` (premultiplied) each times the share of 255 that `mask` has of it (all of it with
/// no mask), or, `rest`, times what it does not have.
fn scaled(samples: &Plane<[f32; 4]>, mask: Option<&Plane<u8>>, rest: bool) -> Plane<[f32; 4]> {
    let data = samples
        .data
        .iter()
        .enumerate()
        .map(|(at, sample)| {
            let share = mask.map_or(1.0, |mask| f32::from(mask.data[at]) / 255.0);
            let share = if rest { 1.0 - share } else { share };
            sample.map(|value| value * share)
        })
        .collect();
    Plane {
        width: samples.width,
        height: samples.height,
        data,
    }
}

/// `set` stored; the hash that names it.
///
/// # Errors
/// A tile of it is not stored, or it cannot be written (`missing_pixels`, `-32002`).
fn write_set(store: &Store, set: &TileSet) -> Result<Hash, Fault> {
    store
        .put_set(set)
        .map(hash_of)
        .map_err(|error| pixels_fault(&error))
}

/// A new pixel layer of the set `pixels`, placed by `transform`: no id (the engine gives it one
/// as it is added), no name, Normal, opaque, shown, not locked, no mask.
fn new_layer(pixels: Hash, transform: Affine, generated: bool) -> Layer {
    Layer {
        id: String::new(),
        name: String::new(),
        content: LayerContent::Pixel {
            pixels,
            transform,
            retouch: false,
            generated,
        },
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked: false,
        mask: None,
    }
}
