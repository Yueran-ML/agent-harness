//! Lines and dots that a page has the view draw over its picture: the motion path of a clip in
//! the timeline viewer of the Edit page, and the crop box of the Photo page with the picture
//! outside it shaded (`view.overlay` of `PROTOCOL.md`); and what the tools of the Photo page,
//! which the engine runs, draw there: the rings of a brush, and the marching ants about a
//! selection.
//!
//! The page says what is where, in pixels of the picture from its top left corner (a pixel's
//! centre at `.5`, as the pointer is told); the view says how each kind of mark looks, so that
//! every page draws the same line and the same dots. The marks are the view's, not a frame's:
//! they are drawn over whichever composed picture of their size the view shows, and drawn again
//! as they change, without a new picture. Nothing hits them: the page, which made them, knows
//! where they are.
//!
//! Each mark is drawn twice, a dark one under a light one a little smaller, so that it is seen
//! over a bright picture and over a dark one; the marching ants are drawn once, their dashes light
//! and dark in turn, which is seen over any picture. The colours and the sizes are choices of this
//! project, made without the manual (which shows a path and its points, not their pixels).

use crate::window_overlay::Primitive;
use crate::ViewportMap;

/// How long a dash of the marching ants is, in device pixels: light ones and dark ones in turn.
pub const DASH: f64 = 4.0;
/// The most pieces of dashes that the marching ants are drawn with. Outlines that would take more
/// are simplified, twice as far each time, until they fit.
pub const ANTS_MOST: usize = 40_000;
/// The farthest that outlines are simplified, in device pixels: beyond any view, so that every
/// outline but those that cross the whole of one is a speck by then.
const COARSEST: f64 = 65_536.0;

/// How wide a line of the marks is, in device pixels.
pub const LINE_WIDTH: f32 = 1.5;
/// How much wider the dark line under it is, and how much larger the dark disk under a dot, in
/// device pixels each side.
pub const HALO: f32 = 1.0;
/// The colour of a line, and of the dots that have no other.
const LIGHT: [f32; 3] = [1.0, 1.0, 1.0];
/// The colour under every mark.
const DARK: [f32; 3] = [0.0, 0.0, 0.0];
/// How much of the picture outside a shaded rectangle is covered by black: what Lightroom's crop
/// tool dims outside its box looks like, chosen by eye.
pub const SHADE: f32 = 0.6;

/// What a dot marks, which says how it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DotKind {
    /// A place on a line at one frame: small, so that their spacing shows the speed.
    Tick,
    /// A key: larger, to be pressed.
    Key,
    /// The key that is being dragged.
    Active,
    /// The place at the playhead.
    Current,
}

impl DotKind {
    /// The radius of its disk in device pixels, and its colour.
    #[must_use]
    pub fn look(self) -> (f32, [f32; 3]) {
        match self {
            Self::Tick => (2.0, LIGHT),
            Self::Key => (4.5, LIGHT),
            Self::Active => (5.5, [1.0, 0.62, 0.12]),
            Self::Current => (3.5, [1.0, 0.3, 0.24]),
        }
    }
}

/// Dots of one kind, in pixels of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Dots {
    pub kind: DotKind,
    pub at: Vec<[f64; 2]>,
}

/// A circle drawn as an outline, in pixels of the picture: the brush of a tool, or the ring of its
/// hardness within it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub centre: [f64; 2],
    pub radius: f64,
}

/// What a page, or a tool of the engine, has the view draw over its picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    /// The size of the picture that the marks were made for. They are drawn over a picture of
    /// this size and over no other, where they would lie elsewhere than they were meant to.
    pub picture: (u32, u32),
    /// Lines, each through its points in order, in pixels of the picture.
    pub lines: Vec<Vec<[f64; 2]>>,
    /// Dots, drawn in this order over the lines and the rings: the last lie on top.
    pub dots: Vec<Dots>,
    /// A rectangle of the picture, left, top, width and height in its pixels, outside which the
    /// picture is darkened by [`SHADE`] under the lines and the dots; or none.
    pub shade: Option<[f64; 4]>,
    /// Circles drawn as outlines, in pixels of the picture: the brush and its inner hardness
    /// ring. Each is drawn light over a dark one, as a line is, over the lines.
    pub rings: Vec<Ring>,
    /// Closed polylines drawn dashed in black and white, the dashes moved by `ants_phase` device
    /// pixels: marching ants. In pixels of the picture, each closed back to its first point, and
    /// drawn under the lines.
    pub ants: Vec<Vec<[f64; 2]>>,
    /// How far along their outlines the dashes of the ants are moved, in device pixels.
    pub ants_phase: f32,
}

