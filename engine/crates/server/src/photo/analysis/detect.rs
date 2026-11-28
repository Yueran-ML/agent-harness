//! The pictures that an analysis reads (spec §13.2.1): the background of the current version of
//! a photo (its camera raw developed and its lenses corrected, no layer), turned upright as its
//! media is shown and made display sRGB 0..1 for the models, at the level of its pyramid that
//! each step asks for, through `crate::photo::pictures`; and the maps between their pixels and
//! the pixels of the picture as it is stored, which every point of an analysis is in.
//!
//! - The faces are found on the picture at the level whose long side is nearest
//!   [`FACES_LONG`], whole and in tiles ([`grids`]); each mesh is found on a part of the picture
//!   about its face, at the finest level where the face is at most [`MESH_WIDEST`] pixels wide
//!   ([`mesh_scale`]).
//! - The people and the parts are found on the picture at the level whose long side is nearest
//!   [`PEOPLE_LONG`].
//! - The masks of an analysis are planes of the corner samples of the cells of
//!   [`CELL`] pixels of the picture ([`grid`], [`on_grid`]): sample (i, j) is at the point
//!   (4i, 4j) of the picture.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "places and sizes of pixels, held within the picture before they are made whole"
)]

use columbina_model::layers::{Affine, FIELD_CELL};
use columbina_model::{Look, Project};
use columbina_pixels::{Plane, Rect, Store};
use serde_json::json;

use crate::photo::geometry::Dihedral;
use crate::photo::pictures::{self, Pictured};
use crate::photo::stack::StackParts;
use crate::photo::still::Wanted;
use crate::photo::{draw, Prober};
use crate::rpc::Fault;

/// The long side of the picture that faces are found on.
pub const FACES_LONG: u32 = 2048;

/// The long side of the picture that people and the parts are found on.
pub const PEOPLE_LONG: u32 = 1024;

/// The widest that a face is, in pixels of the level that its mesh is found at.
pub const MESH_WIDEST: f64 = 512.0;

/// The long side of a picture (at its full size) beyond which faces are looked for on tiles of
/// 8 × 8 too.
pub const EIGHT_BY_EIGHT: u32 = 8000;

/// How many pixels of the picture a cell of the masks of an analysis is, each way.
pub const CELL: u32 = FIELD_CELL;

/// A picture as the models see it: display sRGB values 0..1, upright, and the map from its
/// pixels (centres at +0.5) to the pixels of the picture as it is stored.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub plane: Plane<[f32; 3]>,
    pub to_picture: Affine,
}

impl Seen {
    /// Where the point (x, y) of its pixels is in the picture.
    #[must_use]
    pub fn picture_of(&self, x: f32, y: f32) -> (f64, f64) {
        self.to_picture.apply((f64::from(x), f64::from(y)))
    }

    /// The map from the pixels of the picture to its own; none where it has none.
    #[must_use]
    pub fn picture_to_plane(&self) -> Option<Affine> {
        self.to_picture.inverse()
    }

    /// How many pixels of the picture one of its pixels is, each way.
    #[must_use]
    pub fn scale(&self) -> f64 {
        let [across_x, across_y, down_x, down_y, _, _] = self.to_picture.0;
        (across_x * down_y - across_y * down_x).abs().sqrt()
    }

    /// A rectangle of its pixels (x, y, width, height) as the rectangle of the picture that it
    /// lies on: the bounds of its corners mapped (a picture is turned upright by quarter turns
    /// and a mirror, so that a rectangle stays one).
    #[must_use]
    pub fn rect_in_picture(&self, rect: [f32; 4]) -> [f64; 4] {
        let [x, y, width, height] = rect.map(f64::from);
        bounds(
            [
                (x, y),
                (x + width, y),
                (x, y + height),
                (x + width, y + height),
            ]
            .map(|corner| self.to_picture.apply(corner)),
        )
    }
}

/// The bounds of `points`: x, y, width and height; all 0 where there is none, and no number
/// that is not one.
#[must_use]
pub fn bounds(points: impl IntoIterator<Item = (f64, f64)>) -> [f64; 4] {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for (x, y) in points {
        if x.is_finite() && y.is_finite() {
            low = [low[0].min(x), low[1].min(y)];
            high = [high[0].max(x), high[1].max(y)];
        }
    }
    if low[0] > high[0] || low[1] > high[1] {
        return [0.0; 4];
    }
    [low[0], low[1], high[0] - low[0], high[1] - low[1]]
}

