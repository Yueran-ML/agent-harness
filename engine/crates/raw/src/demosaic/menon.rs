//! The demosaicing of Menon, Andriani and Calvagno: "Demosaicing with Directional Filtering
//! and a posteriori Decision", IEEE Transactions on Image Processing 16 (1), 2007.
//!
//! It is written from the paper. Its numbers can be held to those of the reference
//! implementation of the `colour-demosaicing` package (BSD-3-Clause), whose order of steps
//! and whose weights this follows, and whose edges it shares: a site beyond an edge is read
//! as in a mirror ([`crate::mosaic::mirror`]), but the sums that decide the direction
//! (`decide`) take what is beyond an edge as nothing.

use crate::mosaic::{mirrored, Channel, Developed, Plane};

/// The planes of the three colours of a picture as they are made, and the direction that was
/// decided at each site.
struct Planes {
    /// The width and the height.
    size: (usize, usize),
    /// Red, a value a site.
    red: Vec<f32>,
    /// Green.
    green: Vec<f32>,
    /// Blue.
    blue: Vec<f32>,
    /// Whether the site was interpolated across (along its row) rather than down.
    across: Vec<bool>,
}

/// The mean of what `of` gives at the two sites beside a site along a direction.
fn beside(x: isize, y: isize, across: bool, of: impl Fn(isize, isize) -> f32) -> f32 {
    let (right, below) = if across { (1, 0) } else { (0, 1) };
    f32::midpoint(of(x - right, y - below), of(x + right, y + below))
}

/// The mean of what `of` gives at a site and the two beside it along a direction.
fn around(x: isize, y: isize, across: bool, of: impl Fn(isize, isize) -> f32) -> f32 {
    let (right, below) = if across { (1, 0) } else { (0, 1) };
    (of(x - right, y - below) + of(x, y) + of(x + right, y + below)) / 3.0
}

/// A value of a plane, or nothing beyond its edges.
fn within(values: &[f32], size: (usize, usize), x: isize, y: isize) -> f32 {
    if x < 0 || y < 0 || x >= size.0 as isize || y >= size.1 as isize {
        return 0.0;
    }
    values[y as usize * size.0 + x as usize]
}

/// The green of every site, interpolated across and interpolated down. At a green site both
/// are the site. At a red or a blue one, each is the mean of the two greens beside it along
/// its direction, plus a quarter of what twice its own colour is above the two sites of that
/// colour two away along the direction (the filters `[0, 1, 0, 1, 0] / 2` and
/// `[−1, 0, 2, 0, −1] / 4` of the paper, summed).
fn greens(plane: &Plane) -> (Vec<f32>, Vec<f32>) {
    let mut across = Vec::with_capacity(plane.values.len());
    let mut down = Vec::with_capacity(plane.values.len());
    for row in 0..plane.height {
        for column in 0..plane.width {
            let (x, y) = (column as isize, row as isize);
            let own = plane.at(x, y);
            if plane.channel(column, row) == Channel::Green {
                across.push(own);
                down.push(own);
                continue;
            }
            across.push(
                f32::midpoint(plane.at(x - 1, y), plane.at(x + 1, y))
                    + (2.0 * own - plane.at(x - 2, y) - plane.at(x + 2, y)) / 4.0,
            );
            down.push(
                f32::midpoint(plane.at(x, y - 1), plane.at(x, y + 1))
                    + (2.0 * own - plane.at(x, y - 2) - plane.at(x, y + 2)) / 4.0,
            );
        }
    }
    (across, down)
}

