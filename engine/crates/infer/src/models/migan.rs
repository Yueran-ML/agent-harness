//! MI-GAN (`migan_pipeline_v2.onnx`, §12.6.5): the holes of a picture filled with what is
//! likely to be behind them.
//!
//! The pipeline takes `image` `[1, 3, H, W]` of bytes (RGB) and `mask` `[1, 1, H, W]` of bytes,
//! 255 where the picture is known and 0 in the hole (only those two); it gives `result`
//! `[1, 3, H, W]` of bytes. It crops, resizes to 512 and blends by itself. It is called once for
//! each part of the hole ([`components`]: its 8-connected components, those nearer each other
//! than [`APART`] together), on a crop about the part ([`crop_of`]) shrunk by a power of two
//! where it is longer than [`LONGEST`] ([`shrink_of`]) and grown back bicubically; what it makes
//! is laid into the part alone, every other pixel left as it was. The seams are the server's
//! (the Laplace correction of §9.2).

use clavilux_pixels::Plane;

use super::letterbox::cut;
use super::{at, broken, bytes, pixel_at, Run};
use crate::error::InferError;
use crate::tensor::{Input, Output};

/// Parts of a hole farther apart than this, in pixels, are filled apart.
pub const APART: u32 = 128;

/// How much a crop is grown about its part on each side, in pixels.
pub const MARGIN: u32 = 128;

/// The least side of a crop (as far as the picture goes).
pub const SMALLEST: u32 = 512;

/// The longest side that the pipeline is given; a longer crop is shrunk by a power of two.
pub const LONGEST: u32 = 2048;

/// The bytes of the mask that the pipeline is given.
const KNOWN: u8 = 255;
const HOLE: u8 = 0;

/// A part of a hole: the box about it (x0, y0, x1, y1, the ends left out) and its pixels (their
/// places in the picture, row by row in each of the 8-connected components that it joins).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub bounds: [u32; 4],
    pub pixels: Vec<usize>,
}

/// `picture_u8` with the pixels of `hole` (where it is not 0) filled by MI-GAN, every other
/// pixel as it was: one run for each part of [`components`].
///
/// # Errors
/// What a run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where its
/// output is not of the size that it was given, or where the hole is not of the picture's size.
pub fn fill(
    picture_u8: &Plane<[u8; 3]>,
    hole: &Plane<u8>,
    run: Run<'_>,
) -> Result<Plane<[u8; 3]>, InferError> {
    let parts = components(hole);
    fill_parts(
        picture_u8,
        hole,
        parts.iter().map(|part| {
            (
                crop_of(part.bounds, hole.width, hole.height),
                part.pixels.as_slice(),
            )
        }),
        run,
    )
}

/// Inpaint the very crops for which the caller has prepared image data.
///
/// # Errors
/// As for [`fill`].
pub fn fill_parts<'a>(
    picture_u8: &Plane<[u8; 3]>,
    hole: &Plane<u8>,
    parts: impl Iterator<Item = ([u32; 4], &'a [usize])>,
    run: Run<'_>,
) -> Result<Plane<[u8; 3]>, InferError> {
    let (width, height) = (picture_u8.width, picture_u8.height);
    if hole.width != width || hole.height != height {
        return Err(broken(format!(
            "a hole of {} × {} pixels for a picture of {width} × {height}",
            hole.width, hole.height
        )));
    }
    let mut filled = picture_u8.clone();
    for (crop, pixels) in parts {
        if crop[2] == 0
            || crop[3] == 0
            || crop[0].saturating_add(crop[2]) > width
            || crop[1].saturating_add(crop[3]) > height
        {
            return Err(broken("invalid inpainting crop".into()));
        }
        let (result, factor) = made(picture_u8, hole, crop, run)?;
        for &index in pixels {
            let (x, y) = pixel_at(index, width);
            if index >= filled.data.len()
                || x < crop[0]
                || y < crop[1]
                || x - crop[0] >= crop[2]
                || y - crop[1] >= crop[3]
            {
                return Err(broken("pixel outside inpainting crop".into()));
            }
            filled.data[index] = sample_of(&result, factor, x - crop[0], y - crop[1]);
        }
    }
    Ok(filled)
}

/// The parts of `hole` (its pixels that are not 0) that are filled apart: its 8-connected
/// components, those whose boxes are nearer each other than [`APART`] pixels taken together;
/// in the order of their first pixels.
#[must_use]
pub fn components(hole: &Plane<u8>) -> Vec<Component> {
    planned(hole, &crate::Cancel::new()).unwrap_or_default()
}