impl Marks {
    /// Whether the marks are drawn over the picture that `map` places: one of their size.
    #[must_use]
    pub fn fits(&self, map: ViewportMap) -> bool {
        self.picture == map.picture
    }

    /// What is drawn for the marks where `map` places the picture: the strokes of the lines,
    /// the outlines of the rings, then the disks of the dots, in device pixels. With `under`, the
    /// dark marks that lie beneath them, each larger by [`HALO`]; a line's and a ring's are as
    /// long, and drawn wider by the painter; and, first of all, the shade: four rectangles about
    /// the one that is not shaded, which meet on the same device edges and so cover each pixel
    /// once. Without it, the marching ants come first, under the lines: they have no dark marks
    /// beneath them, their dashes being dark and light in turn.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "quantize once for the CPU and the GPU, as the Window controls do"
    )]
    pub(crate) fn primitives(&self, map: ViewportMap, under: bool) -> Vec<Primitive> {
        let device = |point: [f64; 2]| {
            let (x, y) = map.to_device((point[0], point[1]));
            [x as f32, y as f32]
        };
        let colour = |own: [f32; 3]| if under { DARK } else { own };
        let mut out = Vec::new();
        if let Some(shade) = self.shade.filter(|_| under) {
            out.extend(self.shaded(shade, map));
        }
        if !under {
            out.extend(self.marching(map));
        }
        for line in &self.lines {
            out.extend(line.windows(2).filter_map(|ends| {
                Primitive::stroke(device(ends[0]), device(ends[1]), colour(LIGHT))
            }));
        }
        let scale = device_per_pixel(map);
        out.extend(self.rings.iter().filter_map(|ring| {
            Primitive::ring(
                device(ring.centre),
                (ring.radius * scale) as f32,
                colour(LIGHT),
            )
        }));
        for dots in &self.dots {
            let (radius, own) = dots.kind.look();
            let radius = (if under { radius + HALO } else { radius }) * map.ui_scale;
            out.extend(
                dots.at
                    .iter()
                    .map(|at| device(*at))
                    .filter(|centre| centre.iter().all(|v| v.is_finite()))
                    .map(|centre| Primitive::dot(centre, radius, colour(own))),
            );
        }
        out
    }

    /// The rectangles that shade the picture about `rect` (left, top, width, height in its
    /// pixels, kept within it), in device pixels: above, below, left and right of it.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "quantize once for the CPU and the GPU, as the Window controls do"
    )]
    fn shaded(&self, rect: [f64; 4], map: ViewportMap) -> Vec<Primitive> {
        let (width, height) = (f64::from(self.picture.0), f64::from(self.picture.1));
        if !rect.iter().all(|v| v.is_finite()) {
            return Vec::new();
        }
        let left = rect[0].clamp(0.0, width);
        let top = rect[1].clamp(0.0, height);
        let right = (rect[0] + rect[2].max(0.0)).clamp(left, width);
        let bottom = (rect[1] + rect[3].max(0.0)).clamp(top, height);
        let device = |x: f64, y: f64| {
            let (x, y) = map.to_device((x, y));
            [x as f32, y as f32]
        };
        [
            (0.0, 0.0, width, top),
            (0.0, bottom, width, height),
            (0.0, top, left, bottom),
            (right, top, width, bottom),
        ]
        .into_iter()
        .filter_map(|(x0, y0, x1, y1)| {
            Primitive::shade(device(x0, y0), device(x1, y1), DARK, SHADE)
        })
        .collect()
    }

    /// The marching ants where `map` places the picture: along each outline, closed, dashes of
    /// [`DASH`] device pixels light and dark in turn, moved along by `ants_phase`, each drawn as
    /// a stroke on each side that it lies on, and only where it may be seen. At most
    /// [`ANTS_MOST`] strokes: outlines that would take more are simplified, twice as far each
    /// time, until they fit.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "quantize once for the CPU and the GPU, as the Window controls do"
    )]
    fn marching(&self, map: ViewportMap) -> Vec<Primitive> {
        let seen = seen(map);
        if self.ants.is_empty() || seen[0] > seen[2] || seen[1] > seen[3] {
            return Vec::new();
        }
        let phase = f64::from(self.ants_phase);
        let phase = if phase.is_finite() { phase } else { 0.0 };
        let outlines: Vec<Vec<[f64; 2]>> = self
            .ants
            .iter()
            .map(|outline| on_device(outline, map))
            .collect();
        let mut tolerance = 0.0_f64;
        let mut fitted: Option<Vec<Vec<[f64; 2]>>> = None;
        while tolerance < COARSEST
            && pieces(
                fitted.as_deref().unwrap_or(outlines.as_slice()),
                phase,
                seen,
            ) > ANTS_MOST
        {
            tolerance = (tolerance * 2.0).max(0.5);
            fitted = Some(
                outlines
                    .iter()
                    .filter_map(|outline| simplified(outline, tolerance))
                    .collect(),
            );
        }
        let narrow = |point: [f64; 2]| point.map(|value| value as f32);
        let mut out = Vec::new();
        for outline in fitted.as_deref().unwrap_or(outlines.as_slice()) {
            dashes(outline, phase, seen, |from, to, light| {
                if out.len() < ANTS_MOST {
                    let colour = if light { LIGHT } else { DARK };
                    out.extend(Primitive::stroke(narrow(from), narrow(to), colour));
                }
            });
        }
        out
    }
}

