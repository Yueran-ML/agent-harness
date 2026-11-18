//! Where the pixels of a photo come from, worked out without the card: its picture as it is
//! stored, put upright as its media is shown, turned and flipped by its frame, straightened about
//! the middle of the canvas and cropped (`columbina_model::photo::Frame`), and what of that is
//! drawn where, at what size.
//!
//! # Places
//!
//! - **Stored**: pixels of the still as its file stores them, from its top left.
//! - **Shown**: the stored picture mirrored and turned by its media's orientation and then by
//!   the turns and flips of the frame ([`Dihedral`]): the canvas of the frame, of the size of the
//!   turned picture.
//! - **Output**: the photo, a rectangle of whole pixels of the canvas once the picture is
//!   straightened on it: its left and top are those of the crop, and its width and height those
//!   of the crop rounded to whole pixels ([`columbina_model::photo::Frame::output_size`]).
//! - **Grid**: the photo drawn `scale` times as large, each side rounded to a whole pixel and 1
//!   at least ([`grid`]). What is drawn is an [`Area`] of whole pixels of the grid: a tile of an
//!   export, the part of the photo that a view shows, or the whole. A pixel of the grid is the
//!   same point of the photo whichever area it is drawn in, so that a photo drawn in tiles is the
//!   photo drawn whole.
//!
//! # Levels
//!
//! A picture is read from a pyramid of itself ([`super::still`]): level `n` halves level `n - 1`
//! across and down, a pixel of it the mean of `2^n × 2^n` pixels of the picture (fewer at its
//! right and bottom edges, where the picture ends). A point of the picture is at `1 / 2^n` of its
//! place on level `n`, across and down alike. The level drawn from has as many pixels as the
//! grid or up to twice as many each way ([`level`]); a draft, drawn while a setting is dragged,
//! one level coarser.

use columbina_compose::geometry::fit;
use columbina_compose::{Part, Transform};
use columbina_model::photo::Frame;
use serde::Serialize;

/// The longest side of the picture that a view shows of a photo: a photo longer than this is
/// shown made smaller to this, as the card takes no larger texture (plan Q14); an export draws it
/// whole, in tiles.
pub const MOST_SHOWN: u32 = 16384;

/// The side of the tiles that a photo is drawn whole in, for an export.
#[allow(
    dead_code,
    reason = "the side of the tiles of the export of photos (P4)"
)]
pub const TILE: u32 = 4096;

/// The rows of the frame that the reach of a neighbourhood is said in
/// ([`columbina_compose::color::REFERENCE_HEIGHT`]).
const REFERENCE: f64 = 1080.0;

/// One of the eight ways that a picture is put upright: mirrored left to right or not, then
/// turned clockwise by quarter turns, as the orientation of a still and a picture of the media
/// crate have it (`mirrored`, and the turn of its rotation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Dihedral {
    /// Quarter turns clockwise, from 0 to 3.
    pub quarters: u8,
    /// Whether it is mirrored left to right before it is turned.
    pub mirror: bool,
}

/// A map of the plane about the middle of a picture, as a matrix of integers (x to the right, y
/// down).
type Matrix = [[i8; 2]; 2];

fn multiply(a: Matrix, b: Matrix) -> Matrix {
    let mut out = [[0; 2]; 2];
    for (row, out_row) in out.iter_mut().enumerate() {
        for (column, value) in out_row.iter_mut().enumerate() {
            *value = a[row][0] * b[0][column] + a[row][1] * b[1][column];
        }
    }
    out
}

impl Dihedral {
    /// As it is.
    pub const IDENTITY: Dihedral = Dihedral {
        quarters: 0,
        mirror: false,
    };

    /// Turned `degrees` clockwise (taken as its quarter turns, modulo 360) after it is mirrored
    /// where `mirror` is: as a media's `rotation` and `mirror` put its picture upright.
    #[must_use]
    pub fn turned(degrees: i16, mirror: bool) -> Dihedral {
        let quarters = u8::try_from(degrees.rem_euclid(360) / 90).unwrap_or(0);
        Dihedral { quarters, mirror }
    }

    /// The turns and flips of a frame: turned clockwise by `turns` quarter turns, then flipped
    /// left for right where `flip_horizontal` is, then top for bottom where `flip_vertical` is,
    /// each as the picture is seen then.
    #[must_use]
    pub fn of_frame(turns: u8, flip_horizontal: bool, flip_vertical: bool) -> Dihedral {
        let mut done = Dihedral {
            quarters: turns % 4,
            mirror: false,
        };
        if flip_horizontal {
            done = done.then(Dihedral {
                quarters: 0,
                mirror: true,
            });
        }
        if flip_vertical {
            // Mirrored left to right and turned half way: top for bottom.
            done = done.then(Dihedral {
                quarters: 2,
                mirror: true,
            });
        }
        done
    }

