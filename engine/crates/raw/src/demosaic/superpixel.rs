//! A pixel of each period of the pattern.

use crate::mosaic::{Developed, Plane};

/// A plane at half its width and half its height (the halves rounded down: a last odd column
/// or row is left out): each pixel is the four sites of one period of the pattern, its red
/// the red site, its blue the blue one, its green the mean of the two green ones. Nothing is
/// read beyond the four, so that there is nothing to say of the edges. The three colours of a
/// pixel are of places half a site apart, which a picture of half the size does not show.
#[must_use]
pub fn superpixel(plane: &Plane) -> Developed {
    let (width, height) = (plane.width / 2, plane.height / 2);
    let sites = plane.cfa.sites();
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let mut sums = [0.0_f32; 3];
            for (site, channel) in sites.iter().enumerate() {
                let at = (y * 2 + site / 2) * plane.width + x * 2 + site % 2;
                sums[channel.index()] += plane.values[at];
            }
            pixels.push([sums[0], sums[1] / 2.0, sums[2]]);
        }
    }
    Developed {
        width,
        height,
        pixels,
    }
}
