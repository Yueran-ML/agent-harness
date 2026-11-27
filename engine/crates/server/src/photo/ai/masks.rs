//! A model's mask made a mask of the picture (photo plan P19, P21; spec §12.6): the mask, in the
//! pixels of the picture that the model was given (`photo::pictures`, whose affine takes those
//! pixels to the picture's), upsampled to the picture, refined by the guided filter
//! (`columbina_retouch::filter::guided`) with the luma of the picture itself, so that its edges
//! are the picture's and not the model's coarser ones, and made bytes: thresholded at one half
//! for a selection ([`Edge::Hard`]), kept as it is for the mask of a layer ([`Edge::Soft`]).
//!
//! The picture is worked by tiles of [`TILE`] pixels, each read with the reach of the filter about
//! it, so that a photo of many megapixels is never held whole in floats. A tile over which the
//! model's mask is flat is taken as it is, and the picture is not drawn for it: the guided filter
//! gives a flat input back as it is.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "places and sides of pixels counted in floats and back, far below 2^24, and shares \
              made bytes once rounded and held to 0..=255"
)]

use columbina_model::layers::{Affine, Hash};
use columbina_pixels::{write_r8, Format, Plane, Rect, Store, TileSet};
use columbina_retouch::filter;

use crate::photo::jobs::JobFailure;

/// The side of the tiles of the picture that a mask is refined by, in its pixels.
pub const TILE: u32 = 1024;

/// The radius of the guided filter, in samples of the model's mask: the window of the filter
/// spans a few of them, which is where the mask is unsure of its edge.
pub const GUIDE_SAMPLES: f64 = 2.0;

/// The largest radius of the guided filter, in pixels of the picture (which bounds the reach
/// that a tile is read with).
pub const MOST_RADIUS: u32 = 32;

/// The ε of the guided filter, of a luma of 0..1: the refinement of the parts of an analysis
/// takes the same (§12.6.4).
pub const EPSILON: f32 = 1e-3;

/// A tile whose model mask spans less than this, over it and its reach, is flat: it is taken as
/// it is.
pub const FLAT: f32 = 1.0 / 64.0;

/// The threshold of a hard mask is a ramp from `LOW` (0) to `HIGH` (255) about one half, so that
/// its edge stays smooth where the refined mask crosses it.
pub const LOW: f32 = 0.4;
pub const HIGH: f32 = 0.6;

/// The weights of the luma of display values (Rec.709, whose primaries the display values of
/// `photo::pictures` are of).
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// A mask that a model gave, in the pixels of the picture that it was given, 0..1, and the
/// affine map from those pixels to the picture's (pixel centres at `i + 0.5` in both).
#[derive(Clone, Debug, PartialEq)]
pub struct ModelMask {
    pub plane: Plane<f32>,
    pub to_picture: Affine,
}

impl ModelMask {
    /// The mask of the corner samples of a set of `cell` pixels (§5.1: sample `(i, j)` lies at
    /// picture `(i·cell, j·cell)`), as a plane whose pixel centres are its samples.
    #[must_use]
    pub fn of_corners(plane: Plane<f32>, cell: u32) -> ModelMask {
        let cell = f64::from(cell.max(1));
        ModelMask {
            plane,
            to_picture: Affine([cell, 0.0, 0.0, cell, -cell / 2.0, -cell / 2.0]),
        }
    }

    /// How many pixels of the picture a sample of it is across: the square root of the area
    /// that its affine gives a sample.
    #[must_use]
    pub fn scale(&self) -> f64 {
        let [a, b, c, d, _, _] = self.to_picture.0;
        (a * d - b * c).abs().sqrt()
    }

    /// The radius of the guided filter that refines it, in pixels of the picture:
    /// [`GUIDE_SAMPLES`] of its samples, at least 1 and at most [`MOST_RADIUS`].
    #[must_use]
    pub fn radius(&self) -> u32 {
        let radius = (GUIDE_SAMPLES * self.scale()).round();
        if radius.is_finite() {
            (radius.max(1.0) as u32).min(MOST_RADIUS)
        } else {
            1
        }
    }
}