    fn matrix(self) -> Matrix {
        let mut matrix: Matrix = if self.mirror {
            [[-1, 0], [0, 1]]
        } else {
            [[1, 0], [0, 1]]
        };
        // A quarter turn clockwise, y down: what is right of the middle goes below it.
        for _ in 0..self.quarters % 4 {
            matrix = multiply([[0, -1], [1, 0]], matrix);
        }
        matrix
    }

    fn of_matrix(matrix: Matrix) -> Dihedral {
        for mirror in [false, true] {
            for quarters in 0..4 {
                let candidate = Dihedral { quarters, mirror };
                if candidate.matrix() == matrix {
                    return candidate;
                }
            }
        }
        unreachable!("a product of turns and mirrors is one of the eight")
    }

    /// This, and then `then`.
    #[must_use]
    pub fn then(self, then: Dihedral) -> Dihedral {
        Dihedral::of_matrix(multiply(then.matrix(), self.matrix()))
    }

    /// What undoes it.
    #[must_use]
    pub fn inverse(self) -> Dihedral {
        let matrix = self.matrix();
        // Of a matrix of a turn or a mirror, the inverse is its transpose.
        Dihedral::of_matrix([[matrix[0][0], matrix[1][0]], [matrix[0][1], matrix[1][1]]])
    }

    /// How far it turns clockwise, in degrees: 0, 90, 180 or 270.
    #[must_use]
    pub fn degrees(self) -> i16 {
        i16::from(self.quarters % 4) * 90
    }

    /// Whether it changes the places of the width and the height.
    #[must_use]
    pub fn swaps(self) -> bool {
        self.quarters % 2 == 1
    }

    /// The size of a picture of `size` once it is done.
    #[must_use]
    pub fn size<T: Copy>(self, size: (T, T)) -> (T, T) {
        if self.swaps() {
            (size.1, size.0)
        } else {
            size
        }
    }

    /// Where the point at `point` of a picture of `size` is once it is done to the picture.
    #[must_use]
    pub fn apply(self, point: (f64, f64), size: (f64, f64)) -> (f64, f64) {
        let matrix = self.matrix();
        let centred = (point.0 - size.0 / 2.0, point.1 - size.1 / 2.0);
        let after = self.size(size);
        let row = |r: [i8; 2]| f64::from(r[0]) * centred.0 + f64::from(r[1]) * centred.1;
        (
            row(matrix[0]) + after.0 / 2.0,
            row(matrix[1]) + after.1 / 2.0,
        )
    }
}

/// A rectangle of whole pixels: of the grid of a photo drawn at a size, or of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Area {
    /// The whole of a picture of `size`.
    #[must_use]
    pub fn whole(size: (u32, u32)) -> Area {
        Area {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        }
    }

    /// It kept within a picture of `size`: none where nothing of it is.
    #[must_use]
    pub fn within(self, size: (u32, u32)) -> Option<Area> {
        let right = self.x.saturating_add(self.width).min(size.0);
        let bottom = self.y.saturating_add(self.height).min(size.1);
        (self.x < right && self.y < bottom).then(|| Area {
            x: self.x,
            y: self.y,
            width: right - self.x,
            height: bottom - self.y,
        })
    }
}

/// How the pixels of a still of `stored` pixels make a photo framed by a [`Frame`]: the maps
/// between its places (see the module).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    /// The size of the picture as it is stored.
    pub stored: (u32, u32),
    /// How its media puts it upright.
    pub upright: Dihedral,
    /// That, and then the turns and flips of the frame: from the picture as it is stored to the
    /// canvas.
    pub shown: Dihedral,
    /// The size of the canvas: the picture as it is shown.
    pub canvas: (f64, f64),
    /// How far the picture is straightened clockwise about the middle of the canvas, in degrees.
    pub angle: f64,
    /// The left and top of the photo on the canvas.
    pub origin: (f64, f64),
    /// The size of the photo, in whole pixels.
    pub output: (u32, u32),
    /// The turns and flips of the frame, as the windows of a grade undo them.
    pub turns: u8,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
}