/// Group nearby components, returning none on cancellation.
#[must_use]
pub fn planned(hole: &Plane<u8>, cancel: &crate::Cancel) -> Option<Vec<Component>> {
    // A cell diagonal is strictly less than APART. All boxes touching it
    // belong together, so only one witness is needed per pair of cells.
    const CELL: u32 = APART / 2;
    let alone = connected(hole, cancel)?;
    let count = alone.len();
    let mut parent: Vec<usize> = (0..count).collect();
    let mut grid = std::collections::BTreeMap::<(u32, u32), Vec<usize>>::new();
    for (i, part) in alone.iter().enumerate() {
        if cancel.is_cancelled() {
            return None;
        }
        let [x0, y0, x1, y1] = part.bounds;
        for y in y0 / CELL..=(y1 - 1) / CELL {
            for x in x0 / CELL..=(x1 - 1) / CELL {
                let cell = grid.entry((x, y)).or_default();
                if let Some(&first) = cell.first() {
                    join(&mut parent, i, first);
                }
                cell.push(i);
            }
        }
    }
    for (&(x, y), cell) in &grid {
        if cancel.is_cancelled() {
            return None;
        }
        for yy in y.saturating_sub(3)..=y + 3 {
            for xx in x.saturating_sub(3)..=x + 3 {
                if (xx, yy) <= (x, y) {
                    continue;
                }
                let Some(other) = grid.get(&(xx, yy)) else {
                    continue;
                };
                if root(&mut parent, cell[0]) == root(&mut parent, other[0]) {
                    continue;
                }
                for &a in cell {
                    if cancel.is_cancelled() {
                        return None;
                    }
                    if other
                        .iter()
                        .any(|&b| gap(alone[a].bounds, alone[b].bounds) <= APART as f32)
                    {
                        join(&mut parent, a, other[0]);
                        break;
                    }
                }
            }
        }
    }
    let mut members: Vec<Vec<Component>> = (0..count).map(|_| Vec::new()).collect();
    for (index, component) in alone.into_iter().enumerate() {
        let group = root(&mut parent, index);
        members[group].push(component);
    }
    Some(members.into_iter().filter_map(merged).collect())
}

/// The crop that a part whose box is `bounds` is filled in (§12.6.5): the box grown by
/// [`MARGIN`] on each side, at least [`SMALLEST`] each way (as far as the picture goes), inside
/// a picture of `width` × `height`: x, y, width and height.
#[must_use]
pub fn crop_of(bounds: [u32; 4], width: u32, height: u32) -> [u32; 4] {
    let (x, wide) = span_of(bounds[0], bounds[2], width);
    let (y, tall) = span_of(bounds[1], bounds[3], height);
    [x, y, wide, tall]
}

/// The power of two that a crop of `width` × `height` is shrunk by before the pipeline is
/// given it, so that its long side is at most [`LONGEST`].
#[must_use]
pub fn shrink_of(width: u32, height: u32) -> u32 {
    let long = width.max(height);
    let mut factor = 1;
    while long.div_ceil(factor) > LONGEST {
        factor *= 2;
    }
    factor
}

