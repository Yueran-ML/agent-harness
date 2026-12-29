//! The magic wand of `photo.select` (spec §8.3): what is like the pixel clicked, found in the
//! output, and taken back to the picture.
//!
//! The wand compares the photo as it is shown (`Output::Shown`, its display values as bytes)
//! where it samples all layers, or else the pixels of one pixel layer (or the background, where
//! no layer is named) as they lie under the output, made display values; their alpha is a fourth
//! value, so that what is transparent is not like what is black. It compares the output whole,
//! drawn in tiles of 4096 pixels, the flood crossing them, where the output has at most
//! [`MOST_PIXELS`]; a larger one at the largest scale of a power of 2 under that. A pixel is like
//! the one clicked where none of its values is more than the tolerance from it; contiguous, it
//! must be joined to it through such pixels side by side; anti-aliased, the edge of what is found
//! is a ramp of a pixel. Each pixel of the picture then takes what the output pixel it is drawn at
//! has (between them where the edge is anti-aliased); a pixel that the crop leaves out takes
//! nothing.

use std::sync::Arc;

use clavilux_model::layers::{Affine, LayerContent};
use clavilux_model::{Look, Project};
use clavilux_pixels::raster;
use clavilux_pixels::{read_rgba, Plane, Store, TileSet};

use super::{
    areas, bilinear_rgba, bilinear_u8, blocks, byte, current_look, digest_of, held, layer_of,
    most_texture, pixels_fault, rect_through, refused, unit_byte, whole, Block, Placement,
};
use crate::photo::draw::Output;
use crate::photo::geometry::{self, Area};
use crate::photo::pictures;
use crate::photo::stack::{self, StackParts};
use crate::photo::Drawer;
use crate::rpc::Fault;

/// The most pixels of the output that the wand compares: a larger output is compared at the
/// largest scale of a power of 2 that holds it to this.
pub(super) const MOST_PIXELS: u64 = 64_000_000;

/// The side of the blocks of the output that the pixels of a layer are read for at once.
const BLOCK: u32 = 512;

/// A click of the wand: where (output pixels), how alike, and of what.
pub(super) struct Click<'a> {
    pub at: [f64; 2],
    pub tolerance: u8,
    pub contiguous: bool,
    /// The photo as it is shown, or else the pixels of `layer` alone.
    pub all_layers: bool,
    /// The pixel layer whose pixels are compared where not `all_layers`; the background where
    /// none is named.
    pub layer: Option<&'a str>,
    pub antialias: bool,
}

/// The scale that an output of `output` pixels is compared at: 1, or the largest power of 2
/// under it at which it has at most [`MOST_PIXELS`].
pub(super) fn scale_for(output: (u32, u32)) -> f64 {
    let mut scale = 1.0;
    loop {
        let grid = geometry::grid(output, scale);
        if u64::from(grid.0) * u64::from(grid.1) <= MOST_PIXELS || scale < 1e-9 {
            return scale;
        }
        scale /= 2.0;
    }
}

/// The mask over the picture of what `click` finds on the current version of `photo`, drawn with
/// `drawer` where it compares the photo as shown.
///
/// # Errors
/// The layer named is not there or no pixel layer (`missing`, `layer`); a set is not in the store
/// (`missing_pixels`); the photo cannot be read (`-32002`) or drawn (`-32004`).
pub(super) fn selected(
    store: &Store,
    drawer: &mut Drawer,
    project: &Project,
    photo: &str,
    placement: &Placement,
    click: &Click<'_>,
) -> Result<Plane<u8>, Fault> {
    let output = placement.framing.output;
    let scale = scale_for(output);
    let grid = geometry::grid(output, scale);
    let Some(seed) = seed_of(click.at, scale, grid) else {
        // A click off the photo finds nothing.
        return Ok(Plane::new(placement.picture.0, placement.picture.1, 0));
    };
    let key = drawer.wand_key(project, photo, grid, click.all_layers, click.layer)?;
    let colours = if let Some((_, kept)) = drawer.wand.as_ref().filter(|(kept, _)| *kept == key) {
        Arc::clone(kept)
    } else {
        drawer.wand = None;
        let made = Arc::new(if click.all_layers {
            shown(drawer, project, photo, scale, grid)?
        } else {
            own(store, drawer, project, photo, placement, click.layer, scale)?
        });
        drawer.wand = Some((key, Arc::clone(&made)));
        made
    };
    super::check_owner()?;
    let found = region(
        &colours,
        seed,
        click.tolerance,
        click.contiguous,
        click.antialias,
    );
    drop(colours);
    super::check_owner()?;
    Ok(to_picture(&found, placement, scale, click.antialias))
}