impl Framing {
    /// The framing by `frame` of a still of `stored` pixels that its media puts upright by
    /// `upright`. A crop that does not lie within the canvas (of a picture whose size is not
    /// what the facts of its media said as the frame was set) is taken within it, a pixel each
    /// way at least; an angle that is not a number is none.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "sides of a crop held within a canvas of u32 pixels"
    )]
    pub fn new(stored: (u32, u32), upright: Dihedral, frame: &Frame) -> Framing {
        let stored = (stored.0.max(1), stored.1.max(1));
        let turned = Dihedral::of_frame(frame.turns, frame.flip_horizontal, frame.flip_vertical);
        let shown = upright.then(turned);
        let (width, height) = shown.size(stored);
        let canvas = (f64::from(width), f64::from(height));
        let crop = frame
            .crop
            .filter(|crop| {
                [crop.x, crop.y, crop.width, crop.height]
                    .iter()
                    .all(|value| value.is_finite())
            })
            .map_or([0.0, 0.0, canvas.0, canvas.1], |crop| {
                [crop.x, crop.y, crop.width, crop.height]
            });
        let x = crop[0].clamp(0.0, canvas.0 - 1.0);
        let y = crop[1].clamp(0.0, canvas.1 - 1.0);
        let wide = crop[2].clamp(1.0, canvas.0 - x);
        let high = crop[3].clamp(1.0, canvas.1 - y);
        let side = |length: f64| (length.round().max(1.0) as u32).max(1);
        let angle = if frame.angle.is_finite() {
            frame.angle
        } else {
            0.0
        };
        Framing {
            stored,
            upright,
            shown,
            canvas,
            angle,
            origin: (x, y),
            output: (side(wide), side(high)),
            turns: frame.turns % 4,
            flip_horizontal: frame.flip_horizontal,
            flip_vertical: frame.flip_vertical,
        }
    }

    fn stored_f(&self) -> (f64, f64) {
        (f64::from(self.stored.0), f64::from(self.stored.1))
    }

    fn middle(&self) -> (f64, f64) {
        (self.canvas.0 / 2.0, self.canvas.1 / 2.0)
    }

    /// `point` turned clockwise by `degrees` about the middle of the canvas.
    fn turn(&self, point: (f64, f64), degrees: f64) -> (f64, f64) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let middle = self.middle();
        let (dx, dy) = (point.0 - middle.0, point.1 - middle.1);
        // With y down, a clockwise turn takes x towards y.
        (
            middle.0 + cos * dx - sin * dy,
            middle.1 + sin * dx + cos * dy,
        )
    }

    /// Where a point of the picture as it is shown is on the photo.
    #[must_use]
    pub fn output_of_shown(&self, point: (f64, f64)) -> (f64, f64) {
        let on = self.turn(point, self.angle);
        (on.0 - self.origin.0, on.1 - self.origin.1)
    }

    /// Where a point of the photo is in the picture as it is shown.
    #[must_use]
    pub fn shown_of_output(&self, point: (f64, f64)) -> (f64, f64) {
        let on = (point.0 + self.origin.0, point.1 + self.origin.1);
        self.turn(on, -self.angle)
    }

    /// Where a point of the picture as it is stored is in it as it is shown.
    #[must_use]
    pub fn shown_of_stored(&self, point: (f64, f64)) -> (f64, f64) {
        self.shown.apply(point, self.stored_f())
    }

    /// Where a point of the picture as it is shown is in it as it is stored.
    #[must_use]
    pub fn stored_of_shown(&self, point: (f64, f64)) -> (f64, f64) {
        self.shown.inverse().apply(point, self.canvas)
    }

    /// Where a point of the photo is in the picture as it is stored.
    #[must_use]
    pub fn stored_of_output(&self, point: (f64, f64)) -> (f64, f64) {
        self.stored_of_shown(self.shown_of_output(point))
    }

    /// Where a point of the picture as it is stored is on the photo.
    #[cfg(test)]
    #[must_use]
    pub fn output_of_stored(&self, point: (f64, f64)) -> (f64, f64) {
        self.output_of_shown(self.shown_of_stored(point))
    }

    /// The size of the picture that the windows of the grade of the photo are placed on: the
    /// picture as its media puts it upright, before the frame turns it.
    #[must_use]
    pub fn upright_size(&self) -> (f64, f64) {
        self.upright.size(self.stored_f())
    }

    /// How many pixels of level `level` of the picture make a pixel of the frame that the reach
    /// of a neighbourhood is said in: that frame is the shorter side of the picture, 1080 of its
    /// pixels, so that a blur reaches as far on the photo however it is framed or drawn.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, reason = "a ratio of sizes")]
    pub fn units(&self, level: u32) -> f32 {
        let short = f64::from(self.stored.0.min(self.stored.1));
        (short / REFERENCE / f64::from(1_u32 << level.min(30))) as f32
    }
}

/// The size of the grid of a photo of `output` pixels drawn `scale` times as large: each side
/// rounded to a whole pixel, 1 at least.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sides of a picture, held to u32"
)]
pub fn grid(output: (u32, u32), scale: f64) -> (u32, u32) {
    let side = |length: u32| {
        let scaled = (f64::from(length) * scale).round();
        if scaled.is_finite() {
            scaled.clamp(1.0, f64::from(u32::MAX)) as u32
        } else {
            1
        }
    };
    (side(output.0), side(output.1))
}

