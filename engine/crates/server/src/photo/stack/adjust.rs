//! An adjustment layer (spec §6.4 item 1, D2): its grade done to what is below it, by the
//! compositor, as the Color page does a node: a scene of one layer, the composite below, through
//! the input transform of photos (`Colouring::input`), the layer's grade made ready
//! (`Colouring::adjust_grade`, kept by photo, layer and grade) and back into the working space of
//! photos (`Colouring::working`), read back in half floats.
//!
//! The layer's picture is the composite's straight colours, opaque, so that the grade works on
//! colours and its alpha is kept. It is drawn upright, turned and mirrored as its media puts it
//! upright, as a part of the whole picture (`Compositor::set_part`) placed as `geometry::place`
//! places a part of a photo under a frame of no turns, flips, straightening or crop: its windows
//! are put on the upright picture and its neighbourhoods reach as far as on the whole, and across
//! and down as the photo shows them. What is read back is turned back to the picture as it is
//! stored.

use std::sync::Arc;

use columbina_compose::{
    Composite, Crop, LayerColor, Part, Scene, SceneLayer, Source, Stage, Target, Transform,
    YuvCoding,
};
use columbina_media::{photo, Alpha, ColorRange, NativePicture, PictureFormat};
use columbina_model::grade::Grade;
use columbina_pixels::Plane;

use super::cache::size_of;
use super::compose::{by_rows, Place};
use super::{Shape, StackParts};
use crate::probe::drawing;
use crate::rpc::Fault;

/// The rows of the frame that the reach of a neighbourhood is said in
/// (`columbina_compose::color::REFERENCE_HEIGHT`).
const REFERENCE: f64 = 1080.0;

/// Where `place` lies in the whole picture of `shape` as it is shown upright, as the compositor
/// draws a part of it (`columbina_compose::Part`), and as `geometry::place` makes it of a part of
/// a picture whose frame changes nothing.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "pixels of a level, and a ratio of sizes"
)]
pub(super) fn part_of(shape: Shape, place: Place) -> Part {
    let factor = f64::from(place.level.min(30)).exp2();
    let stored = (
        f64::from(shape.picture.0.max(1)),
        f64::from(shape.picture.1.max(1)),
    );
    let rect = place.rect;
    let corners = [
        shape
            .upright
            .apply((rect.x0 as f64 * factor, rect.y0 as f64 * factor), stored),
        shape
            .upright
            .apply((rect.x1 as f64 * factor, rect.y1 as f64 * factor), stored),
    ];
    let upright = shape.upright.size(stored);
    let left = corners[0].0.min(corners[1].0);
    let top = corners[0].1.min(corners[1].1);
    let across = (corners[0].0 - corners[1].0).abs().max(factor);
    let down = (corners[0].1 - corners[1].1).abs().max(factor);
    Part {
        within: [
            left / upright.0,
            top / upright.1,
            across / upright.0,
            down / upright.1,
        ],
        turns: 0,
        flip_horizontal: false,
        flip_vertical: false,
        upright,
        units: (stored.0.min(stored.1) / REFERENCE / factor) as f32,
    }
}

/// The straight colours of `c` (premultiplied) as an opaque picture of half floats, as the
/// compositor draws one, mirrored where `mirrored` is.
fn straight_picture(c: &Plane<[f32; 4]>, mirrored: bool) -> NativePicture {
    let (width, height) = (c.width.max(1), c.height.max(1));
    let stride = (width as usize * 8).next_multiple_of(64);
    let mut luma = vec![0_u8; stride * height as usize];
    let across = c.width as usize;
    let one = photo::half(1.0);
    by_rows(&mut luma, stride, |row, line| {
        for (column, bytes) in line
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .enumerate()
            .take(across)
        {
            let sample = c
                .data
                .get(row * across + column)
                .copied()
                .unwrap_or([0.0; 4]);
            let alpha = sample[3];
            let colour = |value: f32| {
                if alpha > 0.0 {
                    photo::half(value / alpha)
                } else {
                    0
                }
            };
            let halves = [colour(sample[0]), colour(sample[1]), colour(sample[2]), one];
            for (pair, half) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(halves) {
                *pair = half.to_le_bytes();
            }
        }
    });
    NativePicture {
        frame: 0,
        width,
        height,
        format: PictureFormat::RgbaF16,
        bits: 16,
        range: ColorRange::Full,
        alpha: Alpha::Opaque,
        luma,
        luma_stride: stride,
        mirrored,
        ..NativePicture::default()
    }
}