/// The direction of each site, decided after both greens are made, and the green of that
/// direction.
///
/// The chrominance of a red or a blue site is what its colour is above its green, by each of
/// the two greens; that of a green site is nothing. Where an edge runs along a direction the
/// chrominance changes little along it, so that the gradient of a direction is how far the
/// chrominance of a site is, by the green of that direction, from that of the site two further
/// along it. The gradients of a direction are summed about the site: three times those of the
/// site and of the site two back along the direction, and once those of the six about them
/// (the kernel of five by five of the paper). A site is interpolated across where the sum
/// across is no more than the sum down.
fn decide(plane: &Plane, greens: &(Vec<f32>, Vec<f32>)) -> (Vec<bool>, Vec<f32>) {
    let size = plane.size();
    let count = plane.values.len();
    let chrominance = |green: &[f32]| -> Vec<f32> {
        let mut out = Vec::with_capacity(count);
        for row in 0..plane.height {
            for column in 0..plane.width {
                let at = row * plane.width + column;
                out.push(if plane.channel(column, row) == Channel::Green {
                    0.0
                } else {
                    plane.values[at] - green[at]
                });
            }
        }
        out
    };
    let (chroma_across, chroma_down) = (chrominance(&greens.0), chrominance(&greens.1));
    let mut gradient_across = Vec::with_capacity(count);
    let mut gradient_down = Vec::with_capacity(count);
    for row in 0..plane.height {
        for column in 0..plane.width {
            let (x, y) = (column as isize, row as isize);
            let at = row * plane.width + column;
            gradient_across
                .push((chroma_across[at] - mirrored(&chroma_across, size, x + 2, y)).abs());
            gradient_down.push((chroma_down[at] - mirrored(&chroma_down, size, x, y + 2)).abs());
        }
    }
    let mut across = Vec::with_capacity(count);
    let mut green = Vec::with_capacity(count);
    for row in 0..plane.height {
        for column in 0..plane.width {
            let (x, y) = (column as isize, row as isize);
            let at = row * plane.width + column;
            let a = |x: isize, y: isize| within(&gradient_across, size, x, y);
            let d = |x: isize, y: isize| within(&gradient_down, size, x, y);
            let sum_across = 3.0 * (a(x, y) + a(x - 2, y))
                + a(x, y - 2)
                + a(x - 2, y - 2)
                + a(x, y + 2)
                + a(x - 2, y + 2)
                + a(x - 1, y - 1)
                + a(x - 1, y + 1);
            let sum_down = 3.0 * (d(x, y) + d(x, y - 2))
                + d(x - 2, y)
                + d(x - 2, y - 2)
                + d(x + 2, y)
                + d(x + 2, y - 2)
                + d(x - 1, y - 1)
                + d(x + 1, y - 1);
            let is_across = sum_down >= sum_across;
            across.push(is_across);
            green.push(if is_across {
                greens.0[at]
            } else {
                greens.1[at]
            });
        }
    }
    (across, green)
}

/// Red and blue of every site, from the green that was decided.
///
/// At a green site, red is the green plus the mean of what red is above green at the two red
/// sites beside it, which are in its row or above and below it; and blue likewise. At a blue
/// site, red is the blue plus the mean of what red is above blue at the two sites beside it
/// along the direction that was decided there (green sites, whose red and blue were just
/// made); and blue at a red site likewise.
fn chroma(plane: &Plane, across: Vec<bool>, green: Vec<f32>) -> Planes {
    let size = plane.size();
    let mut red = vec![0.0_f32; plane.values.len()];
    let mut blue = vec![0.0_f32; plane.values.len()];
    for row in 0..plane.height {
        for column in 0..plane.width {
            let at = row * plane.width + column;
            match plane.channel(column, row) {
                Channel::Red => red[at] = plane.values[at],
                Channel::Blue => blue[at] = plane.values[at],
                Channel::Green => {}
            }
        }
    }
    for row in 0..plane.height {
        for column in 0..plane.width {
            if plane.channel(column, row) != Channel::Green {
                continue;
            }
            let (x, y) = (column as isize, row as isize);
            let at = row * plane.width + column;
            // Whether the red sites beside this one are in its row.
            let red_across = plane.channel(column ^ 1, row) == Channel::Red;
            let red_above = beside(x, y, red_across, |x, y| {
                mirrored(&red, size, x, y) - mirrored(&green, size, x, y)
            });
            let blue_above = beside(x, y, !red_across, |x, y| {
                mirrored(&blue, size, x, y) - mirrored(&green, size, x, y)
            });
            red[at] = green[at] + red_above;
            blue[at] = green[at] + blue_above;
        }
    }
    for row in 0..plane.height {
        for column in 0..plane.width {
            let (x, y) = (column as isize, row as isize);
            let at = row * plane.width + column;
            let channel = plane.channel(column, row);
            if channel == Channel::Green {
                continue;
            }
            let red_above_blue = beside(x, y, across[at], |x, y| {
                mirrored(&red, size, x, y) - mirrored(&blue, size, x, y)
            });
            if channel == Channel::Blue {
                red[at] = blue[at] + red_above_blue;
            } else {
                blue[at] = red[at] - red_above_blue;
            }
        }
    }
    Planes {
        size,
        red,
        green,
        blue,
        across,
    }
}