/// How much smaller than its photo the picture is that a view shows of a photo of `output`
/// pixels: 1, unless its longer side is more than [`MOST_SHOWN`].
#[must_use]
pub fn shown_scale(output: (u32, u32)) -> f64 {
    let long = output.0.max(output.1).max(1);
    if long <= MOST_SHOWN {
        1.0
    } else {
        f64::from(MOST_SHOWN) / f64::from(long)
    }
}

/// The level of its pyramid that a picture is drawn from at `scale` (pixels of the grid to a
/// pixel of the picture): the coarsest whose pixels are each no more than a pixel of the grid,
/// so that it has as many as the grid or up to twice as many each way; for a draft, the one
/// after it. At most `coarsest`.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a level of a pyramid, a few at most"
)]
pub fn level(scale: f64, draft: bool, coarsest: u32) -> u32 {
    if !scale.is_finite() || scale <= 0.0 {
        return 0;
    }
    let sharp = ((1.0 / scale).log2() + 1e-9).floor().clamp(0.0, 30.0) as u32;
    (sharp + u32::from(draft)).min(coarsest)
}

/// The tiles of `side` pixels that a grid of `size` is drawn in, row after row from its top
/// left; those at its right and bottom smaller.
#[must_use]
pub fn tiles(size: (u32, u32), side: u32) -> Vec<Area> {
    let side = side.max(1);
    let mut tiles = Vec::new();
    let mut y = 0;
    while y < size.1 {
        let mut x = 0;
        while x < size.0 {
            tiles.push(Area {
                x,
                y,
                width: side.min(size.0 - x),
                height: side.min(size.1 - y),
            });
            x += side;
        }
        y += side;
    }
    tiles
}

/// How a part of a level of a picture is laid on the canvas of an area of the grid, as the
/// compositor lays a picture ([`columbina_compose::Scene`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The pixels of the level that are read: x0, y0, x1, y1, its sides from x0 to x1 and y0 to
    /// y1.
    pub source: [u32; 4],
    /// Where the picture of those, mirrored and turned as `mirror` and `rotation` say, is put on
    /// the canvas, once it is fitted to it.
    pub transform: Transform,
    /// Whether the picture is mirrored before it is turned.
    pub mirror: bool,
    /// How far it is turned clockwise, in degrees.
    pub rotation: i16,
    /// Where it lies in the whole, for the windows and neighbourhoods of its grade.
    pub part: Part,
}

/// How the part of level `level` (of `level_size` pixels) of the picture of `framing` that
/// `area` of the grid of `scale` needs is read and laid on a canvas of the area's size: the
/// pixels the area covers, `pad` pixels of the level more about them (for the neighbourhoods of
/// its grade, and the points each pixel is made of), within the level. None where the area shows
/// nothing of the picture (the empty corners of a picture straightened).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pixels of a level, held within it"
)]
pub fn place(
    framing: &Framing,
    scale: f64,
    area: Area,
    level: u32,
    level_size: (u32, u32),
    pad: u32,
) -> Option<Placed> {
    if !scale.is_finite() || scale <= 0.0 || area.width == 0 || area.height == 0 {
        return None;
    }
    let factor = f64::from(1_u32 << level.min(30));
    // The corners of the area, a pixel more about it, on the level.
    let (left, top) = (f64::from(area.x) - 1.0, f64::from(area.y) - 1.0);
    let (right, bottom) = (
        f64::from(area.x) + f64::from(area.width) + 1.0,
        f64::from(area.y) + f64::from(area.height) + 1.0,
    );
    let mut low = (f64::INFINITY, f64::INFINITY);
    let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for corner in [(left, top), (right, top), (left, bottom), (right, bottom)] {
        let stored = framing.stored_of_output((corner.0 / scale, corner.1 / scale));
        let on = (stored.0 / factor, stored.1 / factor);
        low = (low.0.min(on.0), low.1.min(on.1));
        high = (high.0.max(on.0), high.1.max(on.1));
    }
    let pad = f64::from(pad);
    let held = |value: f64, most: u32| value.clamp(0.0, f64::from(most));
    let x0 = held((low.0 - pad).floor(), level_size.0) as u32;
    let y0 = held((low.1 - pad).floor(), level_size.1) as u32;
    let x1 = held((high.0 + pad).ceil(), level_size.0) as u32;
    let y1 = held((high.1 + pad).ceil(), level_size.1) as u32;
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    // The part, in pixels of the picture as it is stored, and its middle as it is shown.
    let stored = [
        f64::from(x0) * factor,
        f64::from(y0) * factor,
        f64::from(x1) * factor,
        f64::from(y1) * factor,
    ];
    let middle =
        framing.shown_of_stored(((stored[0] + stored[2]) / 2.0, (stored[1] + stored[3]) / 2.0));
    let own = framing.shown.size((f64::from(x1 - x0), f64::from(y1 - y0)));
    let canvas = (f64::from(area.width), f64::from(area.height));
    let fitted = fit(canvas, own);
    if fitted.0 <= 0.0 || own.0 <= 0.0 {
        return None;
    }
    // Where the middle of the part is put on the canvas of the area, and how much larger a
    // pixel of the part is there than as it is fitted.
    let on = framing.output_of_shown(middle);
    let at = (
        on.0 * scale - f64::from(area.x),
        on.1 * scale - f64::from(area.y),
    );
    let transform = Transform {
        x: (at.0 - canvas.0 / 2.0) / canvas.0,
        y: (at.1 - canvas.1 / 2.0) / canvas.1,
        scale: scale * factor / (fitted.0 / own.0),
        rotation: framing.angle,
    };
    // Where the part lies in the whole as it is shown.
    let corners = [
        framing.shown_of_stored((stored[0], stored[1])),
        framing.shown_of_stored((stored[2], stored[3])),
    ];
    let shown = (
        corners[0].0.min(corners[1].0),
        corners[0].1.min(corners[1].1),
        (corners[0].0 - corners[1].0).abs(),
        (corners[0].1 - corners[1].1).abs(),
    );
    let part = Part {
        within: [
            shown.0 / framing.canvas.0,
            shown.1 / framing.canvas.1,
            shown.2 / framing.canvas.0,
            shown.3 / framing.canvas.1,
        ],
        turns: framing.turns,
        flip_horizontal: framing.flip_horizontal,
        flip_vertical: framing.flip_vertical,
        upright: framing.upright_size(),
        units: framing.units(level),
    };
    Some(Placed {
        source: [x0, y0, x1, y1],
        transform,
        mirror: framing.shown.mirror,
        rotation: framing.shown.degrees(),
        part,
    })
}