/// The size of the planes of the corner samples of the cells of a picture of `picture` pixels
/// (as it is stored): `ceil(W / 4) + 1` × `ceil(H / 4) + 1` (spec §5.1).
#[must_use]
pub fn grid(picture: (u32, u32)) -> (u32, u32) {
    (
        picture.0.max(1).div_ceil(CELL) + 1,
        picture.1.max(1).div_ceil(CELL) + 1,
    )
}

/// The grids of tiles that faces are looked for on, after the whole picture (1): 2 × 2 and
/// 4 × 4, and 8 × 8 where the picture is longer than [`EIGHT_BY_EIGHT`] at its full size.
#[must_use]
pub fn grids(picture: (u32, u32)) -> Vec<u32> {
    if picture.0.max(picture.1) > EIGHT_BY_EIGHT {
        vec![1, 2, 4, 8]
    } else {
        vec![1, 2, 4]
    }
}

/// The scale of the finest level of the pyramid where a face whose long side is `side` pixels
/// of the picture is at most [`MESH_WIDEST`] wide: 1, ½, ¼, …
#[must_use]
pub fn mesh_scale(side: f64) -> f64 {
    let mut scale = 1.0;
    let mut halvings = 0;
    while side.is_finite() && side * scale > MESH_WIDEST && halvings < 30 {
        scale /= 2.0;
        halvings += 1;
    }
    scale
}

/// The rectangle of whole pixels of a picture of `picture` pixels about the middle of `rect`
/// (x, y, width, height), reaching `reach` times its longer side from the middle to each side,
/// held within the picture; none where nothing of it is inside.
#[must_use]
pub fn around(rect: [f64; 4], reach: f64, picture: (u32, u32)) -> Option<Rect> {
    let side = rect[2].max(rect[3]);
    let middle = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
    let half = reach * side;
    if !(half.is_finite() && middle.0.is_finite() && middle.1.is_finite()) {
        return None;
    }
    let x0 = (middle.0 - half).floor().max(0.0);
    let y0 = (middle.1 - half).floor().max(0.0);
    let x1 = (middle.0 + half).ceil().min(f64::from(picture.0));
    let y1 = (middle.1 + half).ceil().min(f64::from(picture.1));
    (x1 > x0 && y1 > y0).then_some(Rect {
        x0: x0 as i64,
        y0: y0 as i64,
        x1: x1 as i64,
        y1: y1 as i64,
    })
}

/// The value of `plane` at the point (x, y) of its pixels (their centres at +0.5), read
/// bilinearly, the samples of its edges held beyond them; 0 of a plane of no samples or at a
/// point that is not one.
#[must_use]
pub fn bilinear(plane: &Plane<f32>, (x, y): (f64, f64)) -> f32 {
    if plane.width == 0 || plane.height == 0 || !x.is_finite() || !y.is_finite() {
        return 0.0;
    }
    let across = (x - 0.5).clamp(0.0, f64::from(plane.width - 1));
    let down = (y - 0.5).clamp(0.0, f64::from(plane.height - 1));
    let (x0, y0) = (across.floor() as u32, down.floor() as u32);
    let (x1, y1) = (
        (x0 + 1).min(plane.width - 1),
        (y0 + 1).min(plane.height - 1),
    );
    let (tx, ty) = (
        (across - f64::from(x0)) as f32,
        (down - f64::from(y0)) as f32,
    );
    let top = lerp(plane.at(x0, y0), plane.at(x1, y0), tx);
    let bottom = lerp(plane.at(x0, y1), plane.at(x1, y1), tx);
    lerp(top, bottom, ty)
}