/// The refining of the paper, in its three steps. Each mean is along the direction that was
/// decided at the site, of the site and the two beside it, but where it says otherwise.
///
/// 1. Green at a red or a blue site: the site's own colour less the mean of what that colour
///    is above green.
/// 2. Red and blue at a green site, from the green that was just refined: the green plus the
///    mean of what the colour is above green at the two sites of the colour beside it.
/// 3. Red at a blue site: the blue plus the mean of what red is above blue; blue at a red
///    site: the red less that mean.
fn refine(plane: &Plane, planes: &mut Planes) {
    let size = planes.size;
    for row in 0..plane.height {
        for column in 0..plane.width {
            let (x, y) = (column as isize, row as isize);
            let at = row * plane.width + column;
            let own = match plane.channel(column, row) {
                Channel::Red => &planes.red,
                Channel::Blue => &planes.blue,
                Channel::Green => continue,
            };
            let above = around(x, y, planes.across[at], |x, y| {
                mirrored(own, size, x, y) - mirrored(&planes.green, size, x, y)
            });
            let value = own[at] - above;
            planes.green[at] = value;
        }
    }
    for row in 0..plane.height {
        for column in 0..plane.width {
            if plane.channel(column, row) != Channel::Green {
                continue;
            }
            let (x, y) = (column as isize, row as isize);
            let at = row * plane.width + column;
            let red_across = plane.channel(column ^ 1, row) == Channel::Red;
            let red_above = beside(x, y, red_across, |x, y| {
                mirrored(&planes.red, size, x, y) - mirrored(&planes.green, size, x, y)
            });
            let blue_above = beside(x, y, !red_across, |x, y| {
                mirrored(&planes.blue, size, x, y) - mirrored(&planes.green, size, x, y)
            });
            planes.red[at] = planes.green[at] + red_above;
            planes.blue[at] = planes.green[at] + blue_above;
        }
    }
    for row in 0..plane.height {
        for column in 0..plane.width {
            let (x, y) = (column as isize, row as isize);
            let at = row * plane.width + column;
            let channel = plane.channel(column, row);
            if channel == Channel::Green {
                continue;
            }
            let red_above_blue = around(x, y, planes.across[at], |x, y| {
                mirrored(&planes.red, size, x, y) - mirrored(&planes.blue, size, x, y)
            });
            if channel == Channel::Blue {
                planes.red[at] = planes.blue[at] + red_above_blue;
            } else {
                planes.blue[at] = planes.red[at] - red_above_blue;
            }
        }
    }
}

/// A plane at its whole size, by the demosaicing of Menon, Andriani and Calvagno, refined.
///
/// 1. Green is interpolated twice at every red and blue site, across and down.
/// 2. Of the two, the one is kept along whose direction the chrominance changes less about
///    the site: the decision is made after the interpolation, on what it gave.
/// 3. Red and blue are made from what they are above the green that was kept.
/// 4. The three are refined along the direction that was decided at each site.
///
/// Beyond an edge every site is read as in a mirror ([`crate::mosaic::mirror`]); the sums of
/// the decision alone take what is beyond an edge as nothing.
#[must_use]
pub fn menon(plane: &Plane) -> Developed {
    let greens = greens(plane);
    let (across, green) = decide(plane, &greens);
    let mut planes = chroma(plane, across, green);
    refine(plane, &mut planes);
    let pixels = planes
        .red
        .iter()
        .zip(&planes.green)
        .zip(&planes.blue)
        .map(|((red, green), blue)| [*red, *green, *blue])
        .collect();
    Developed {
        width: plane.width,
        height: plane.height,
        pixels,
    }
}