/// What a view of a picture of `picture` pixels draws of it, on a surface of `surface` device
/// pixels shown by `viewport`: the picture made `scale` times as large, the power of 2 at or
/// above the size it is seen at (and 1 at most), so that it is drawn with no more than twice the
/// pixels it is seen with each way; and the area of that grid that is drawn: the whole of it,
/// where that is no more than twice the surface each way, or else the part that is seen and
/// half as much again about it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub scale: f64,
    pub area: Area,
}

/// What a view draws of a picture (see [`Seen`]); none where the viewport cannot lay it out.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pixels of a grid, held within it"
)]
pub fn seen(
    picture: (u32, u32),
    surface: (u32, u32),
    viewport: columbina_view::Viewport,
) -> Option<Seen> {
    let map = viewport.map(surface, picture, 0)?;
    let [x, y, width, height] = map.dest.map(f64::from);
    let (pw, ph) = (f64::from(picture.0), f64::from(picture.1));
    let ratio = width / pw;
    let scale = if ratio >= 1.0 {
        1.0
    } else {
        2f64.powf((ratio.log2() - 1e-9).ceil()).min(1.0)
    };
    let size = grid(picture, scale);
    let whole = Area::whole(size);
    let (sw, sh) = (f64::from(surface.0.max(1)), f64::from(surface.1.max(1)));
    if f64::from(size.0) <= 2.0 * sw && f64::from(size.1) <= 2.0 * sh {
        return Some(Seen { scale, area: whole });
    }
    // The part of the picture that is seen, in its pixels, and half as much again about it.
    let across = width / pw;
    let down = height / ph;
    let left = ((0.0 - x) / across).clamp(0.0, pw);
    let right = ((sw - x) / across).clamp(0.0, pw);
    let top = ((0.0 - y) / down).clamp(0.0, ph);
    let bottom = ((sh - y) / down).clamp(0.0, ph);
    let (more_x, more_y) = ((right - left) / 2.0, (bottom - top) / 2.0);
    let on = |value: f64, most: u32| (value * scale).clamp(0.0, f64::from(most));
    let x0 = on(left - more_x, size.0).floor() as u32;
    let y0 = on(top - more_y, size.1).floor() as u32;
    let x1 = on(right + more_x, size.0).ceil() as u32;
    let y1 = on(bottom + more_y, size.1).ceil() as u32;
    let area = Area {
        x: x0,
        y: y0,
        width: x1.saturating_sub(x0).max(1),
        height: y1.saturating_sub(y0).max(1),
    }
    .within(size)
    .unwrap_or(whole);
    Some(Seen { scale, area })
}

