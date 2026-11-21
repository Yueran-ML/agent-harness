//! Green along the direction that it changes least in; red and blue by their differences
//! from green.

use crate::mosaic::{mirrored, Channel, Developed, Plane};

/// The green of every site of a plane. At a green site it is the site. At a red or a blue one
/// it is made twice, across (from the two sites beside it) and down (from the one above and
/// the one below): the mean of the two greens, plus a quarter of what the site's own colour is
/// above the two sites of that colour two away, twice (the second difference of the colour,
/// which is taken to curve as the green does). Each way has a measure of how much the picture
/// changes along it: how far apart the two greens are, plus that second difference, both
/// without their signs. The green of the way that changes less is taken, since an edge runs
/// along it; the mean of the two where they change alike.
fn green(plane: &Plane) -> Vec<f32> {
    let mut green = Vec::with_capacity(plane.values.len());
    for row in 0..plane.height {
        for column in 0..plane.width {
            if plane.channel(column, row) == Channel::Green {
                green.push(plane.values[row * plane.width + column]);
                continue;
            }
            let (x, y) = (column as isize, row as isize);
            let own = plane.at(x, y);
            let (west, east) = (plane.at(x - 1, y), plane.at(x + 1, y));
            let (north, south) = (plane.at(x, y - 1), plane.at(x, y + 1));
            let curve_across = 2.0 * own - plane.at(x - 2, y) - plane.at(x + 2, y);
            let curve_down = 2.0 * own - plane.at(x, y - 2) - plane.at(x, y + 2);
            let change_across = (west - east).abs() + curve_across.abs();
            let change_down = (north - south).abs() + curve_down.abs();
            let across = f32::midpoint(west, east) + curve_across / 4.0;
            let down = f32::midpoint(north, south) + curve_down / 4.0;
            green.push(if change_across < change_down {
                across
            } else if change_down < change_across {
                down
            } else {
                f32::midpoint(across, down)
            });
        }
    }
    green
}

/// A plane at its whole size. Its green is that of `green`. Red and blue are made from what
/// each is above the green at its own sites (a difference that changes far less across a
/// picture than either colour does): at a green site, the green plus the mean of that
/// difference at the two sites of the colour beside it (in its row, or above and below it); at
/// a site of the other colour, the green plus the mean of the difference at the four sites of
/// the colour at its corners.
///
/// Beyond an edge every site is read as in a mirror
/// ([`crate::mosaic::mirror`]).
#[must_use]
pub fn directional(plane: &Plane) -> Developed {
    let green = green(plane);
    let size = plane.size();
    // What the colour of a red or a blue site is above its green.
    let above = |x: isize, y: isize| plane.at(x, y) - mirrored(&green, size, x, y);
    let mut pixels = Vec::with_capacity(plane.values.len());
    for row in 0..plane.height {
        for column in 0..plane.width {
            let (x, y) = (column as isize, row as isize);
            let at = row * plane.width + column;
            let own = plane.values[at];
            let corners = || {
                (above(x - 1, y - 1)
                    + above(x + 1, y - 1)
                    + above(x - 1, y + 1)
                    + above(x + 1, y + 1))
                    / 4.0
            };
            pixels.push(match plane.channel(column, row) {
                Channel::Red => [own, green[at], green[at] + corners()],
                Channel::Blue => [green[at] + corners(), green[at], own],
                Channel::Green => {
                    let across = f32::midpoint(above(x - 1, y), above(x + 1, y));
                    let down = f32::midpoint(above(x, y - 1), above(x, y + 1));
                    // The colour of the two sites beside this one in its row.
                    if plane.channel(column ^ 1, row) == Channel::Red {
                        [own + across, own, own + down]
                    } else {
                        [own + down, own, own + across]
                    }
                }
            });
        }
    }
    Developed {
        width: plane.width,
        height: plane.height,
        pixels,
    }
}
