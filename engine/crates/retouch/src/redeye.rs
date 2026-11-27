//! Red eye (spec §9.6): the red pupil within a box, found by its colour, grown, and made a dark
//! grey of its own luma.
//!
//! Within the box (the box dragged, or the tool's square of 3 % of the photo's short side about
//! the click) a pixel is red where its display colour has `r > 0.1` and `r / (g + b + ε) > 1.5`.
//! Of the 8-connected regions of red pixels, the one nearest the box's centre is the pupil (by
//! the nearest of its pixels; of two as near, the larger, then the first). It is grown by
//! `pupil` times its radius (that of a disc of its area), and within it each linear pixel keeps
//! its luma times `1 − darken` and loses its chroma, its edge feathered over one pixel.

use std::cmp::Ordering;
use std::f32::consts::PI;

use crate::{distance_squared, luma, regions, same_size, Plane};

/// A pixel is red where its red is more than this times its green and blue (and ε).
pub const REDNESS: f32 = 1.5;

/// The least red, of display values, of a red pixel.
pub const LEAST_RED: f32 = 0.1;

/// ε of the redness, which keeps it from dividing by nothing.
pub const EPSILON: f32 = 1e-3;

/// How wide the feathered edge of the pupil is, in pixels.
pub const FEATHER: f32 = 1.0;

/// The red eye within `rect` (`[x0, y0, x1, y1]`, exclusive at the end, cut to the plane)
/// corrected: found in `display` (display values, the colour of each pixel as it is shown) and
/// corrected in `linear` (premultiplied linear Rec.2020, of the same pixels), whose pixels
/// within the grown pupil become `(1 − darken)` times their luma, grey, the alpha kept. The
/// mask of what was corrected (of the plane's size, 255 within the pupil, falling to 0 over
/// [`FEATHER`]); none, and nothing changed, where the box holds no red pixel or the two planes
/// are not of one size.
#[must_use]
pub fn correct(
    display: &Plane<[f32; 4]>,
    linear: &mut Plane<[f32; 4]>,
    rect: [u32; 4],
    pupil: f32,
    darken: f32,
) -> Option<Plane<u8>> {
    if !same_size(display, linear) {
        return None;
    }
    let (width, height) = (display.width as usize, display.height as usize);
    let [x0, y0, x1, y1] = [
        rect[0].min(display.width),
        rect[1].min(display.height),
        rect[2].min(display.width),
        rect[3].min(display.height),
    ]
    .map(|side| side as usize);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let box_width = x1 - x0;
    let red: Vec<bool> = (0..box_width * (y1 - y0))
        .map(|i| is_red(display.data[(y0 + i / box_width) * width + x0 + i % box_width]))
        .collect();
    let found = regions(&red, box_width, y1 - y0);
    let centre = (0.5 * box_width as f32, 0.5 * (y1 - y0) as f32);
    let region = nearest(&found, box_width, centre)?;
    let pixels: Vec<(usize, usize)> = region
        .iter()
        .map(|&p| (x0 + p % box_width, y0 + p / box_width))
        .collect();
    let grow = pupil.max(0.0) * (pixels.len() as f32 / PI).sqrt();
    let margin = (grow + FEATHER).ceil() as usize + 1;
    let (left, top, right, bottom) = pixels.iter().fold(
        (usize::MAX, usize::MAX, 0, 0),
        |(left, top, right, bottom), &(x, y)| {
            (left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1))
        },
    );
    let (wx0, wy0) = (left.saturating_sub(margin), top.saturating_sub(margin));
    let (wx1, wy1) = ((right + margin).min(width), (bottom + margin).min(height));
    let window_width = wx1 - wx0;
    let mut seeds = vec![false; window_width * (wy1 - wy0)];
    for &(x, y) in &pixels {
        seeds[(y - wy0) * window_width + x - wx0] = true;
    }
    let kept = 1.0 - darken.clamp(0.0, 1.0);
    let mut mask = Plane {
        width: display.width,
        height: display.height,
        data: vec![0_u8; width * height],
    };
    for (i, &squared) in distance_squared(&seeds, window_width, wy1 - wy0)
        .iter()
        .enumerate()
    {
        let weight = ((grow + FEATHER - squared.sqrt()) / FEATHER).clamp(0.0, 1.0);
        if weight <= 0.0 {
            continue;
        }
        let at = (wy0 + i / window_width) * width + wx0 + i % window_width;
        mask.data[at] = (255.0 * weight).round() as u8;
        let pixel = &mut linear.data[at];
        let grey = luma(*pixel) * kept;
        // So written, a weight of 1 gives the grey itself to the bit.
        for value in &mut pixel[..3] {
            *value = (1.0 - weight) * *value + weight * grey;
        }
    }
    Some(mask)
}

/// Whether a pixel of display values is red.
fn is_red(pixel: [f32; 4]) -> bool {
    let [r, g, b, _] = pixel;
    let rest = g + b + EPSILON;
    r > LEAST_RED && rest > 0.0 && r / rest > REDNESS
}

/// Of `regions` (samples of a box `width` wide), the one nearest `centre` (in the box's pixels):
/// by the squared distance of the nearest of its pixel centres; of equals, the larger, then the
/// first.
fn nearest(regions: &[Vec<usize>], width: usize, centre: (f32, f32)) -> Option<&[usize]> {
    let mut best: Option<(f32, &[usize])> = None;
    for region in regions {
        let distance = region
            .iter()
            .map(|&p| {
                let (x, y) = ((p % width) as f32 + 0.5, (p / width) as f32 + 0.5);
                (x - centre.0).powi(2) + (y - centre.1).powi(2)
            })
            .fold(f32::INFINITY, f32::min);
        let better = best.is_none_or(|(nearest, chosen)| match distance.total_cmp(&nearest) {
            Ordering::Less => true,
            Ordering::Equal => region.len() > chosen.len(),
            Ordering::Greater => false,
        });
        if better {
            best = Some((distance, region.as_slice()));
        }
    }
    best.map(|(_, region)| region)
}