#[cfg(test)]
mod tests {
    use super::*;
    use columbina_compose::geometry::placement;
    use columbina_model::photo::Rect;

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    #[test]
    fn the_eight_ways_compose_and_undo_as_turns_and_mirrors() {
        let all: Vec<Dihedral> = (0..8)
            .map(|at| Dihedral {
                quarters: at % 4,
                mirror: at >= 4,
            })
            .collect();
        for a in &all {
            assert_eq!(a.then(a.inverse()), Dihedral::IDENTITY, "{a:?}");
            assert_eq!(a.inverse().then(*a), Dihedral::IDENTITY, "{a:?}");
            for b in &all {
                // A point goes where the one and then the other put it.
                let size = (40.0, 30.0);
                let point = (3.0, 7.0);
                let one = a.apply(point, size);
                let both = b.apply(one, a.size(size));
                assert!(near(a.then(*b).apply(point, size), both), "{a:?} {b:?}");
            }
        }
        // A quarter turn clockwise puts the top left corner at the top right.
        let turn = Dihedral::turned(90, false);
        assert!(near(turn.apply((0.0, 0.0), (40.0, 30.0)), (30.0, 0.0)));
        assert_eq!(turn.size((40, 30)), (30, 40));
        // -90 is three quarter turns; a mirror puts the left on the right.
        assert_eq!(Dihedral::turned(-90, false).quarters, 3);
        assert!(near(
            Dihedral::turned(0, true).apply((0.0, 5.0), (40.0, 30.0)),
            (40.0, 5.0)
        ));
    }

    #[test]
    fn a_frame_turns_then_flips_as_the_picture_is_seen_then() {
        let size = (40.0, 30.0);
        // Flipped top for bottom: the top left corner at the bottom left.
        let flipped = Dihedral::of_frame(0, false, true);
        assert!(near(flipped.apply((0.0, 0.0), size), (0.0, 30.0)));
        // Turned a quarter, then flipped left for right: the top left goes to the top right
        // by the turn, then to the top left by the flip.
        let both = Dihedral::of_frame(1, true, false);
        assert!(near(both.apply((0.0, 0.0), size), (0.0, 0.0)));
        assert!(near(both.apply((40.0, 0.0), size), (0.0, 40.0)));
        // Both flips are a half turn.
        assert_eq!(
            Dihedral::of_frame(0, true, true),
            Dihedral {
                quarters: 2,
                mirror: false
            }
        );
    }

    fn frame() -> Frame {
        Frame::default()
    }

    #[test]
    fn each_setting_of_a_frame_moves_the_pixels_where_it_should() {
        let stored = (400, 200);
        // As it is: the photo is the picture.
        let plain = Framing::new(stored, Dihedral::IDENTITY, &frame());
        assert_eq!(plain.output, (400, 200));
        assert!(near(plain.output_of_stored((10.0, 20.0)), (10.0, 20.0)));
        // Turned a quarter by its frame: the top left of the picture is the top right of the
        // photo, which is 200 wide.
        let turned = Framing::new(
            stored,
            Dihedral::IDENTITY,
            &Frame {
                turns: 1,
                ..frame()
            },
        );
        assert_eq!(turned.output, (200, 400));
        assert!(near(turned.output_of_stored((0.0, 0.0)), (200.0, 0.0)));
        // And turned by its media first: its EXIF turns it a quarter, its frame another.
        let both = Framing::new(
            stored,
            Dihedral::turned(90, false),
            &Frame {
                turns: 1,
                ..frame()
            },
        );
        assert_eq!(both.output, (400, 200));
        assert!(near(both.output_of_stored((0.0, 0.0)), (400.0, 200.0)));
        // Flipped left for right.
        let flipped = Framing::new(
            stored,
            Dihedral::IDENTITY,
            &Frame {
                flip_horizontal: true,
                ..frame()
            },
        );
        assert!(near(flipped.output_of_stored((10.0, 20.0)), (390.0, 20.0)));
        // Straightened 90 degrees (beyond what a frame takes, to be exact): the middle stays,
        // and what was right of it is below it.
        let straightened = Framing::new(
            stored,
            Dihedral::IDENTITY,
            &Frame {
                angle: 90.0,
                ..frame()
            },
        );
        assert!(near(
            straightened.output_of_stored((200.0, 100.0)),
            (200.0, 100.0)
        ));
        assert!(near(
            straightened.output_of_stored((300.0, 100.0)),
            (200.0, 200.0)
        ));
        // Cropped: the photo begins at the crop.
        let cropped = Framing::new(
            stored,
            Dihedral::IDENTITY,
            &Frame {
                crop: Some(Rect {
                    x: 100.0,
                    y: 50.0,
                    width: 99.6,
                    height: 50.0,
                }),
                ..frame()
            },
        );
        assert_eq!(cropped.output, (100, 50));
        assert!(near(cropped.output_of_stored((100.0, 50.0)), (0.0, 0.0)));
        // Each map and its inverse.
        for framing in [plain, turned, both, flipped, straightened, cropped] {
            for point in [(0.0, 0.0), (17.5, 3.25), (399.0, 199.0)] {
                let there = framing.output_of_stored(point);
                assert!(near(framing.stored_of_output(there), point), "{framing:?}");
            }
        }
    }