/// How a refined mask is made bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Thresholded at one half: a selection of what the model found.
    Hard,
    /// As it is: the mask of a layer, soft where the model is unsure.
    Soft,
}

/// The mask of the picture of `size` that `mask` makes: tile by tile, the model's mask read over
/// the tile and the reach of the filter about it (upsampled bilinearly through the inverse of its
/// affine), refined by the guided filter with the luma that `guide` gives of that rectangle of the
/// picture (where it is not flat), and made bytes by `edge`. `cancelled` is asked before each tile,
/// and `progress` told the share of the tiles done.
///
/// # Errors
/// `cancelled` said so (`cancelled`); the mask's affine has no inverse, or `guide` gives a plane
/// of another size than it was asked (`picture`); and what `guide` fails with.
pub fn refined(
    size: (u32, u32),
    mask: &ModelMask,
    edge: Edge,
    guide: &mut dyn FnMut(Rect) -> Result<Plane<f32>, JobFailure>,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f64),
) -> Result<Plane<u8>, JobFailure> {
    let back = mask.to_picture.inverse().ok_or_else(super::unmapped)?;
    let radius = mask.radius();
    let reach = i64::from(2 * radius);
    let picture = whole(size);
    let mut made = Plane::new(size.0, size.1, 0_u8);
    let tiles = tiles_of(size);
    let count = tiles.len().max(1);
    for (done, core) in tiles.into_iter().enumerate() {
        if cancelled() {
            return Err(super::cancelled());
        }
        let grown = within(
            Rect {
                x0: core.x0 - reach,
                y0: core.y0 - reach,
                x1: core.x1 + reach,
                y1: core.y1 + reach,
            },
            picture,
        );
        let input = upsampled(mask, &back, grown);
        let values = if flat(&input) {
            input
        } else {
            let luma = guide(grown)?;
            if (luma.width, luma.height) != (input.width, input.height) {
                return Err(JobFailure {
                    reason: "picture",
                    message: format!(
                        "the luma of a tile is {}×{}, not the {}×{} asked",
                        luma.width, luma.height, input.width, input.height
                    ),
                    result: None,
                });
            }
            filter::guided(&luma, &input, radius, EPSILON)
        };
        laid(&mut made, &values, grown, core, edge);
        progress((done + 1) as f64 / count as f64);
    }
    Ok(made)
}

/// The rectangle of the whole picture of `size`.
fn whole(size: (u32, u32)) -> Rect {
    Rect {
        x0: 0,
        y0: 0,
        x1: i64::from(size.0),
        y1: i64::from(size.1),
    }
}

/// `rect` cut to `bounds` (empty where nothing of it is inside).
fn within(rect: Rect, bounds: Rect) -> Rect {
    let x0 = rect.x0.max(bounds.x0);
    let y0 = rect.y0.max(bounds.y0);
    Rect {
        x0,
        y0,
        x1: rect.x1.min(bounds.x1).max(x0),
        y1: rect.y1.min(bounds.y1).max(y0),
    }
}

/// How many samples across and down `rect` holds (none for an empty one).
fn size_of(rect: Rect) -> (u32, u32) {
    let side = |from: i64, to: i64| u32::try_from(to - from).unwrap_or(0);
    (side(rect.x0, rect.x1), side(rect.y0, rect.y1))
}

/// The tiles of [`TILE`] pixels that cover a picture of `size`, row after row, those of its right
/// and bottom edges smaller.
fn tiles_of(size: (u32, u32)) -> Vec<Rect> {
    let side = i64::from(TILE);
    let (width, height) = (i64::from(size.0), i64::from(size.1));
    let mut tiles = Vec::new();
    let mut y0 = 0;
    while y0 < height {
        let mut x0 = 0;
        while x0 < width {
            tiles.push(Rect {
                x0,
                y0,
                x1: (x0 + side).min(width),
                y1: (y0 + side).min(height),
            });
            x0 += side;
        }
        y0 += side;
    }
    tiles
}