/// The 8-connected components of the pixels of `hole` that are not 0, in the order of their
/// first pixels.
fn connected(hole: &Plane<u8>, cancel: &crate::Cancel) -> Option<Vec<Component>> {
    let (width, height) = (hole.width, hole.height);
    let mut seen = vec![false; hole.data.len()];
    let mut found = Vec::new();
    for (start, &value) in hole.data.iter().enumerate() {
        if start % 8192 == 0 && cancel.is_cancelled() {
            return None;
        }
        if value == 0 || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let mut pixels = Vec::new();
        let mut bounds = [u32::MAX, u32::MAX, 0, 0];
        while let Some(index) = stack.pop() {
            if pixels.len() % 8192 == 0 && cancel.is_cancelled() {
                return None;
            }
            pixels.push(index);
            let (x, y) = pixel_at(index, width);
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x + 1),
                bounds[3].max(y + 1),
            ];
            for (nx, ny) in around(x, y, width, height) {
                let next = at(width, nx, ny);
                if hole.data[next] != 0 && !seen[next] {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        pixels.sort_unstable();
        found.push(Component { bounds, pixels });
    }
    Some(found)
}

/// The eight neighbours of (x, y) inside a plane of `width` × `height`.
fn around(x: u32, y: u32, width: u32, height: u32) -> impl Iterator<Item = (u32, u32)> {
    let (left, up) = (x.wrapping_sub(1), y.wrapping_sub(1));
    [
        (left, up),
        (x, up),
        (x + 1, up),
        (left, y),
        (x + 1, y),
        (left, y + 1),
        (x, y + 1),
        (x + 1, y + 1),
    ]
    .into_iter()
    .filter(move |&(nx, ny)| nx < width && ny < height)
}

/// How far apart two boxes (x0, y0, x1, y1, the ends left out) are: the distance across the
/// columns and the rows that lie between them; 0 where they overlap or touch.
fn gap(a: [u32; 4], b: [u32; 4]) -> f32 {
    let across = a[0].max(b[0]).saturating_sub(a[2].min(b[2]));
    let down = a[1].max(b[1]).saturating_sub(a[3].min(b[3]));
    (across as f32).hypot(down as f32)
}

/// The root of `index` among the parts joined (the least index of its group).
fn root(parent: &mut [usize], index: usize) -> usize {
    let mut index = index;
    while parent[index] != index {
        parent[index] = parent[parent[index]];
        index = parent[index];
    }
    index
}

/// The groups of `a` and of `b` made one, under the lesser root.
fn join(parent: &mut [usize], a: usize, b: usize) {
    let (first, second) = (root(parent, a), root(parent, b));
    parent[first.max(second)] = first.min(second);
}

/// The components of one group made one part.
fn merged(members: Vec<Component>) -> Option<Component> {
    members.into_iter().reduce(|mut part, other| {
        part.bounds = [
            part.bounds[0].min(other.bounds[0]),
            part.bounds[1].min(other.bounds[1]),
            part.bounds[2].max(other.bounds[2]),
            part.bounds[3].max(other.bounds[3]),
        ];
        part.pixels.extend(other.pixels);
        part
    })
}

/// The start and the length of a crop along a side of `length` about a part from `start` to
/// `end` (left out).
fn span_of(start: u32, end: u32, length: u32) -> (u32, u32) {
    let mut from = start.saturating_sub(MARGIN);
    let mut to = end.saturating_add(MARGIN).min(length);
    let wanted = SMALLEST.min(length);
    if to - from < wanted {
        let lack = wanted - (to - from);
        let before = (lack / 2).min(from);
        from -= before;
        to = (to + (lack - before)).min(length);
        if to - from < wanted {
            from = to - wanted;
        }
    }
    (from, to - from)
}

/// What the pipeline makes of the crop `crop` of `picture` with every pixel of `hole` in it to
/// be filled: its result at the size that it was given, and the power of two that the crop was
/// shrunk by for it.
fn made(
    picture: &Plane<[u8; 3]>,
    hole: &Plane<u8>,
    crop: [u32; 4],
    run: Run<'_>,
) -> Result<(Plane<[u8; 3]>, u32), InferError> {
    let factor = shrink_of(crop[2], crop[3]);
    let mut image = cut(picture, crop);
    let mut mask = cut(hole, crop);
    if factor > 1 {
        image = shrunk(&image, factor);
        mask = shrunk_mask(&mask, factor);
    }
    let outputs = run(vec![packed_image(&image), packed_mask(&mask)])?;
    Ok((unpacked(&outputs, image.width, image.height)?, factor))
}

/// The image as the pipeline takes it: `[1, 3, H, W]`, a plane of each colour in turn.
fn packed_image(image: &Plane<[u8; 3]>) -> Input {
    let pixels = image.data.len();
    let mut data = vec![0; 3 * pixels];
    for (index, pixel) in image.data.iter().enumerate() {
        for (channel, value) in pixel.iter().enumerate() {
            data[channel * pixels + index] = *value;
        }
    }
    Input::U8 {
        shape: vec![1, 3, image.height as usize, image.width as usize],
        data,
    }
}

/// The mask as the pipeline takes it: `[1, 1, H, W]`, [`KNOWN`] outside the hole and [`HOLE`]
/// in it.
fn packed_mask(mask: &Plane<u8>) -> Input {
    Input::U8 {
        shape: vec![1, 1, mask.height as usize, mask.width as usize],
        data: mask
            .data
            .iter()
            .map(|&value| if value == 0 { KNOWN } else { HOLE })
            .collect(),
    }
}

/// The pipeline's result, a plane of each colour in turn, made a picture of `width` ×
/// `height`.
fn unpacked(outputs: &[Output], width: u32, height: u32) -> Result<Plane<[u8; 3]>, InferError> {
    let pixels = width as usize * height as usize;
    let values = bytes(outputs, 3 * pixels, "the result of MI-GAN")?;
    let data = (0..pixels)
        .map(|index| {
            [
                values[index],
                values[pixels + index],
                values[2 * pixels + index],
            ]
        })
        .collect();
    Ok(Plane {
        width,
        height,
        data,
    })
}

/// `image` shrunk by `factor`: each pixel the rounded mean of the `factor` × `factor` pixels
/// that it covers (fewer at the right and bottom edges).
fn shrunk(image: &Plane<[u8; 3]>, factor: u32) -> Plane<[u8; 3]> {
    let (width, height) = (image.width.div_ceil(factor), image.height.div_ceil(factor));
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0_u32; 3];
            let mut count = 0_u32;
            for row in y * factor..((y + 1) * factor).min(image.height) {
                for column in x * factor..((x + 1) * factor).min(image.width) {
                    for (total, value) in
                        sum.iter_mut().zip(image.data[at(image.width, column, row)])
                    {
                        *total += u32::from(value);
                    }
                    count += 1;
                }
            }
            let count = count.max(1);
            data.push(sum.map(|total| ((total + count / 2) / count) as u8));
        }
    }
    Plane {
        width,
        height,
        data,
    }
}