    #[test]
    fn a_crop_beyond_the_picture_is_taken_within_it_and_the_photo_is_a_pixel_at_least() {
        let stored = (300, 200);
        let beyond = Framing::new(
            stored,
            Dihedral::IDENTITY,
            &Frame {
                crop: Some(Rect {
                    x: 250.0,
                    y: -10.0,
                    width: 400.0,
                    height: 0.2,
                }),
                ..frame()
            },
        );
        assert_eq!(beyond.origin, (250.0, 0.0));
        assert_eq!(beyond.output, (50, 1));
        let nan = Framing::new(
            stored,
            Dihedral::IDENTITY,
            &Frame {
                crop: Some(Rect {
                    x: f64::NAN,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0,
                }),
                angle: f64::NAN,
                ..frame()
            },
        );
        assert_eq!((nan.output, nan.angle), ((300, 200), 0.0));
        // Of a picture turned a quarter by its media, the crop is of the upright picture.
        let upright = Framing::new(
            stored,
            Dihedral::turned(270, false),
            &Frame {
                crop: Some(Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 200.0,
                    height: 300.0,
                }),
                ..frame()
            },
        );
        assert_eq!(upright.output, (200, 300));
        assert_eq!(upright.upright_size(), (200.0, 300.0));
    }

    #[test]
    fn the_size_shown_is_held_to_16384_and_a_grid_rounds_its_sides() {
        assert_eq!(shown_scale((6000, 4000)), 1.0);
        assert_eq!(shown_scale((16384, 100)), 1.0);
        assert!((shown_scale((32768, 1000)) - 0.5).abs() < 1e-12);
        assert_eq!(grid((32768, 1000), 0.5), (16384, 500));
        assert_eq!(grid((3, 3), 0.5), (2, 2));
        assert_eq!(grid((3, 3), 0.01), (1, 1));
        assert_eq!(grid((3, 3), f64::NAN), (1, 1));
    }

    #[test]
    fn a_level_has_as_many_pixels_as_the_grid_or_up_to_twice_and_a_draft_one_level_fewer() {
        assert_eq!(level(1.0, false, 8), 0);
        assert_eq!(level(4.0, false, 8), 0);
        assert_eq!(level(0.5, false, 8), 1);
        assert_eq!(level(0.3, false, 8), 1);
        assert_eq!(level(0.25, false, 8), 2);
        assert_eq!(level(0.3, true, 8), 2);
        assert_eq!(level(0.001, false, 3), 3, "no coarser than there is");
        assert_eq!(level(0.0, false, 3), 0);
        assert_eq!(level(1.0, true, 0), 0);
    }

    #[test]
    fn tiles_cover_a_grid_once_from_its_top_left() {
        let tiles = tiles((10, 5), 4);
        assert_eq!(tiles.len(), 6);
        assert_eq!(
            tiles[2],
            Area {
                x: 8,
                y: 0,
                width: 2,
                height: 4
            }
        );
        assert_eq!(
            tiles[5],
            Area {
                x: 8,
                y: 4,
                width: 2,
                height: 1
            }
        );
        let covered: u32 = tiles.iter().map(|t| t.width * t.height).sum();
        assert_eq!(covered, 50);
    }

    /// Where the compositor puts a point of the part laid as `placed` says, on a canvas of the
    /// area (`geometry::placement`, as `compose.rs` lays a picture).
    fn laid(placed: &Placed, area: Area, point_of_part: (f64, f64)) -> (f64, f64) {
        let width = f64::from(placed.source[2] - placed.source[0]);
        let height = f64::from(placed.source[3] - placed.source[1]);
        let own = Dihedral {
            quarters: u8::try_from(placed.rotation / 90).unwrap(),
            mirror: placed.mirror,
        };
        let shown_size = own.size((width, height));
        let canvas = (f64::from(area.width), f64::from(area.height));
        let fitted = fit(canvas, shown_size);
        // The point as the part is shown, then on its frame.
        let shown = own.apply(point_of_part, (width, height));
        let on_frame = (
            shown.0 * fitted.0 / shown_size.0,
            shown.1 * fitted.1 / shown_size.1,
        );
        placement(canvas, fitted, &placed.transform).apply(on_frame)
    }

    #[test]
    fn a_part_of_a_level_is_laid_where_the_photo_has_its_pixels_in_any_area_of_the_grid() {
        let stored = (800, 600);
        for (upright, frame) in [
            (Dihedral::IDENTITY, frame()),
            (
                Dihedral::turned(90, true),
                Frame {
                    turns: 3,
                    flip_vertical: true,
                    angle: 12.5,
                    crop: Some(Rect {
                        x: 40.0,
                        y: 60.0,
                        width: 300.0,
                        height: 500.0,
                    }),
                    ..frame()
                },
            ),
        ] {
            let framing = Framing::new(stored, upright, &frame);
            for (scale, level) in [(1.0, 0), (0.5, 1), (0.37, 1)] {
                let size = grid(framing.output, scale);
                let level_size = (stored.0.div_ceil(1 << level), stored.1.div_ceil(1 << level));
                for area in [
                    Area::whole(size),
                    Area {
                        x: size.0 / 3,
                        y: size.1 / 4,
                        width: 37,
                        height: 29,
                    },
                ] {
                    let placed = place(&framing, scale, area, level, level_size, 3).unwrap();
                    let factor = f64::from(1_u32 << level);
                    // A point of the part, as the level has it, and where the photo has it.
                    for point in [(2.5, 3.5), (10.0, 1.0)] {
                        let stored_point = (
                            (f64::from(placed.source[0]) + point.0) * factor,
                            (f64::from(placed.source[1]) + point.1) * factor,
                        );
                        let on_photo = framing.output_of_stored(stored_point);
                        let wanted = (
                            on_photo.0 * scale - f64::from(area.x),
                            on_photo.1 * scale - f64::from(area.y),
                        );
                        let got = laid(&placed, area, point);
                        assert!(
                            (got.0 - wanted.0).abs() < 1e-6 && (got.1 - wanted.1).abs() < 1e-6,
                            "{frame:?} {scale} {area:?}: {got:?} against {wanted:?}"
                        );
                    }
                    // The part reaches the area and the pad about it, within the level.
                    assert!(placed.source[2] <= level_size.0 && placed.source[3] <= level_size.1);
                    assert!(placed.part.within[2] > 0.0 && placed.part.within[3] > 0.0);
                }
            }
        }
    }

    #[test]
    fn an_area_of_the_empty_corner_of_a_straightened_photo_reads_nothing() {
        // A picture straightened 45 degrees, cropped to a corner of its canvas that it leaves
        // empty.
        let framing = Framing::new(
            (1000, 1000),
            Dihedral::IDENTITY,
            &Frame {
                angle: 45.0,
                crop: Some(Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                }),
                ..frame()
            },
        );
        let area = Area {
            x: 0,
            y: 0,
            width: 20,
            height: 20,
        };
        assert_eq!(place(&framing, 1.0, area, 0, (1000, 1000), 0), None);
        // With a pad as wide as the reach of a blur, it reads the pixels the blur reaches.
        assert!(place(&framing, 1.0, area, 0, (1000, 1000), 200).is_some());
    }

    #[test]
    fn units_say_a_blur_on_the_shorter_side_of_the_picture_at_each_level() {
        let framing = Framing::new((6480, 4320), Dihedral::IDENTITY, &frame());
        assert!((framing.units(0) - 4.0).abs() < 1e-6);
        assert!((framing.units(2) - 1.0).abs() < 1e-6);
        let turned = Framing::new(
            (6480, 4320),
            Dihedral::turned(90, false),
            &Frame {
                turns: 1,
                ..frame()
            },
        );
        assert_eq!(turned.units(0), framing.units(0));
    }

    #[test]
    fn a_view_draws_the_whole_picture_at_up_to_twice_the_size_seen_or_the_part_seen() {
        let surface = (1000, 600);
        // Fitted: a picture of 6000 × 4000 is seen at 0.15, drawn at 0.25.
        let fitted = seen((6000, 4000), surface, columbina_view::Viewport::Fit).unwrap();
        assert!((fitted.scale - 0.25).abs() < 1e-12);
        assert_eq!(fitted.area, Area::whole((1500, 1000)));
        // At 1:1 about its middle: the part seen, 1000 × 600, and half as much about it.
        let one = seen(
            (6000, 4000),
            surface,
            columbina_view::Viewport::Scale {
                scale: 1.0,
                center: [0.5, 0.5],
            },
        )
        .unwrap();
        assert_eq!(one.scale, 1.0);
        assert_eq!(
            one.area,
            Area {
                x: 2000,
                y: 1400,
                width: 2000,
                height: 1200
            }
        );
        // Beyond 1:1, the pixels of the picture are drawn as they are.
        let four = seen(
            (6000, 4000),
            surface,
            columbina_view::Viewport::Scale {
                scale: 4.0,
                center: [0.0, 0.0],
            },
        )
        .unwrap();
        assert_eq!(four.scale, 1.0);
        assert_eq!((four.area.x, four.area.y), (0, 0));
        assert!(four.area.width <= 250 + 125 && four.area.height <= 150 + 75);
        // A small picture is drawn whole however it is zoomed.
        let small = seen(
            (300, 200),
            surface,
            columbina_view::Viewport::Scale {
                scale: 8.0,
                center: [0.5, 0.5],
            },
        )
        .unwrap();
        assert_eq!(small.area, Area::whole((300, 200)));
    }
}