/// The model's mask read over `rect` of the picture: the centre of each pixel taken back to the
/// mask's pixels by `back` (the inverse of its affine) and read there bilinearly, the edge samples
/// beyond its edges.
fn upsampled(mask: &ModelMask, back: &Affine, rect: Rect) -> Plane<f32> {
    let (width, height) = size_of(rect);
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let (u, v) = back.apply((x as f64 + 0.5, y as f64 + 0.5));
            data.push(bilinear(&mask.plane, u, v));
        }
    }
    Plane {
        width,
        height,
        data,
    }
}

/// `plane` read bilinearly at the point `(u, v)` of its pixels (pixel centres at `i + 0.5`), the
/// edge samples beyond its edges; 0 of a plane of no samples.
fn bilinear(plane: &Plane<f32>, u: f64, v: f64) -> f32 {
    if plane.width == 0 || plane.height == 0 || plane.data.is_empty() {
        return 0.0;
    }
    let (fx, fy) = (u - 0.5, v - 0.5);
    let (left, top) = (fx.floor(), fy.floor());
    let (tx, ty) = ((fx - left) as f32, (fy - top) as f32);
    let (x, y) = (left as i64, top as i64);
    let upper = plane.clamped(x, y) * (1.0 - tx) + plane.clamped(x + 1, y) * tx;
    let lower = plane.clamped(x, y + 1) * (1.0 - tx) + plane.clamped(x + 1, y + 1) * tx;
    upper * (1.0 - ty) + lower * ty
}

/// Whether the values of `plane` span less than [`FLAT`] (so too a plane of none).
fn flat(plane: &Plane<f32>) -> bool {
    let (low, high) = plane
        .data
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
            (low.min(*value), high.max(*value))
        });
    high - low < FLAT
}

/// The values of the tile `core` of `values` (which are of the rectangle `grown` about it) made
/// bytes by `edge` into `made`, the mask of the whole picture.
fn laid(made: &mut Plane<u8>, values: &Plane<f32>, grown: Rect, core: Rect, edge: Edge) {
    let stride = values.width as usize;
    let wide = made.width as usize;
    for y in core.y0..core.y1 {
        let from = (y - grown.y0) as usize * stride;
        let to = y as usize * wide;
        for x in core.x0..core.x1 {
            let value = values.data[from + (x - grown.x0) as usize];
            made.data[to + x as usize] = byte(value, edge);
        }
    }
}

