//! The parts of a picture (spec §12.6.4, §13.2.3): Selfie Multiclass on the picture at the level
//! whose long side is nearest 1024 (made 256 × 256 by the model's own code), and again on a part
//! of the picture about each person whose box is less than a third of the picture's long side,
//! laid over the whole's inside the person's box and less and less from there to the edges of
//! that part; each of the six parts (background, hair, body skin, face skin, clothes, others)
//! read at the corner samples of the cells of 4 pixels of the picture as it is stored, then
//! snapped to the picture's edges by the guided filter with the luma of the picture as its guide
//! (a radius of 8 cells, ε 1e-3), and made bytes 0..255: what `super::cache` stores as `r8` sets
//! of cell 4.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "places of the corner samples of a picture's cells, held within its grid"
)]

use columbina_infer::models::selfie;
use columbina_pixels::{Plane, Rect};
use columbina_retouch::filter;

use super::detect::{self, Pictures, Seen};
use super::{Failed, Runs, Steps, PARTS, PARTS_MODEL};

/// The parts, in the order of the model and of `columbina_model::photo_analysis::Parts`.
pub const COUNT: usize = 6;

/// The radius of the guided filter, in cells.
pub const RADIUS: u32 = 8;

/// The ε of the guided filter.
pub const EPSILON: f32 = 1e-3;

/// A person whose box's long side is less than this share of the picture's long side is looked
/// at again on a part of the picture about it.
pub const SMALL: f64 = 1.0 / 3.0;

/// How far the part about a small person reaches beyond its box on each side, as a share of the
/// box's long side.
const MARGIN: f64 = 0.25;

/// The long side of the part about a small person that the model is given, at most.
const PART_LONG: f64 = 512.0;

/// The six parts of the picture that `pictures` reads, `seen` being the whole of it at the level
/// whose long side is nearest 1024, and `people` the rectangles of its people (pixels of the
/// picture): the corner samples of its cells, guided by its luma, as bytes.
///
/// # Errors
/// A picture cannot be drawn (`picture`), the model cannot run (`model`), or the job is cancelled
/// (`cancelled`).
pub fn parts(
    pictures: &dyn Pictures,
    seen: &Seen,
    people: &[[f64; 4]],
    runs: &Runs<'_>,
    steps: &mut Steps<'_>,
) -> Result<[Plane<u8>; COUNT], Failed> {
    let size = pictures.size();
    let grid = detect::grid(size);
    let from = seen.picture_to_plane().ok_or_else(Failed::unmapped)?;
    let scores = selfie::parts(&seen.plane, runs.parts)
        .map_err(|error| Failed::of_model(PARTS_MODEL.id, &error))?;
    let mut planes = scores
        .each_ref()
        .map(|plane| detect::on_grid(plane, &from, grid));
    let long = f64::from(size.0.max(size.1));
    for person in people
        .iter()
        .filter(|person| person[2].max(person[3]) < SMALL * long)
    {
        steps.at(PARTS, 0.8)?;
        let Some(crop) = grown(*person, size) else {
            continue;
        };
        let extent = (crop.x1 - crop.x0).max(crop.y1 - crop.y0) as f64;
        let scale = (PART_LONG / extent).min(1.0);
        let near = pictures.part(crop, scale)?;
        let found = selfie::parts(&near.plane, runs.parts)
            .map_err(|error| Failed::of_model(PARTS_MODEL.id, &error))?;
        lay(&mut planes, &found, &near, crop, *person);
    }
    steps.at(PARTS, 0.9)?;
    let guide = guide(pictures, grid)?;
    Ok(planes.map(|plane| detect::bytes(&filter::guided(&guide, &plane, RADIUS, EPSILON))))
}

/// The luma of the picture at the corner samples of its cells (`grid` of them), read from the
/// picture at the level nearest that many samples.
fn guide(pictures: &dyn Pictures, grid: (u32, u32)) -> Result<Plane<f32>, Failed> {
    let seen = pictures.whole(grid.0.max(grid.1))?;
    let from = seen.picture_to_plane().ok_or_else(Failed::unmapped)?;
    Ok(detect::on_grid(&detect::luma(&seen.plane), &from, grid))
}

/// The part of a picture of `picture` pixels about the box of a person (x, y, width, height):
/// the box grown by [`MARGIN`] of its long side on each side, in whole pixels, held within the
/// picture; none where nothing is left.
fn grown(person: [f64; 4], picture: (u32, u32)) -> Option<Rect> {
    let margin = person[2].max(person[3]) * MARGIN;
    let x0 = (person[0] - margin).floor().max(0.0);
    let y0 = (person[1] - margin).floor().max(0.0);
    let x1 = (person[0] + person[2] + margin)
        .ceil()
        .min(f64::from(picture.0));
    let y1 = (person[1] + person[3] + margin)
        .ceil()
        .min(f64::from(picture.1));
    let usable = [x0, y0, x1, y1].iter().all(|value| value.is_finite());
    (usable && x1 > x0 && y1 > y0).then_some(Rect {
        x0: x0 as i64,
        y0: y0 as i64,
        x1: x1 as i64,
        y1: y1 as i64,
    })
}

/// The parts `found` of the part `crop` of the picture (drawn as `seen`) laid over `planes`,
/// the corner samples of the picture's cells: each sample inside the crop takes them by a weight
/// of 1 inside the person's box (x, y, width, height), falling to 0 at the crop's edges.
fn lay(
    planes: &mut [Plane<f32>; COUNT],
    found: &[Plane<f32>; COUNT],
    seen: &Seen,
    crop: Rect,
    person: [f64; 4],
) {
    let Some(from) = seen.picture_to_plane() else {
        return;
    };
    let cell = f64::from(detect::CELL);
    let (width, height) = (planes[0].width, planes[0].height);
    if width == 0 || height == 0 {
        return;
    }
    let across = [crop.x0 as f64, crop.x1 as f64];
    let down = [crop.y0 as f64, crop.y1 as f64];
    let inner_across = [person[0], person[0] + person[2]];
    let inner_down = [person[1], person[1] + person[3]];
    let first = |start: f64, count: u32| ((start / cell).ceil().max(0.0) as u32).min(count - 1);
    let last = |end: f64, count: u32| ((end / cell).floor().max(0.0) as u32).min(count - 1);
    for j in first(down[0], height)..=last(down[1], height) {
        let y = f64::from(j) * cell;
        let weight_down = ramp(y, down, inner_down);
        if weight_down <= 0.0 {
            continue;
        }
        for i in first(across[0], width)..=last(across[1], width) {
            let x = f64::from(i) * cell;
            let weight = (ramp(x, across, inner_across) * weight_down) as f32;
            if weight <= 0.0 {
                continue;
            }
            let at = from.apply((x, y));
            for (plane, part) in planes.iter_mut().zip(found) {
                let value = plane.at_mut(i, j);
                *value += (detect::bilinear(part, at) - *value) * weight;
            }
        }
    }
}

/// 1 inside `inner`, falling straight to 0 at the ends of `outer` (each a span from..to), at
/// `place`; 0 outside `outer`.
fn ramp(place: f64, outer: [f64; 2], inner: [f64; 2]) -> f64 {
    if place < outer[0] || place > outer[1] {
        return 0.0;
    }
    let rise = if inner[0] > outer[0] {
        (place - outer[0]) / (inner[0] - outer[0])
    } else {
        1.0
    };
    let fall = if outer[1] > inner[1] {
        (outer[1] - place) / (outer[1] - inner[1])
    } else {
        1.0
    };
    rise.min(fall).clamp(0.0, 1.0)
}