fn lerp(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

/// `plane`, whose pixels `from_picture` takes the picture to, read at the corner samples of the
/// cells of the picture ([`grid`] of them): sample (i, j) at the point (4i, 4j) of the picture.
#[must_use]
pub fn on_grid(plane: &Plane<f32>, from_picture: &Affine, grid: (u32, u32)) -> Plane<f32> {
    let cell = f64::from(CELL);
    let mut samples = Plane::new(grid.0, grid.1, 0.0);
    for j in 0..grid.1 {
        for i in 0..grid.0 {
            let at = from_picture.apply((f64::from(i) * cell, f64::from(j) * cell));
            *samples.at_mut(i, j) = bilinear(plane, at);
        }
    }
    samples
}

/// The luma of a picture of display values (the weights of Rec.709 on its R'G'B').
#[must_use]
pub fn luma(plane: &Plane<[f32; 3]>) -> Plane<f32> {
    Plane {
        width: plane.width,
        height: plane.height,
        data: plane
            .data
            .iter()
            .map(|&[red, green, blue]| 0.2126 * red + 0.7152 * green + 0.0722 * blue)
            .collect(),
    }
}

/// A share 0..1 as a byte 0..255, rounded; 0 for a share that is not a number.
#[must_use]
pub fn byte(share: f32) -> u8 {
    if share.is_nan() {
        0
    } else {
        (share.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

/// A plane of shares 0..1 as one of bytes ([`byte`]).
#[must_use]
pub fn bytes(plane: &Plane<f32>) -> Plane<u8> {
    Plane {
        width: plane.width,
        height: plane.height,
        data: plane.data.iter().map(|&share| byte(share)).collect(),
    }
}

/// Where an analysis reads the pictures of a photo from: in the engine its background drawn by
/// the prober ([`Background`]), in the tests a picture made for them.
pub trait Pictures {
    /// The size of the picture, as it is stored.
    fn size(&self) -> (u32, u32);
    /// How it is turned upright.
    fn upright(&self) -> Dihedral;
    /// The whole picture, upright, at the level of its pyramid whose long side is nearest
    /// `long` and no larger.
    ///
    /// # Errors
    /// It cannot be read or drawn.
    fn whole(&self, long: u32) -> Result<Seen, Fault>;
    /// `rect` of the picture (pixels as it is stored), upright, at `scale` of its pixels.
    ///
    /// # Errors
    /// It cannot be read or drawn.
    fn part(&self, rect: Rect, scale: f64) -> Result<Seen, Fault>;
}

/// The background of the current version of a photo, drawn by the engine's prober
/// (`crate::photo::pictures` over a `StackParts` of the version, no layer).
pub struct Background<'a> {
    prober: &'a Prober,
    store: &'a Store,
    project: &'a Project,
    photo: &'a str,
    look: &'a Look,
    size: (u32, u32),
    upright: Dihedral,
}

impl<'a> Background<'a> {
    /// The background of the current version of photo `photo` of `project`, its size read from
    /// its picture (which is read where it is not kept).
    ///
    /// # Errors
    /// There is no such photo or version (`-32602`), or its picture cannot be read (`-32002`).
    pub fn new(
        prober: &'a Prober,
        store: &'a Store,
        project: &'a Project,
        photo: &'a str,
    ) -> Result<Background<'a>, Fault> {
        let (found, media) = draw::photo_of(project, photo)?;
        let look = found.current().ok_or_else(|| {
            Fault::params(format!("photo {photo} has no version {}", found.version))
                .with_data(json!({"reason": "version"}))
        })?;
        let picture = prober
            .library()
            .picture(&Wanted::any(media, look.raw.as_ref()))?;
        Ok(Background {
            prober,
            store,
            project,
            photo,
            look,
            size: picture.still.size(),
            upright: draw::upright_of(media),
        })
    }

    /// What `made` draws of the version with the prober's drawer, as the models see it.
    fn drawn(
        &self,
        made: impl FnOnce(&mut StackParts<'_>) -> Result<Pictured, Fault>,
    ) -> Result<Seen, Fault> {
        let pictured = self.prober.with(|drawer| {
            let mut parts = StackParts {
                store: self.store,
                drawer,
                project: self.project,
                photo: self.photo,
                look: self.look,
            };
            made(&mut parts)
        })?;
        Ok(Seen {
            plane: pictured.plane,
            to_picture: pictured.to_picture,
        })
    }
}

impl Pictures for Background<'_> {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn upright(&self) -> Dihedral {
        self.upright
    }

    fn whole(&self, long: u32) -> Result<Seen, Fault> {
        self.drawn(|parts| pictures::display_plane(parts, None, long))
    }

    fn part(&self, rect: Rect, scale: f64) -> Result<Seen, Fault> {
        self.drawn(|parts| pictures::display_rect(parts, None, rect, scale))
    }
}