/// How many device pixels a pixel of the picture is where `map` places it: the mean of its two
/// scales, which differ only by the rounding of the edges of a fitted picture.
fn device_per_pixel(map: ViewportMap) -> f64 {
    f64::midpoint(
        f64::from(map.dest[2]) / f64::from(map.picture.0),
        f64::from(map.dest[3]) / f64::from(map.picture.1),
    )
}

/// The part of the surface that the picture is drawn on, in device pixels (left, top, right,
/// bottom), with a margin about it for the ends of a stroke: what lies beyond it is not seen.
fn seen(map: ViewportMap) -> [f64; 4] {
    let [left, top, width, height] = map.dest.map(f64::from);
    let margin = 2.0 * DASH;
    [
        left.max(0.0) - margin,
        top.max(0.0) - margin,
        (left + width).min(f64::from(map.surface.0)) + margin,
        (top + height).min(f64::from(map.surface.1)) + margin,
    ]
}

/// An outline of the picture in device pixels where `map` places it, without the points that
/// are no numbers.
fn on_device(outline: &[[f64; 2]], map: ViewportMap) -> Vec<[f64; 2]> {
    outline
        .iter()
        .map(|point| map.to_device((point[0], point[1])))
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .map(|(x, y)| [x, y])
        .collect()
}

/// How many strokes the dashes of `outlines` are drawn with, at most.
fn pieces(outlines: &[Vec<[f64; 2]>], phase: f64, seen: [f64; 4]) -> usize {
    let mut count = 0;
    for outline in outlines {
        dashes(outline, phase, seen, |_, _, _| {
            count += 1;
        });
    }
    count
}

/// The dashes of the closed `outline` (in device pixels), [`DASH`] long, light and dark in turn
/// from `phase` along it: each piece of a dash that lies on a side of it and within `seen` is
/// handed to `piece`, with its ends and whether it is light, in their order along the outline.
/// Only the part of each side that is within `seen` is walked, so that a side far longer than
/// any view takes no longer than one across it.
fn dashes(
    outline: &[[f64; 2]],
    phase: f64,
    seen: [f64; 4],
    mut piece: impl FnMut([f64; 2], [f64; 2], bool),
) {
    let mut along = 0.0_f64;
    for (index, &from) in outline.iter().enumerate() {
        let to = outline[(index + 1) % outline.len()];
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        if let Some((enter, leave)) = crossing(from, to, seen).filter(|_| length > 0.0) {
            let at = |walked: f64| {
                let share = enter + walked / length;
                [
                    from[0] + share * (to[0] - from[0]),
                    from[1] + share * (to[1] - from[1]),
                ]
            };
            // Where the part seen begins in the period of a light dash and a dark one.
            let base = (along + enter * length - phase).rem_euclid(2.0 * DASH);
            let span = (leave - enter) * length;
            let mut walked = 0.0_f64;
            while walked < span {
                let position = base + walked;
                let next = (walked + DASH - position.rem_euclid(DASH)).min(span);
                if next <= walked {
                    break;
                }
                piece(at(walked), at(next), position.rem_euclid(2.0 * DASH) < DASH);
                walked = next;
            }
        }
        along += length;
    }
}

