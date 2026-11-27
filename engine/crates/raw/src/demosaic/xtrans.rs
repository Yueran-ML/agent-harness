//! The two ways of developing a mosaic behind the six by six pattern of X-Trans, of the
//! engine's own design (no other demosaic of X-Trans was read for them): [`cells`], a pixel of
//! each three by three sites, and [`xtrans`], every site at the whole size.
//!
//! Neither leans on where the pattern puts a colour: each looks at the colour of every site
//! that it reads, so that the pattern may begin anywhere in its period (an area cut out of a
//! mosaic), and a site read beyond an edge, in a mirror that does not keep the period of six
//! ([`crate::mosaic::mirror`]), is taken as of the colour of the site that is read
//! ([`Plane::channel_at`]). `develop.wgsl` does the same on the card, step for step.
//!
//! # The whole size: green, then the differences of red and of blue from it
//!
//! More than half of the sites are green (five of nine), and every red or blue site has a
//! green within two sites of it along each of four directions: across, down and the two
//! diagonals. So green is made first, at each red and blue site, as a mean of four estimates,
//! one a direction, each weighed by how little the plane changes along its direction there;
//! then red and blue are made at every site from what each is above green at the sites of its
//! colour about it, weighed by how near those sites are and how alike their green is.
//!
//! - The estimate along a direction: the two greens nearest along it, one each way, at `a`
//!   and `b` steps from the site, laid on a line: `(ahead · b + behind · a) / (a + b)`.
//! - How much the plane changes along a direction: how far apart those two greens are, plus
//!   the mean of the differences between the neighbouring sites along the direction that are
//!   of one colour, both within two sites of the site (a measure of the texture about it).
//! - The weight of a direction is `1 / (ε + change)²`: an edge that runs along a direction
//!   leaves the plane unchanged along it and changed across it, and the estimates across it
//!   (which mix the two sides) are weighed a hundred million times less. Where the plane is
//!   flat, the four are weighed alike. A weighed mean rather than a choice, so that a change
//!   alike in two directions does not choose between them by the last bit.
//! - Red at a site that is not red is its green plus the weighed mean of red less green at the
//!   red sites within two sites of it (every five by five sites hold four of them at least),
//!   each weighed by `1 / ((1 + d²) · (ε + |ΔG|)²)`, `d` its distance and `ΔG` how far its
//!   green is from the site's: a colour does not bleed across an edge of light. Blue alike.
//!
//! A grey stays grey (red and blue less green are nothing everywhere), and an edge of grey
//! stays where it was: its green is made along it, from its own side.

use crate::mosaic::{mirror, Channel, Developed, Plane};

/// The four directions along which green is made, each as its step: across, down, down and
/// to the right, up and to the right.
const DIRECTIONS: [(isize, isize); 4] = [(1, 0), (0, 1), (1, 1), (1, -1)];

/// The most steps that the nearest green is looked for along a direction: two within the
/// pattern, and one more for what is read in a mirror at an edge.
const REACH: isize = 3;

/// How far about a site the sites are read that measure the texture and that red and blue are
/// made from: two sites each way, five by five.
const AROUND: isize = 2;

/// The least change of a direction, and the least difference of green between two sites, in
/// their weights: a ten-thousandth of the white.
const EVEN: f32 = 1e-4;

/// A plane at a third of its width and a third of its height (the thirds rounded down: a last
/// column or row or two are left out): each pixel the three by three sites from its place
/// times three, each of its colours the mean of the sites of that colour among them (two
/// reds, five greens and two blues where a third of the period begins there; all three are
/// among any three by three sites of X-Trans). Nothing is read beyond the nine.
#[must_use]
pub fn cells(plane: &Plane) -> Developed {
    let (width, height) = (plane.width / 3, plane.height / 3);
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let mut sums = [0.0_f32; 3];
            let mut counts = [0.0_f32; 3];
            for site in 0..9 {
                let (column, row) = (x * 3 + site % 3, y * 3 + site / 3);
                let channel = plane.channel(column, row).index();
                sums[channel] += plane.values[row * plane.width + column];
                counts[channel] += 1.0;
            }
            pixels.push([
                sums[0] / counts[0].max(1.0),
                sums[1] / counts[1].max(1.0),
                sums[2] / counts[2].max(1.0),
            ]);
        }
    }
    Developed {
        width,
        height,
        pixels,
    }
}

/// The nearest green along a step from a site: its value, and how many steps away it is; none
/// within [`REACH`].
fn nearest(plane: &Plane, x: isize, y: isize, step: (isize, isize)) -> Option<(f32, f32)> {
    for steps in 1..=REACH {
        let (along_x, along_y) = (x + step.0 * steps, y + step.1 * steps);
        if plane.channel_at(along_x, along_y) == Channel::Green {
            return Some((plane.at(along_x, along_y), steps as f32));
        }
    }
    None
}

/// The mean of the differences, without their signs, between the neighbouring sites along a
/// step that are of one colour, both within [`AROUND`] sites of a site; nothing where there
/// are none.
fn texture(plane: &Plane, x: isize, y: isize, step: (isize, isize)) -> f32 {
    let mut sum = 0.0_f32;
    let mut count = 0.0_f32;
    for down in -AROUND..=AROUND {
        for across in -AROUND..=AROUND {
            let (one_x, one_y) = (x + across, y + down);
            let (two_x, two_y) = (one_x + step.0, one_y + step.1);
            if (two_x - x).abs() > AROUND || (two_y - y).abs() > AROUND {
                continue;
            }
            if plane.channel_at(one_x, one_y) == plane.channel_at(two_x, two_y) {
                sum += (plane.at(one_x, one_y) - plane.at(two_x, two_y)).abs();
                count += 1.0;
            }
        }
    }
    if count > 0.0 {
        sum / count
    } else {
        0.0
    }
}