/// The pixel of a grid of `grid` pixels, the output made `scale` times as large, that the output
/// point `at` is in; none off it.
fn seed_of(at: [f64; 2], scale: f64, grid: (u32, u32)) -> Option<(u32, u32)> {
    let (x, y) = ((at[0] * scale).floor(), (at[1] * scale).floor());
    let inside = (0.0..f64::from(grid.0)).contains(&x) && (0.0..f64::from(grid.1)).contains(&y);
    inside.then(|| (held(x, grid.0), held(y, grid.1)))
}

/// What is like the pixel `seed` of `colours` (R, G, B and alpha as bytes): where no value of a
/// pixel is more than `tolerance` from the seed's, only those joined to it side by side where
/// `contiguous`, 255 found and 0 not; its edge a ramp of a pixel where `antialias`.
pub(super) fn region(
    colours: &Plane<[u8; 4]>,
    seed: (u32, u32),
    tolerance: u8,
    contiguous: bool,
    antialias: bool,
) -> Plane<u8> {
    let like = colours.at(seed.0, seed.1);
    let similar = |x: u32, y: u32| -> u8 {
        let far = colours
            .at(x, y)
            .into_iter()
            .zip(like)
            .map(|(value, seeded)| value.abs_diff(seeded))
            .max()
            .unwrap_or(0);
        if far <= tolerance {
            255
        } else {
            0
        }
    };
    let flooded = raster::flood(colours.width, colours.height, seed, &similar, contiguous);
    if antialias {
        raster::feather(&flooded, 1.0)
    } else {
        flooded
    }
}

/// `found`, a mask of the output made `scale` times as large, taken to the picture of
/// `placement`: each pixel of the picture takes the value of the pixel of the grid that its
/// centre is drawn at, between them bilinearly where `smooth`; 0 off the output.
pub(super) fn to_picture(
    found: &Plane<u8>,
    placement: &Placement,
    scale: f64,
    smooth: bool,
) -> Plane<u8> {
    let (width, height) = placement.picture;
    let (across, down) = placement.grown_axes();
    let mut mask = Plane::new(width, height, 0_u8);
    for (y, row) in (0_u32..).zip(&down) {
        for (x, column) in (0_u32..).zip(&across) {
            let (u, v) = placement.output_of_grown((*column, *row));
            let (u, v) = (u * scale, v * scale);
            *mask.at_mut(x, y) = if smooth {
                byte(bilinear_u8(found, (0, 0), u - 0.5, v - 0.5))
            } else {
                found.get(whole(u.floor()), whole(v.floor())).unwrap_or(0)
            };
        }
    }
    mask
}

/// The photo as it is shown, `scale` times as large (a grid of `grid` pixels), as bytes: drawn in
/// tiles of [`geometry::TILE`] pixels at most.
fn shown(
    drawer: &mut Drawer,
    project: &Project,
    photo: &str,
    scale: f64,
    grid: (u32, u32),
) -> Result<Plane<[u8; 4]>, Fault> {
    let edge = geometry::TILE.min(most_texture(drawer));
    let mut colours = Plane::new(grid.0, grid.1, [0_u8; 4]);
    for area in areas(grid, edge) {
        super::check_owner()?;
        let floats = drawer.draw_area(project, photo, scale, Output::Shown, area)?;
        put(&mut colours, area, &floats, |pixel| pixel.map(unit_byte));
    }
    Ok(colours)
}

/// `floats`, R, G, B and alpha of each pixel of `area` row after row, put into `plane` at the
/// place of `area`, each pixel made what `each` makes of it.
pub(super) fn put<T: Copy>(
    plane: &mut Plane<T>,
    area: Area,
    floats: &[f32],
    each: impl Fn([f32; 4]) -> T,
) {
    let wide = plane.width as usize;
    let line = (area.width as usize * 4).max(4);
    for (row, values) in floats.chunks(line).enumerate() {
        let start = (area.y as usize + row) * wide + area.x as usize;
        for (column, pixel) in values.as_chunks::<4>().0.iter().enumerate() {
            if let Some(into) = plane.data.get_mut(start + column) {
                *into = each(*pixel);
            }
        }
    }
}