/// `mask` shrunk by `factor`: a pixel of the hole wherever any pixel that it covers is.
fn shrunk_mask(mask: &Plane<u8>, factor: u32) -> Plane<u8> {
    let (width, height) = (mask.width.div_ceil(factor), mask.height.div_ceil(factor));
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let columns = x * factor..((x + 1) * factor).min(mask.width);
            let any = (y * factor..((y + 1) * factor).min(mask.height)).any(|row| {
                columns
                    .clone()
                    .any(|column| mask.data[at(mask.width, column, row)] != 0)
            });
            data.push(if any { 255 } else { 0 });
        }
    }
    Plane {
        width,
        height,
        data,
    }
}

/// The pixel (x, y) of the crop from the pipeline's result `made`, which is of the crop shrunk
/// by `factor`: itself where nothing was shrunk, else by Keys' bicubic (a = −0.5).
fn sample_of(made: &Plane<[u8; 3]>, factor: u32, x: u32, y: u32) -> [u8; 3] {
    if factor == 1 {
        return made.data[at(made.width, x.min(made.width - 1), y.min(made.height - 1))];
    }
    let scale = 1.0 / factor as f32;
    bicubic(
        made,
        (x as f32 + 0.5) * scale - 0.5,
        (y as f32 + 0.5) * scale - 0.5,
    )
}

/// `plane` sampled at (x, y) of its pixel centres by Keys' bicubic, the edge pixels beyond its
/// edges.
fn bicubic(plane: &Plane<[u8; 3]>, x: f32, y: f32) -> [u8; 3] {
    let (left, top) = (x.floor(), y.floor());
    let (across, down) = (weights(x - left), weights(y - top));
    let (width, height) = (i64::from(plane.width), i64::from(plane.height));
    let mut sum = [0.0_f32; 3];
    for (j, weight_y) in (-1_i64..=2).zip(down) {
        let row = (top as i64 + j).clamp(0, height - 1);
        for (i, weight_x) in (-1_i64..=2).zip(across) {
            let column = (left as i64 + i).clamp(0, width - 1);
            let pixel = plane.data[(row * width + column) as usize];
            for (total, value) in sum.iter_mut().zip(pixel) {
                *total += f32::from(value) * weight_x * weight_y;
            }
        }
    }
    sum.map(|value| value.round().clamp(0.0, 255.0) as u8)
}

/// The weights of the four samples about a point `t` (0..1) past the first of the middle two.
fn weights(t: f32) -> [f32; 4] {
    [keys(1.0 + t), keys(t), keys(1.0 - t), keys(2.0 - t)]
}

/// Keys' cubic kernel with a = −0.5 at `distance`.
fn keys(distance: f32) -> f32 {
    let d = distance.abs();
    if d < 1.0 {
        (1.5 * d - 2.5) * d * d + 1.0
    } else if d < 2.0 {
        ((-0.5 * d + 2.5) * d - 4.0) * d + 2.0
    } else {
        0.0
    }
}