/// The shares of the way from `from` to `to` where the segment enters `seen` (left, top, right,
/// bottom) and where it leaves it; none where it does not cross it.
fn crossing(from: [f64; 2], to: [f64; 2], seen: [f64; 4]) -> Option<(f64, f64)> {
    let across = within((0.0, 1.0), from[0], to[0] - from[0], (seen[0], seen[2]))?;
    within(across, from[1], to[1] - from[1], (seen[1], seen[3]))
}

/// `span`, shares of the way along a segment, narrowed to where the segment, starting at `start`
/// and moving by `delta` along one axis, is within `bounds` on it; none where it never is.
fn within(span: (f64, f64), start: f64, delta: f64, bounds: (f64, f64)) -> Option<(f64, f64)> {
    let (low, high) = bounds;
    if delta == 0.0 {
        return (low..=high).contains(&start).then_some(span);
    }
    let (a, b) = ((low - start) / delta, (high - start) / delta);
    let (enter, leave) = if a < b { (a, b) } else { (b, a) };
    let span = (span.0.max(enter), span.1.min(leave));
    (span.0 <= span.1).then_some(span)
}

/// `outline` with fewer points, each kept at least `tolerance` from the one kept before it, the
/// first always kept; none where the whole of it lies within `tolerance` each way, a speck at
/// that size.
fn simplified(outline: &[[f64; 2]], tolerance: f64) -> Option<Vec<[f64; 2]>> {
    let first = *outline.first()?;
    let (low, high) = outline.iter().fold((first, first), |(low, high), point| {
        (
            [low[0].min(point[0]), low[1].min(point[1])],
            [high[0].max(point[0]), high[1].max(point[1])],
        )
    });
    if high[0] - low[0] < tolerance && high[1] - low[1] < tolerance {
        return None;
    }
    let mut last = first;
    let mut kept = vec![first];
    for &point in &outline[1..] {
        if (point[0] - last[0]).hypot(point[1] - last[1]) >= tolerance {
            kept.push(point);
            last = point;
        }
    }
    Some(kept)
}

#[cfg(test)]
mod tests {
    // Bounds of these tests that were guesses until they were run (the other numbers are worked
    // out exactly); the first run (2026-11-28) gave what each says, and each is kept:
    //
    // | test                                 | bound            | why a guess        | measured |
    // |--------------------------------------|------------------|--------------------|----------|
    // | only_the_dashes_that_may_be_seen_... | 206..=210 pieces | rounding of shares | 208      |
    // | ants_of_too_many_dashes_are_simpl... | 1..=2000 pieces  | how far simplified | 330      |

    use super::*;
    use crate::Viewport;

    /// A picture of 200 by 100 shown twice as large in a view of 400 by 300: 50 black pixels
    /// above and below it.
    fn map() -> ViewportMap {
        Viewport::Fit.map((400, 300), (200, 100), 0).unwrap()
    }

    fn marks() -> Marks {
        Marks {
            picture: (200, 100),
            lines: vec![vec![
                [10.0, 20.0],
                [110.0, 20.0],
                [110.0, 20.0],
                [110.0, 70.0],
            ]],
            dots: vec![
                Dots {
                    kind: DotKind::Tick,
                    at: vec![[60.0, 20.0]],
                },
                Dots {
                    kind: DotKind::Key,
                    at: vec![[10.0, 20.0], [110.0, 70.0]],
                },
                Dots {
                    kind: DotKind::Current,
                    at: vec![[110.0, 20.0]],
                },
            ],
            shade: None,
            ..Marks::default()
        }
    }

    #[test]
    fn marks_are_drawn_over_a_picture_of_their_size_only() {
        assert_eq!(map().dest, [0.0, 50.0, 400.0, 200.0]);
        assert!(marks().fits(map()));
        let other = Viewport::Fit.map((400, 300), (100, 200), 0).unwrap();
        assert!(!marks().fits(other));
    }