/// A value of a mask, 0..1, made a byte: of a hard mask thresholded at one half, by a ramp from
/// [`LOW`] to [`HIGH`]; of a soft one as it is; 0 for no number.
#[must_use]
pub fn byte(value: f32, edge: Edge) -> u8 {
    if value.is_nan() {
        return 0;
    }
    let share = match edge {
        Edge::Hard => smoothstep(LOW, HIGH, value),
        Edge::Soft => value.clamp(0.0, 1.0),
    };
    (share * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Hermite's smoothstep: 0 at or below `low`, 1 at or above `high`, `3t² − 2t³` between.
fn smoothstep(low: f32, high: f32, value: f32) -> f32 {
    let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The luma of display values.
#[must_use]
pub fn luma(rgb: [f32; 3]) -> f32 {
    LUMA[0] * rgb[0] + LUMA[1] * rgb[1] + LUMA[2] * rgb[2]
}

/// The luma of the pixels of `rect` of the picture, read from `plane` (display values of that
/// rectangle at full resolution, upright, as `pictures::display_rect` draws it) through
/// `to_picture` (the plane's pixels to the picture's): each pixel of the picture is the pixel of
/// the plane that its centre falls in. None where the map has no inverse or `rect` is empty.
#[must_use]
pub fn luma_over(plane: &Plane<[f32; 3]>, to_picture: &Affine, rect: Rect) -> Option<Plane<f32>> {
    let back = to_picture.inverse()?;
    let (width, height) = size_of(rect);
    if width == 0 || height == 0 || plane.width == 0 || plane.height == 0 {
        return None;
    }
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let (u, v) = back.apply((x as f64 + 0.5, y as f64 + 0.5));
            data.push(luma(plane.clamped(u.floor() as i64, v.floor() as i64)));
        }
    }
    Some(Plane {
        width,
        height,
        data,
    })
}

/// Whether `mask` holds nothing.
#[must_use]
pub fn is_empty(mask: &Plane<u8>) -> bool {
    mask.data.iter().all(|value| *value == 0)
}

/// `mask`, of the picture's size, written into the pixel store as an `r8` set of cell 1: its tiles
/// and the set itself stored (every file that an operation names is on disk before it is applied,
/// §5.3), the tiles of nothing left out; the hash of the set.
///
/// # Errors
/// The store cannot write it (`pixels`).
pub fn persisted(store: &Store, mask: &Plane<u8>) -> Result<Hash, JobFailure> {
    let base = TileSet::new(Format::R8, mask.width, mask.height, 1);
    let set =
        write_r8(store, &base, (0, 0), mask, true).map_err(|error| super::from_pixels(&error))?;
    let digest = store
        .put_set(&set)
        .map_err(|error| super::from_pixels(&error))?;
    Ok(Hash(digest.hex()))
}

#[cfg(test)]
mod tests {
    //! The bounds below are guesses until the tests run:
    //!
    //! | test | bound | guessed |
    //! |---|---|---|
    //! | `a_soft_edge_of_the_model_is_snapped_to_the_edge_of_the_picture` | the pixels 2 or more away from the guide's edge, wholly in or out | yes |
    //! | the upsampling tests | 1e-6 of the bilinear values worked out by hand | no |

    use std::cell::{Cell, RefCell};

    use columbina_model::layers::Affine;
    use columbina_pixels::{read_r8, Digest, Format, Plane, Rect, Store};

    use super::{
        byte, is_empty, luma, luma_over, persisted, refined, upsampled, whole, Edge, ModelMask,
    };
    use crate::photo::jobs::JobFailure;

    /// A plane of `width` × `height` whose pixel `(x, y)` is `value(x, y)`.
    fn plane<T: Copy>(width: u32, height: u32, value: impl Fn(u32, u32) -> T) -> Plane<T> {
        let mut data = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                data.push(value(x, y));
            }
        }
        Plane {
            width,
            height,
            data,
        }
    }

    /// The value of the result of a job that should not have failed.
    fn done<T>(result: Result<T, JobFailure>) -> T {
        match result {
            Ok(value) => value,
            Err(failure) => panic!("failed: {} ({})", failure.reason, failure.message),
        }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn a_mask_of_the_model_is_laid_on_the_picture_through_its_affine() {
        // Each pixel of the model's picture is 2 × 2 of the picture's: its columns 0, 1, 1, 0.
        let mask = ModelMask {
            plane: plane(4, 2, |x, _| if x == 1 || x == 2 { 1.0 } else { 0.0 }),
            to_picture: Affine([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]),
        };
        let back = mask.to_picture.inverse().unwrap();
        let laid = upsampled(&mask, &back, whole((8, 4)));
        assert_eq!((laid.width, laid.height), (8, 4));
        // Picture pixel 0 lies over the model's column 0; pixel 2 three quarters of the way to
        // column 1; pixel 3 a quarter past column 1, towards column 2.
        assert!(near(laid.at(0, 0), 0.0));
        assert!(near(laid.at(2, 1), 0.75));
        assert!(near(laid.at(3, 2), 1.0));
        assert!(near(laid.at(7, 3), 0.0));
    }

    #[test]
    fn a_picture_of_the_model_turned_upright_is_taken_back_to_the_picture_as_it_is_stored() {
        // The picture is 3 wide and 2 high as stored; turned a quarter clockwise it is 2 wide and
        // 3 high: stored (x, y) is upright (2 − y, x), so upright (u, v) is stored (v, 2 − u).
        let mask = ModelMask {
            plane: plane(2, 3, |x, y| if (x, y) == (1, 0) { 1.0 } else { 0.0 }),
            to_picture: Affine([0.0, -1.0, 1.0, 0.0, 0.0, 2.0]),
        };
        let back = mask.to_picture.inverse().unwrap();
        let laid = upsampled(&mask, &back, whole((3, 2)));
        assert!(near(laid.at(0, 0), 1.0));
        assert!(near(laid.at(2, 1), 0.0));
        assert!(near(laid.at(1, 0), 0.0));
    }

    #[test]
    fn a_soft_edge_of_the_model_is_snapped_to_the_edge_of_the_picture() {
        // The model's mask (4 pixels of the picture to its pixel) steps down softly between
        // picture columns 32 and 36; the picture's own edge is at column 34.
        let mask = ModelMask {
            plane: plane(16, 4, |x, _| match x {
                0..=7 => 1.0,
                8 => 0.5,
                _ => 0.0,
            }),
            to_picture: Affine([4.0, 0.0, 0.0, 4.0, 0.0, 0.0]),
        };
        let mut guide = |rect: Rect| -> Result<Plane<f32>, JobFailure> {
            let (width, height) = (
                u32::try_from(rect.x1 - rect.x0).unwrap(),
                u32::try_from(rect.y1 - rect.y0).unwrap(),
            );
            let x0 = rect.x0;
            Ok(plane(width, height, |x, _| {
                if i64::from(x) + x0 < 34 {
                    1.0
                } else {
                    0.0
                }
            }))
        };
        let made = done(refined(
            (64, 16),
            &mask,
            Edge::Hard,
            &mut guide,
            &|| false,
            &mut |_| {},
        ));
        for y in 0..16 {
            for x in 0..=31 {
                assert_eq!(made.at(x, y), 255, "at ({x}, {y})");
            }
            for x in 36..64 {
                assert_eq!(made.at(x, y), 0, "at ({x}, {y})");
            }
            assert!(made.at(33, y) > made.at(35, y), "the edge at row {y}");
        }
    }

    #[test]
    fn a_flat_tile_is_taken_as_it_is_and_the_picture_is_not_drawn_for_it() {
        let mask = ModelMask {
            plane: plane(8, 8, |_, _| 1.0),
            to_picture: Affine([4.0, 0.0, 0.0, 4.0, 0.0, 0.0]),
        };
        let asked = Cell::new(0);
        let mut guide = |rect: Rect| -> Result<Plane<f32>, JobFailure> {
            asked.set(asked.get() + 1);
            let (width, height) = (
                u32::try_from(rect.x1 - rect.x0).unwrap(),
                u32::try_from(rect.y1 - rect.y0).unwrap(),
            );
            Ok(plane(width, height, |_, _| 0.5))
        };
        let made = done(refined(
            (32, 32),
            &mask,
            Edge::Soft,
            &mut guide,
            &|| false,
            &mut |_| {},
        ));
        assert_eq!(asked.get(), 0);
        assert!(made.data.iter().all(|value| *value == 255));
    }

    #[test]
    fn a_picture_is_refined_by_tiles_each_read_with_the_reach_of_the_filter() {
        // Blocks of 4 × 4 pixels, alternately in and out: no tile is flat. The radius is 2
        // samples of 4 pixels, 8 pixels, so a tile is read 16 pixels beyond it each way.
        let mask = ModelMask {
            plane: plane(525, 2, |x, y| if (x + y) % 2 == 0 { 1.0 } else { 0.0 }),
            to_picture: Affine([4.0, 0.0, 0.0, 4.0, 0.0, 0.0]),
        };
        let rects = RefCell::new(Vec::new());
        let mut guide = |rect: Rect| -> Result<Plane<f32>, JobFailure> {
            rects.borrow_mut().push(rect);
            let (width, height) = (
                u32::try_from(rect.x1 - rect.x0).unwrap(),
                u32::try_from(rect.y1 - rect.y0).unwrap(),
            );
            Ok(plane(width, height, |_, _| 0.5))
        };
        let shares = RefCell::new(Vec::new());
        let made = done(refined(
            (2100, 8),
            &mask,
            Edge::Hard,
            &mut guide,
            &|| false,
            &mut |share| shares.borrow_mut().push(share),
        ));
        assert_eq!((made.width, made.height), (2100, 8));
        assert_eq!(
            *rects.borrow(),
            vec![
                Rect {
                    x0: 0,
                    y0: 0,
                    x1: 1040,
                    y1: 8
                },
                Rect {
                    x0: 1008,
                    y0: 0,
                    x1: 2064,
                    y1: 8
                },
                Rect {
                    x0: 2032,
                    y0: 0,
                    x1: 2100,
                    y1: 8
                },
            ]
        );
        let shares = shares.borrow();
        assert_eq!(shares.len(), 3);
        assert!(
            (shares[2] - 1.0).abs() < 1e-12,
            "the last share is {}",
            shares[2]
        );
    }

    #[test]
    fn a_cancel_stops_the_refinement_before_its_next_tile() {
        let mask = ModelMask {
            plane: plane(8, 8, |x, _| if x < 4 { 1.0 } else { 0.0 }),
            to_picture: Affine([4.0, 0.0, 0.0, 4.0, 0.0, 0.0]),
        };
        let mut guide = |_: Rect| -> Result<Plane<f32>, JobFailure> { panic!("nothing is drawn") };
        let Err(failed) = refined(
            (32, 32),
            &mask,
            Edge::Hard,
            &mut guide,
            &|| true,
            &mut |_| {},
        ) else {
            panic!("a cancelled refinement is done");
        };
        assert_eq!(failed.reason, "cancelled");
    }

    #[test]
    fn a_hard_mask_is_thresholded_at_one_half_and_a_soft_one_kept() {
        assert_eq!(byte(0.3, Edge::Hard), 0);
        // One half is the middle of the ramp; 0.4 and 0.6 in f32 put it a hair below 127.5.
        assert!(matches!(byte(0.5, Edge::Hard), 127 | 128));
        assert_eq!(byte(0.7, Edge::Hard), 255);
        assert_eq!(byte(0.3, Edge::Soft), 77);
        assert_eq!(byte(1.5, Edge::Soft), 255);
        assert_eq!(byte(f32::NAN, Edge::Soft), 0);
    }

    #[test]
    fn the_luma_of_a_rectangle_is_read_through_the_affine_of_its_plane() {
        // A plane of the rectangle from (10, 20) to (13, 22), as it is stored.
        let drawn = plane(3, 2, |x, y| [x as f32 / 4.0, y as f32 / 2.0, 0.5]);
        let rect = Rect {
            x0: 10,
            y0: 20,
            x1: 13,
            y1: 22,
        };
        let read = luma_over(&drawn, &Affine([1.0, 0.0, 0.0, 1.0, 10.0, 20.0]), rect).unwrap();
        assert_eq!((read.width, read.height), (3, 2));
        assert!(near(read.at(2, 1), luma(drawn.at(2, 1))));
        assert!(near(read.at(0, 0), luma(drawn.at(0, 0))));
    }

    #[test]
    fn a_mask_persisted_is_an_r8_set_of_cell_one_of_its_size() {
        let store = Store::in_memory();
        let mask = plane(300, 10, |x, _| if x > 260 { 255 } else { 0 });
        assert!(!is_empty(&mask));
        let hash = done(persisted(&store, &mask));
        let set = store.set(&Digest::parse(&hash.0).unwrap()).unwrap();
        assert_eq!(set.format, Format::R8);
        assert_eq!((set.width, set.height, set.cell), (300, 10, 1));
        let back = read_r8(&store, &set, whole((300, 10)), 0).unwrap();
        assert_eq!(back, mask);
    }
}