/// The green of a red or a blue site: the four estimates of the directions, weighed (see the
/// head of this module). The site's own value where no direction has a green each way, which
/// a pattern of X-Trans does not leave.
fn green_at(plane: &Plane, x: isize, y: isize) -> f32 {
    let mut sum = 0.0_f32;
    let mut weights = 0.0_f32;
    for step in DIRECTIONS {
        let ahead = nearest(plane, x, y, step);
        let behind = nearest(plane, x, y, (-step.0, -step.1));
        let (Some((ahead, a)), Some((behind, b))) = (ahead, behind) else {
            continue;
        };
        let estimate = (ahead * b + behind * a) / (a + b);
        let apart = EVEN + ((ahead - behind).abs() + texture(plane, x, y, step));
        let weight = 1.0 / (apart * apart);
        sum += weight * estimate;
        weights += weight;
    }
    if weights > 0.0 {
        sum / weights
    } else {
        plane.at(x, y)
    }
}

/// The green of every site: of a green site, the site.
fn green(plane: &Plane) -> Vec<f32> {
    let mut green = Vec::with_capacity(plane.values.len());
    for row in 0..plane.height {
        for column in 0..plane.width {
            if plane.channel(column, row) == Channel::Green {
                green.push(plane.values[row * plane.width + column]);
            } else {
                green.push(green_at(plane, column as isize, row as isize));
            }
        }
    }
    green
}

/// What a colour is above green about a site: the weighed mean of it at the sites of that
/// colour within [`AROUND`] sites (see the head of this module); nothing where there are none.
fn above(plane: &Plane, green: &[f32], x: usize, y: usize, wanted: Channel) -> f32 {
    let here = green[y * plane.width + x];
    let mut sum = 0.0_f32;
    let mut weights = 0.0_f32;
    for down in -AROUND..=AROUND {
        for across in -AROUND..=AROUND {
            let column = mirror(x as isize + across, plane.width);
            let row = mirror(y as isize + down, plane.height);
            if plane.channel(column, row) != wanted {
                continue;
            }
            let at = row * plane.width + column;
            let apart = EVEN + (green[at] - here).abs();
            let near = (1 + across * across + down * down) as f32;
            let weight = 1.0 / (near * apart * apart);
            sum += weight * (plane.values[at] - green[at]);
            weights += weight;
        }
    }
    if weights > 0.0 {
        sum / weights
    } else {
        0.0
    }
}

/// A plane behind X-Trans at its whole size: green, then red and blue by their differences
/// from it (see the head of this module). Beyond an edge a site is read as in a mirror, as the
/// colour that it is.
#[must_use]
pub fn xtrans(plane: &Plane) -> Developed {
    let green = green(plane);
    let mut pixels = Vec::with_capacity(plane.values.len());
    for row in 0..plane.height {
        for column in 0..plane.width {
            let at = row * plane.width + column;
            let own = plane.values[at];
            let channel = plane.channel(column, row);
            let mut red = own;
            let mut blue = own;
            if channel != Channel::Red {
                red = green[at] + above(plane, &green, column, row, Channel::Red);
            }
            if channel != Channel::Blue {
                blue = green[at] + above(plane, &green, column, row, Channel::Blue);
            }
            pixels.push([red, green[at], blue]);
        }
    }
    Developed {
        width: plane.width,
        height: plane.height,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mosaic::{Cfa, XTrans};

    /// The layout of the X-Trans sensors from a site where a period begins.
    fn pattern() -> XTrans {
        let letters = ["ggrggb", "ggbggr", "brgrbg", "ggbggr", "ggrggb", "rbgbrg"];
        let rows: [[Channel; 6]; 6] = letters.map(|row| {
            let bytes = row.as_bytes();
            std::array::from_fn(|at| match bytes[at] {
                b'r' => Channel::Red,
                b'g' => Channel::Green,
                _ => Channel::Blue,
            })
        });
        XTrans::new(rows).unwrap()
    }

    #[test]
    fn every_red_and_blue_site_has_a_green_each_way_along_each_direction_within_two() {
        let plane = Plane {
            width: 18,
            height: 18,
            cfa: Cfa::XTrans(pattern()),
            values: vec![0.5; 18 * 18],
        };
        for y in 6..12_isize {
            for x in 6..12_isize {
                if plane.channel_at(x, y) == Channel::Green {
                    continue;
                }
                for step in DIRECTIONS {
                    for way in [step, (-step.0, -step.1)] {
                        let found = nearest(&plane, x, y, way);
                        assert!(
                            found.is_some_and(|(_, steps)| steps <= 2.0),
                            "{x} {y} {way:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_cell_is_the_mean_of_each_colour_among_its_nine_sites() {
        let cfa = Cfa::XTrans(pattern());
        let mut values = Vec::new();
        for y in 0..3 {
            for x in 0..6 {
                values.push(match cfa.channel(x, y) {
                    Channel::Red => 0.25 + 0.25 * (x as f32),
                    Channel::Green => 0.5,
                    Channel::Blue => 0.125 * (y as f32),
                });
            }
        }
        let plane = Plane {
            width: 6,
            height: 3,
            cfa,
            values,
        };
        let picture = cells(&plane);
        assert_eq!((picture.width, picture.height), (2, 1));
        // The reds of the first cell are at (2, 0) and (1, 2); its blues at (2, 1) and (0, 2).
        assert_eq!(picture.pixels[0], [0.625, 0.5, 0.1875]);
    }
}