    #[test]
    fn a_line_is_a_stroke_between_each_two_of_its_points_that_differ() {
        let drawn = marks().primitives(map(), false);
        let strokes: Vec<_> = drawn.iter().filter(|p| p.kind > 2.5).collect();
        // The piece between the two points that are one place has no direction: it is left out.
        assert_eq!(strokes.len(), 2);
        // A point of the picture is where the map puts it: twice as far, 50 pixels down.
        assert_eq!(strokes[0].geometry.centre, [20.0, 90.0]);
        assert_eq!(strokes[0].geometry.inverse, [200.0, 0.0, 0.0, 0.0]);
        assert_eq!(strokes[1].geometry.centre, [220.0, 90.0]);
        assert_eq!(strokes[1].geometry.inverse, [0.0, 100.0, 0.0, 0.0]);
        for stroke in &strokes {
            assert_eq!(stroke.colour, LIGHT);
        }
        // On the stroke a pixel is covered whole, and one well beside it not at all.
        assert!((strokes[0].alpha([120.5, 90.5], LINE_WIDTH) - 0.75).abs() < 1e-6);
        assert!((strokes[0].alpha([120.5, 90.0], LINE_WIDTH) - 1.0).abs() < 1e-6);
        assert!(strokes[0].alpha([120.5, 93.5], LINE_WIDTH).abs() < 1e-6);
    }

    #[test]
    fn dots_are_disks_of_their_kind_in_the_order_given_after_the_lines() {
        let drawn = marks().primitives(map(), false);
        let dots: Vec<_> = drawn.iter().filter(|p| p.kind < 2.5).collect();
        assert_eq!(drawn.len(), 2 + 4);
        assert!(drawn[..2].iter().all(|p| p.kind > 2.5));
        let places: Vec<_> = dots.iter().map(|p| p.geometry.centre).collect();
        assert_eq!(
            places,
            [[120.0, 90.0], [20.0, 90.0], [220.0, 190.0], [220.0, 90.0]]
        );
        let sizes: Vec<_> = dots.iter().map(|p| p.geometry.scale).collect();
        assert_eq!(sizes, [2.0, 4.5, 4.5, 3.5]);
        assert_eq!(dots[0].colour, LIGHT);
        assert_eq!(dots[3].colour, DotKind::Current.look().1);
        // A disk covers the pixels within its radius, and none a pixel beyond it.
        assert!((dots[1].alpha([20.5, 90.5], LINE_WIDTH) - 1.0).abs() < 1e-6);
        assert!((dots[1].alpha([24.0, 90.0], LINE_WIDTH) - 1.0).abs() < 1e-6);
        assert!(dots[1].alpha([25.5, 90.0], LINE_WIDTH).abs() < 1e-6);
    }