/// The pixels of the pixel layer `layer` of the current version of `photo` (the background where
/// none is named) under the output made `scale` times as large, as display values in bytes, with
/// their alpha.
fn own(
    store: &Store,
    drawer: &mut Drawer,
    project: &Project,
    photo: &str,
    placement: &Placement,
    layer: Option<&str>,
    scale: f64,
) -> Result<Plane<[u8; 4]>, Fault> {
    let look = current_look(project, photo)?;
    let source = layer.map(|id| pixels_of(store, look, id)).transpose()?;
    let grid = geometry::grid(placement.framing.output, scale);
    let mut colours = Plane::new(grid.0, grid.1, [0_u8; 4]);
    for block in blocks(grid, BLOCK) {
        super::check_owner()?;
        let Some(on_picture) = placement.picture_rect(block, scale) else {
            continue;
        };
        if let Some((set, back)) = &source {
            let Some(rect) = rect_through(back, on_picture, (set.width, set.height)) else {
                continue;
            };
            let samples = read_rgba(store, set, rect, 0).map_err(|error| pixels_fault(&error))?;
            fill(&mut colours, block, scale, placement, |at| {
                let (x, y) = back.apply(at);
                bilinear_rgba(&samples, (rect.x0, rect.y0), x - 0.5, y - 0.5)
            });
        } else {
            let mut parts = StackParts {
                store,
                drawer: &mut *drawer,
                project,
                photo,
                look,
            };
            let rect = on_picture.rect();
            let samples = stack::composite_until(&mut parts, 0, rect, 0)?;
            fill(&mut colours, block, scale, placement, |at| {
                bilinear_rgba(&samples, (rect.x0, rect.y0), at.0 - 0.5, at.1 - 0.5)
            });
        }
    }
    Ok(colours)
}

/// The set of the pixel layer `id` of `look`, and the inverse of its transform: from the picture
/// to its pixels.
///
/// # Errors
/// There is no such layer (`missing`), or it is no pixel layer (`layer`); its transform has no
/// inverse (`layer_transform`); its set is not in the store (`missing_pixels`).
fn pixels_of(store: &Store, look: &Look, id: &str) -> Result<(Arc<TileSet>, Affine), Fault> {
    let layer = layer_of(look, id)?;
    let LayerContent::Pixel {
        pixels, transform, ..
    } = &layer.content
    else {
        return Err(refused(
            "layer",
            format!("the wand compares the pixels of a pixel layer, and {id} is not one"),
        ));
    };
    let set = store
        .set(&digest_of(pixels)?)
        .map_err(|error| pixels_fault(&error))?;
    let back = transform.inverse().ok_or_else(|| {
        refused(
            "layer_transform",
            format!("the transform of layer {id} squashes it to nothing"),
        )
    })?;
    Ok((set, back))
}

/// The pixels of `block` of the grid (the output made `scale` times as large) of `colours`, each
/// what `sample` gives at the picture point that its centre is drawn at, as display values; off
/// the picture, nothing.
fn fill(
    colours: &mut Plane<[u8; 4]>,
    block: Block,
    scale: f64,
    placement: &Placement,
    sample: impl Fn((f64, f64)) -> [f32; 4],
) {
    let (width, height) = placement.picture;
    for y in block.y0..block.y1 {
        for x in block.x0..block.x1 {
            let output = [(f64::from(x) + 0.5) / scale, (f64::from(y) + 0.5) / scale];
            let at = placement.picture_of_output(output);
            let inside = (0.0..f64::from(width)).contains(&at[0])
                && (0.0..f64::from(height)).contains(&at[1]);
            *colours.at_mut(x, y) = if inside {
                display(sample((at[0], at[1])))
            } else {
                [0; 4]
            };
        }
    }
}

/// A sample of premultiplied linear BT.2020 as display values in bytes (`pictures::to_display`
/// of its straight colour), and its alpha.
fn display(sample: [f32; 4]) -> [u8; 4] {
    let alpha = sample[3];
    if alpha <= 0.0 {
        return [0; 4];
    }
    let shown =
        pictures::to_display([sample[0] / alpha, sample[1] / alpha, sample[2] / alpha, 1.0]);
    [
        unit_byte(shown[0]),
        unit_byte(shown[1]),
        unit_byte(shown[2]),
        unit_byte(alpha),
    ]
}
