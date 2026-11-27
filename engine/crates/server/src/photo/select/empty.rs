//! `photo.empty` (spec §17.5): the empty set that a new pixel layer, a liquify layer or a mask
//! starts from, for the picture of the current version of a photo, written to the pixel store
//! and answered by its hash: of a pixel layer (`rgba16f`) and of a mask (`r8`), cell 1 of the
//! picture's size; of a liquify field (`rg16f`) and of a freeze mask (`r8` of cell 4), the corner
//! samples of cells of [`FIELD_CELL`] pixels (spec §5.1). An `r8` set may be of `fill` 255, a
//! mask that shows everything (Reveal All); every other set is of 0. A set has no tiles, so the
//! same format and size are always the same hash.

use columbina_model::layers::FIELD_CELL;
use columbina_model::Project;
use columbina_pixels::{Format, TileSet};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::{blocking, no_version, pixels_fault, refused};
use crate::photo::draw;
use crate::photo::still::{Library, Wanted};
use crate::rpc::{self, Fault};
use crate::session::Engine;

/// What `photo.empty` takes, as its refusals show it.
const TAKES: &str =
    r#"{"photo": "p1", "format": "rgba16f" | "r8" | "rg16f", "cell"?: 1 | 4, "fill"?: 0 | 255}"#;

/// The params of `photo.empty`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    photo: String,
    format: Format,
    #[serde(default)]
    cell: Option<u32>,
    #[serde(default)]
    fill: Option<u8>,
}

/// `photo.empty`: `{hash, width, height, cell}`, the width and the height in the set's own
/// samples.
pub(super) async fn call(engine: &Engine, params: Option<&RawValue>) -> Result<Value, Fault> {
    let asked: Asked = rpc::params("photo.empty", TAKES, params)?;
    // What no picture makes right is refused before the picture is read.
    set_of(asked.format, asked.cell, asked.fill, (1, 1))?;
    let parts = engine.parts();
    blocking(move || {
        let project = parts.state.blocking_lock().snapshot();
        let picture = picture_of(parts.prober.library(), &project, &asked.photo)?;
        let set = set_of(asked.format, asked.cell, asked.fill, picture)?;
        let digest = parts
            .pixels
            .put_set(&set)
            .map_err(|error| pixels_fault(&error))?;
        Ok(json!({
            "hash": digest.hex(),
            "width": set.width,
            "height": set.height,
            "cell": set.cell,
        }))
    })
    .await
}

/// The empty set of `format`, of cell `cell` (that of its format where none is given) and of
/// `fill` (0 where none is given) for a picture of `picture` pixels.
///
/// # Errors
/// The format does not take the cell (`rgba16f` 1, `rg16f` 4, `r8` 1 or 4: `cell`), or the fill
/// (only `r8` takes 255: `fill`) (`-32602`).
pub(super) fn set_of(
    format: Format,
    cell: Option<u32>,
    fill: Option<u8>,
    picture: (u32, u32),
) -> Result<TileSet, Fault> {
    let cell = match (format, cell) {
        (Format::Rgba16f | Format::R8, None | Some(1)) => 1,
        (Format::Rg16f, None) | (Format::Rg16f | Format::R8, Some(FIELD_CELL)) => FIELD_CELL,
        (_, Some(other)) => {
            return Err(refused(
                "cell",
                format!(
                    "a set of {} is not of cell {other}: rgba16f is of cell 1, rg16f of cell \
                     {FIELD_CELL}, r8 of 1 or {FIELD_CELL}",
                    name_of(format)
                ),
            ))
        }
    };
    let fill = match (format, fill.unwrap_or(0)) {
        (_, 0) => 0,
        (Format::R8, 255) => 255,
        (_, other) => {
            return Err(refused(
                "fill",
                format!(
                    "a set of {} is not of fill {other}: a set is of fill 0, and one of r8 may \
                     be of 255",
                    name_of(format)
                ),
            ))
        }
    };
    let (width, height) = if cell == 1 {
        picture
    } else {
        (picture.0.div_ceil(cell) + 1, picture.1.div_ceil(cell) + 1)
    };
    Ok(TileSet {
        fill,
        ..TileSet::new(format, width, height, cell)
    })
}

/// The name of `format`, as the protocol writes it.
fn name_of(format: Format) -> &'static str {
    match format {
        Format::Rgba16f => "rgba16f",
        Format::R8 => "r8",
        Format::Rg16f => "rg16f",
    }
}

/// The picture size of the current version of photo `photo` of `project`: the stored size of
/// the still that it starts from (of camera raw, as its version develops it), read through
/// `library` where it is not kept. No card is needed.
///
/// # Errors
/// There is no such photo or version (`-32602`), or its picture cannot be read (`-32002`).
pub(super) fn picture_of(
    library: &Library,
    project: &Project,
    photo: &str,
) -> Result<(u32, u32), Fault> {
    let (found, media) = draw::photo_of(project, photo)?;
    let look = found.current().ok_or_else(|| no_version(found))?;
    let picture = library.picture(&Wanted::any(media, look.raw.as_ref()))?;
    Ok(picture.still.size())
}