    #[test]
    fn the_marks_beneath_are_dark_and_larger() {
        let over = marks().primitives(map(), false);
        let under = marks().primitives(map(), true);
        assert_eq!(over.len(), under.len());
        for (light, dark) in over.iter().zip(&under) {
            assert_eq!(dark.colour, DARK);
            assert_eq!(light.geometry.centre, dark.geometry.centre);
            if light.kind < 2.5 {
                assert!((dark.geometry.scale - light.geometry.scale - HALO).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn a_place_that_is_no_number_is_not_drawn() {
        let odd = Marks {
            picture: (200, 100),
            lines: vec![vec![[f64::NAN, 0.0], [10.0, 10.0]]],
            dots: vec![Dots {
                kind: DotKind::Key,
                at: vec![[f64::INFINITY, 0.0], [5.0, 5.0]],
            }],
            shade: None,
            ..Marks::default()
        };
        let drawn = odd.primitives(map(), false);
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].geometry.centre, [10.0, 60.0]);
    }

    #[test]
    fn the_shade_covers_the_picture_about_its_rectangle_once_under_the_marks() {
        let shaded = Marks {
            shade: Some([50.0, 20.0, 100.0, 40.0]),
            ..marks()
        };
        // Over the marks, nothing is shaded; under them, the shade comes first.
        assert_eq!(
            shaded.primitives(map(), false).len(),
            marks().primitives(map(), false).len()
        );
        let under = shaded.primitives(map(), true);
        assert_eq!(under.len(), marks().primitives(map(), true).len() + 4);
        let rectangles: Vec<_> = under[..4].iter().collect();
        assert!(rectangles.iter().all(|p| p.kind > 3.5 && p.colour == DARK));
        // The picture lies 50 device pixels down and is shown twice as large: a pixel of the
        // screen is in one rectangle at most, and in none inside the crop.
        let covered = |at: [f32; 2]| {
            rectangles
                .iter()
                .map(|p| p.alpha(at, LINE_WIDTH))
                .filter(|alpha| *alpha > 0.0)
                .count()
        };
        // Inside: from (100, 90) to (300, 170) on the screen.
        assert_eq!(covered([200.5, 130.5]), 0);
        assert_eq!(covered([100.5, 90.5]), 0);
        // Above, below, at the left and at the right, and at the corners: once each.
        for at in [
            [200.5, 60.5],
            [200.5, 200.5],
            [50.5, 130.5],
            [350.5, 130.5],
            [10.5, 60.5],
            [390.5, 240.5],
            [99.5, 89.5],
            [300.5, 170.5],
        ] {
            assert_eq!(covered(at), 1, "{at:?}");
        }
        let alpha = rectangles
            .iter()
            .map(|p| p.alpha([200.5, 60.5], LINE_WIDTH))
            .fold(0.0_f32, f32::max);
        assert!((alpha - SHADE).abs() < 1e-6);
        // A rectangle as large as the picture shades nothing, and one off it all of it.
        let whole = Marks {
            shade: Some([0.0, 0.0, 200.0, 100.0]),
            ..marks()
        };
        assert_eq!(
            whole.primitives(map(), true).len(),
            marks().primitives(map(), true).len()
        );
        let none = Marks {
            shade: Some([500.0, 500.0, 10.0, 10.0]),
            ..marks()
        };
        let drawn = none.primitives(map(), true);
        assert!(drawn[0].alpha([200.5, 130.5], LINE_WIDTH) > 0.0);
        // One that is no number shades nothing.
        let odd = Marks {
            shade: Some([f64::NAN, 0.0, 10.0, 10.0]),
            ..marks()
        };
        assert_eq!(
            odd.primitives(map(), true).len(),
            marks().primitives(map(), true).len()
        );
    }

    /// Marks of nothing but `rings` and `ants`, for the picture of [`map`].
    fn photo(rings: Vec<Ring>, ants: Vec<Vec<[f64; 2]>>, phase: f32) -> Marks {
        Marks {
            picture: (200, 100),
            rings,
            ants,
            ants_phase: phase,
            ..Marks::default()
        }
    }

    /// A square of 50 pixels of the picture, 100 device pixels on a side as [`map`] shows it.
    fn square() -> Vec<[f64; 2]> {
        vec![[10.0, 10.0], [60.0, 10.0], [60.0, 60.0], [10.0, 60.0]]
    }

    /// Where each primitive begins, which way it goes and how it looks.
    type Drawn = Vec<([f32; 2], [f32; 4], [f32; 3])>;

    fn drawn(primitives: &[Primitive]) -> Drawn {
        primitives
            .iter()
            .map(|p| (p.geometry.centre, p.geometry.inverse, p.colour))
            .collect()
    }

    #[test]
    fn marks_of_nothing_draw_nothing() {
        let nothing = Marks {
            picture: (200, 100),
            ..Marks::default()
        };
        assert_eq!(drawn(&nothing.primitives(map(), false)), Drawn::new());
        assert_eq!(drawn(&nothing.primitives(map(), true)), Drawn::new());
    }

    #[test]
    fn a_ring_is_an_outline_of_its_radius_drawn_light_over_a_dark_one() {
        let rings = vec![
            Ring {
                centre: [100.0, 50.0],
                radius: 20.0,
            },
            Ring {
                centre: [100.0, 50.0],
                radius: 10.0,
            },
        ];
        // Not named `marks`: that would hide the function `marks`, which is called below.
        let ringed = photo(rings, vec![], 0.0);
        let over = ringed.primitives(map(), false);
        let under = ringed.primitives(map(), true);
        // Each an ellipse outline about the centre, twice as large as in the picture, the dark one
        // as large as the light one (the painter draws it wider).
        assert_eq!(over.len(), 2);
        assert_eq!(under.len(), 2);
        assert!(over.iter().chain(&under).all(|p| p.kind < 0.5));
        let sizes: Vec<_> = over
            .iter()
            .chain(&under)
            .map(|p| p.geometry.scale)
            .collect();
        assert_eq!(sizes, [40.0, 20.0, 40.0, 20.0]);
        for (light, dark) in over.iter().zip(&under) {
            assert_eq!(light.geometry.centre, [200.0, 150.0]);
            assert_eq!(dark.geometry.centre, light.geometry.centre);
            assert_eq!(light.colour, LIGHT);
            assert_eq!(dark.colour, DARK);
        }
        // A pixel on the ring is covered whole; its middle, and a pixel well beside it, not.
        let ring = &over[0];
        assert!((ring.alpha([240.0, 150.0], LINE_WIDTH) - 1.0).abs() < 1e-6);
        assert!((ring.alpha([200.0, 110.0], LINE_WIDTH) - 1.0).abs() < 1e-6);
        assert!(ring.alpha([200.0, 150.0], LINE_WIDTH).abs() < 1e-6);
        assert!(ring.alpha([243.0, 150.0], LINE_WIDTH).abs() < 1e-6);
        assert!(ring.alpha([220.0, 150.0], LINE_WIDTH).abs() < 1e-6);
        // The rings lie over the lines and under the dots.
        let both = Marks {
            rings: vec![Ring {
                centre: [100.0, 50.0],
                radius: 20.0,
            }],
            ..marks()
        };
        let kinds: Vec<_> = both
            .primitives(map(), false)
            .iter()
            .map(|p| p.kind)
            .collect();
        assert_eq!(kinds, [3.0, 3.0, 0.0, 2.0, 2.0, 2.0, 2.0]);
    }

    #[test]
    fn a_ring_of_no_size_or_no_place_is_not_drawn() {
        let rings = vec![
            Ring {
                centre: [100.0, 50.0],
                radius: 0.0,
            },
            Ring {
                centre: [100.0, 50.0],
                radius: -3.0,
            },
            Ring {
                centre: [f64::NAN, 50.0],
                radius: 3.0,
            },
            Ring {
                centre: [100.0, 50.0],
                radius: f64::INFINITY,
            },
        ];
        let marks = photo(rings, vec![], 0.0);
        assert_eq!(drawn(&marks.primitives(map(), false)), Drawn::new());
        assert_eq!(drawn(&marks.primitives(map(), true)), Drawn::new());
    }

    #[test]
    fn the_ants_are_dashes_of_four_device_pixels_light_and_dark_in_turn_about_their_outline() {
        let marks = photo(vec![], vec![square()], 0.0);
        let ants = marks.primitives(map(), false);
        // 400 device pixels about the square, closed: 100 dashes, each a stroke, and nothing
        // beneath them.
        assert_eq!(ants.len(), 100);
        assert_eq!(drawn(&marks.primitives(map(), true)), Drawn::new());
        assert!(ants.iter().all(|p| (p.kind - 3.0).abs() < 1e-6));
        for (index, dash) in ants.iter().enumerate() {
            let colour = if index % 2 == 0 { LIGHT } else { DARK };
            assert_eq!(dash.colour, colour, "{index}");
            let length = dash.geometry.inverse[0].hypot(dash.geometry.inverse[1]);
            assert!((length - 4.0).abs() < 1e-6, "{index}: {length}");
        }
        // From the first corner rightward, and last up the left side back to it.
        assert_eq!(
            drawn(&ants[..2]),
            [
                ([20.0, 70.0], [4.0, 0.0, 0.0, 0.0], LIGHT),
                ([24.0, 70.0], [4.0, 0.0, 0.0, 0.0], DARK),
            ]
        );
        assert_eq!(
            drawn(&ants[24..26]),
            [
                ([116.0, 70.0], [4.0, 0.0, 0.0, 0.0], LIGHT),
                ([120.0, 70.0], [0.0, 4.0, 0.0, 0.0], DARK),
            ]
        );
        assert_eq!(
            drawn(&ants[99..]),
            [([20.0, 74.0], [0.0, -4.0, 0.0, 0.0], DARK)]
        );
    }

    #[test]
    fn the_phase_moves_the_dashes_along_their_outline() {
        let still = photo(vec![], vec![square()], 0.0).primitives(map(), false);
        let moved = photo(vec![], vec![square()], 2.0).primitives(map(), false);
        // Each side now begins and ends with half a dash: one piece more on each.
        assert_eq!(moved.len(), still.len() + 4);
        // Half a dark dash at the first corner, then the first light dash, 2 pixels further on.
        assert_eq!(
            drawn(&moved[..3]),
            [
                ([20.0, 70.0], [2.0, 0.0, 0.0, 0.0], DARK),
                ([22.0, 70.0], [4.0, 0.0, 0.0, 0.0], LIGHT),
                ([26.0, 70.0], [4.0, 0.0, 0.0, 0.0], DARK),
            ]
        );
        // A dash that turns a corner is drawn on both sides of it: half light before the
        // corner, half light after it.
        assert_eq!(
            drawn(&moved[25..27]),
            [
                ([118.0, 70.0], [2.0, 0.0, 0.0, 0.0], LIGHT),
                ([120.0, 70.0], [0.0, 2.0, 0.0, 0.0], LIGHT),
            ]
        );
        // A whole period on (a light dash and a dark one), the dashes are where they were; and
        // a phase that is no number moves nothing.
        for phase in [8.0, -8.0, f32::NAN] {
            let again = photo(vec![], vec![square()], phase).primitives(map(), false);
            assert_eq!(drawn(&again), drawn(&still), "{phase}");
        }
    }

    #[test]
    fn only_the_dashes_that_may_be_seen_are_drawn() {
        // Beyond the view, to the right of the picture: nothing.
        let away = photo(
            vec![],
            vec![vec![[1000.0, 10.0], [1100.0, 10.0], [1100.0, 60.0]]],
            0.0,
        );
        assert_eq!(drawn(&away.primitives(map(), false)), Drawn::new());
        // A side far longer than the view each way: only what lies across the view and its
        // margins (416 device pixels) is drawn, out and back.
        let across = photo(vec![], vec![vec![[-1e6, 20.0], [1e6, 20.0]]], 0.0);
        let crossed = across.primitives(map(), false);
        assert!((206..=210).contains(&crossed.len()), "{}", crossed.len());
        assert!(crossed
            .iter()
            .all(|p| (-9.0..=409.0).contains(&p.geometry.centre[0])));
        // A picture beside the view, none of it on the surface, shows no ants.
        let aside = Viewport::Scale {
            scale: 1.0,
            center: [5.0, 0.5],
        }
        .map((400, 300), (200, 100), 0)
        .unwrap();
        let marks = photo(vec![], vec![square()], 0.0);
        assert_eq!(drawn(&marks.primitives(aside, false)), Drawn::new());
    }

    #[test]
    fn ants_of_too_many_dashes_are_simplified_until_they_fit() {
        // A zigzag across the picture a pixel high, of 100 000 points 0.004 device pixels apart
        // and 2 high: a stroke for each of its sides at least, far more than may be drawn.
        let zigzag: Vec<[f64; 2]> = (0..100_000)
            .map(|i| [f64::from(i) * 0.002, 40.0 + f64::from(i % 2)])
            .collect();
        let marks = photo(vec![], vec![zigzag], 0.0);
        let ants = marks.primitives(map(), false);
        assert!(ants.len() <= ANTS_MOST);
        assert!((1..=2000).contains(&ants.len()), "{}", ants.len());
        // Simplified, it lies where it lay.
        assert!(ants
            .iter()
            .all(|p| (129.5..=132.5).contains(&p.geometry.centre[1])));
        // Specks go first: 20 000 squares half a device pixel wide (four strokes each) are left
        // out, and the square of 100 device pixels is drawn whole, as it is alone.
        let mut many: Vec<Vec<[f64; 2]>> = (0..20_000)
            .map(|i| {
                let x = f64::from(i % 200);
                let y = f64::from(i / 200);
                vec![[x, y], [x + 0.25, y], [x + 0.25, y + 0.25], [x, y + 0.25]]
            })
            .collect();
        many.push(square());
        let ants = photo(vec![], many, 0.0).primitives(map(), false);
        let alone = photo(vec![], vec![square()], 0.0).primitives(map(), false);
        assert_eq!(drawn(&ants), drawn(&alone));
    }
}