/// Where each pixel of a plane of `size` as it is stored is in it turned upright by `shape`: the
/// place of its pixel in the upright plane, row after row.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a pixel of a plane, held to it"
)]
fn upright_places(shape: Shape, size: (u32, u32)) -> Vec<usize> {
    let (width, height) = size;
    let (across, down) = shape.upright.size(size);
    let plane = (f64::from(width), f64::from(height));
    let mut places = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let up = shape
                .upright
                .apply((f64::from(x) + 0.5, f64::from(y) + 0.5), plane);
            let column = (up.0.floor().max(0.0) as u32).min(across.saturating_sub(1));
            let row = (up.1.floor().max(0.0) as u32).min(down.saturating_sub(1));
            places.push(row as usize * across as usize + column as usize);
        }
    }
    places
}

/// What adjustment layer `layer` (of grade `grade`) of the version of `parts` makes of `c`, the
/// composite below it over `place`: premultiplied, of its size and alpha; none where its grade
/// changes nothing or there is nothing to grade.
///
/// # Errors
/// The colour of the project cannot be made ready, or the card cannot draw the grade (`-32004`,
/// `draw`).
pub(super) fn adjusted(
    parts: &mut StackParts<'_>,
    layer: &str,
    grade: &Grade,
    c: &Plane<[f32; 4]>,
    place: Place,
    shape: Shape,
) -> Result<Option<Plane<[f32; 4]>>, Fault> {
    let (width, height) = size_of(place.rect);
    if grade.nodes.is_empty() || width == 0 || height == 0 || c.width != width || c.height != height
    {
        return Ok(None);
    }
    let gpu = Arc::clone(parts.drawer.gpu());
    parts.drawer.colouring_mut().update(&gpu, parts.project)?;
    let Some(prepared) = parts
        .drawer
        .colouring_mut()
        .adjust_grade(parts.photo, layer, grade)
    else {
        return Ok(None);
    };
    let picture = Arc::new(straight_picture(c, shape.upright.mirror));
    let (across, down) = shape.upright.size((width, height));
    let colouring = parts.drawer.colouring();
    let input = colouring.input().to_vec();
    let working = colouring.working().to_vec();
    let luma = colouring.luma();
    let scene = Scene {
        width: across,
        height: down,
        layers: vec![SceneLayer {
            color: LayerColor {
                coding: YuvCoding::of_native(&picture),
                input: Stage { ops: input },
                grade: Stage {
                    ops: prepared.ops_at(0.0).collect(),
                },
                unclamped: true,
            },
            source: Source::Picture(picture, shape.upright.degrees()),
            transform: Transform::NONE,
            opacity: 1.0,
            crop: Crop::NONE,
            composite: Composite::Normal,
        }],
        output: Stage { ops: working },
        luma,
        ..Scene::default()
    };
    let target =
        Target::preview(&gpu, across, down).map_err(|error| drawing(&error.to_string()))?;
    let compositor = parts.drawer.compositor();
    compositor.set_part(Some(part_of(shape, place)));
    let rendered = compositor.render(&scene, &target);
    compositor.set_part(None);
    rendered.map_err(|error| drawing(&error.to_string()))?;
    let halves = target
        .read_halves()
        .map_err(|error| drawing(&error.to_string()))?;
    let places = upright_places(shape, (width, height));
    let mut result = Plane::new(width, height, [0.0_f32; 4]);
    let wide = width as usize;
    by_rows(&mut result.data, wide, |row, line| {
        for (column, pixel) in line.iter_mut().enumerate() {
            let at = row * wide + column;
            let alpha = c.data.get(at).map_or(0.0, |sample| sample[3]);
            let shown = places.get(at).copied().unwrap_or(0);
            let value = |channel: usize| {
                halves
                    .get(shown * 4 + channel)
                    .map_or(0.0, |half| photo::float_of_half(*half))
            };
            *pixel = [value(0) * alpha, value(1) * alpha, value(2) * alpha, alpha];
        }
    });
    Ok(Some(result))
}
