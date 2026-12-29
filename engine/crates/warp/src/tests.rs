//! The warps held to what they are made to do: the falloff, the dabs of the liquify brushes and
//! their check against folding, a picture drawn through a field, the reshapers of a face and of a
//! body with the protection of what is about it, the rows of longer legs, and the straight lines
//! of a grey picture.

use super::*;
use crate::brush::{Brush, Dab};
use crate::lines::Segment;
use crate::reshape::body::{self, Bone, Kind};
use crate::reshape::chin::Chin;
use crate::reshape::eyes::Eyes;
use crate::reshape::face::Slimming;
use crate::reshape::{
    legs, mesh, pose, protect, Caps, Face, Grey, Measured, NoPictures, Own, Person, Scene, Settings,
};

// ---------------------------------------------------------------------------------------------
// The bounds of this file. Those marked GUESS were written without the tests having run.
// ---------------------------------------------------------------------------------------------

/// What an equality that holds in exact arithmetic may miss by in floats.
const EXACT: f64 = 1e-9;

/// How far below the least determinant a field may be after its dabs are held to it: the
/// samples are rounded to `f32` after each share is found. GUESS.
const FOLD: f64 = 1e-4;

/// The least that the longest displacement of the long drag is, picture pixels: a brush of
/// radius 40 dragged by 4 a dab moves the middle of its path by about 42 where nothing holds it
/// back. GUESS.
const DRAGGED: f64 = 20.0;

/// How far the magnification measured a ten-thousandth of the radius from an eye's centre may be
/// from M (the map is M there only in the limit). GUESS.
const MAGNIFIED: f64 = 1e-3;

/// How far a side of the rectangle that is found may lie from the side drawn, pixels: an edge
/// pixel's centre is half a pixel from the step of grey it crosses. GUESS.
const SIDE: f64 = 1.0;

/// The least share of a drawn side's length that the segment found along it has (its ends,
/// near the corners, are not edge pixels of its line). GUESS.
const SIDE_LENGTH: f64 = 0.8;

/// What the rounding of a displacement to `f32` may add to it, picture pixels. GUESS.
const ROUNDED: f64 = 1e-3;

/// How far the movement of a dab held to 0.65 of its radius may be from that, picture pixels
/// (rounded to `f32`).
const HELD: f64 = 1e-5;

// ---------------------------------------------------------------------------------------------
// The falloff and the field.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_falloff_is_one_at_its_centre_and_four_ninths_at_one_over_root_three_where_it_is_steepest() {
    let steepest = 1.0 / 3.0_f64.sqrt();
    assert_eq!(falloff::w(0.0), 1.0);
    assert_eq!(falloff::slope(0.0), 0.0);
    assert!((falloff::w(steepest) - 4.0 / 9.0).abs() < EXACT);
    assert!((falloff::slope(steepest) + 8.0 / (3.0 * 3.0_f64.sqrt())).abs() < EXACT);
    // About 1.54, and steeper than anywhere about it.
    assert!((falloff::slope(steepest).abs() - 1.5396).abs() < 1e-4);
    for rho in [0.5, 0.55, 0.6, 0.65] {
        assert!(falloff::slope(rho).abs() <= falloff::slope(steepest).abs() + EXACT);
    }
}

#[test]
fn the_falloff_and_its_slope_are_none_at_its_edge_and_beyond() {
    assert_eq!(falloff::w(1.0), 0.0);
    assert_eq!(falloff::slope(1.0), 0.0);
    assert_eq!(falloff::w(1.5), 0.0);
    assert_eq!(falloff::w(-1.0), 0.0);
    // Just inside the edge, both all but none.
    assert!(falloff::w(0.999) < 1e-5);
    assert!(falloff::slope(0.999).abs() < 1e-2);
    // The flat core ends a quarter of the way out. The taper is halfway at 5/8.
    assert_eq!(falloff::mixed(0.25, 0.0), 1.0);
    assert_eq!(falloff::mixed(0.625, 0.0), 0.5);
    for density in [0.0, 0.5, 1.0] {
        assert_eq!(falloff::mixed(-0.9, density), falloff::mixed(0.9, density));
        assert!(falloff::mixed(0.999, density) < 1e-5);
        assert_eq!(falloff::mixed(1.0, density), 0.0);
    }
    assert_eq!(falloff::mixed(0.5, 1.0), falloff::w(0.5));
}

#[test]
fn a_field_has_a_sample_at_each_corner_of_its_cells_and_is_read_bilinearly_between_them() {
    assert_eq!(samples((10, 7), CELL), (4, 3));
    assert_eq!(samples((8, 8), CELL), (3, 3));
    let mut field = Field::zero((8, 8), CELL);
    assert_eq!((field.data.width, field.data.height), (3, 3));
    assert_eq!(field.cell, 4.0);
    *field.data.at_mut(1, 1) = [4.0, 8.0];
    assert_eq!(field.at(4.0, 4.0), [4.0, 8.0]);
    assert_eq!(field.at(2.0, 4.0), [2.0, 4.0]);
    assert_eq!(field.at(6.0, 6.0), [1.0, 2.0]);
    // Beyond its corners, the nearest edge's.
    assert_eq!(field.at(-3.0, 4.0), [0.0, 0.0]);
    assert_eq!(field.at(4.0, 40.0), [0.0, 0.0]);
}

// ---------------------------------------------------------------------------------------------
// The brushes and the check against folding.
// ---------------------------------------------------------------------------------------------

/// A field of no displacement over a picture of `width` × `height`, and its freeze mask of
/// nothing frozen.
fn blank(width: u32, height: u32) -> (Field, Plane<u8>) {
    let field = Field::zero((width, height), CELL);
    let freeze = Plane::new(field.data.width, field.data.height, 0);
    (field, freeze)
}

/// A dab at `centre` of radius `radius` that moved by `delta`, of full strength and density.
fn dab(centre: [f64; 2], delta: [f64; 2], radius: f64) -> Dab {
    Dab {
        centre,
        delta,
        radius,
        strength: 1.0,
        density: 1.0,
    }
}

/// The length of a displacement.
fn length(value: [f64; 2]) -> f64 {
    value[0].hypot(value[1])
}

#[test]
fn a_large_forward_brush_at_default_density_keeps_each_dab_without_a_step_at_the_rim() {
    let (mut field, mut freeze) = blank(1800, 1000);
    for step in 0..15 {
        let stroke = Dab {
            density: 0.5,
            strength: 0.5 * 0.8,
            ..dab([500.0 + 50.0 * f64::from(step), 500.0], [50.0, 0.0], 500.0)
        };
        let before = field.clone();
        let rect = brush::apply(&mut field, &mut freeze, Brush::Forward, &stroke);
        // A slope of at most 2 and a push of 20 px bound the change between neighbours.
        let bound = 2.0 * 20.0 * f64::from(field.cell) / stroke.radius + ROUNDED;
        let row = field.data.height / 2;
        let change = |x| field.sample(x, row)[0] - before.sample(x, row)[0];
        for x in 1..field.data.width {
            assert!(
                (change(x) - change(x - 1)).abs() <= bound,
                "dab {step}, column {x}"
            );
        }
        let moved = field.clone();
        jacobian::limit(&before, &mut field, rect, LEAST);
        assert!(field == moved, "dab {step} was limited");
    }
    assert!(field.largest() > 200.0);
    assert!(jacobian::least(&field) >= LEAST - FOLD);
}

#[test]
fn a_long_forward_drag_never_folds_the_field() {
    let (mut field, mut freeze) = blank(400, 300);
    let (mut unheld, mut unheld_freeze) = blank(400, 300);
    for step in 0..60_u32 {
        let stroke = dab([80.0 + 4.0 * f64::from(step), 150.0], [4.0, 0.0], 40.0);
        let before = field.clone();
        let rect = brush::apply(&mut field, &mut freeze, Brush::Forward, &stroke);
        jacobian::limit(&before, &mut field, rect, LEAST);
        let least = jacobian::least(&field);
        assert!(least >= LEAST - FOLD, "after dab {step}: {least}");
        brush::apply(&mut unheld, &mut unheld_freeze, Brush::Forward, &stroke);
    }
    // The content was dragged along, and the same drag left alone folds where it starts.
    let largest = field.largest();
    assert!(
        largest > DRAGGED,
        "the drag moved the picture by {largest} at most"
    );
    assert!(jacobian::least(&unheld) < LEAST);
}

#[test]
fn a_forward_dab_moves_the_content_by_at_most_65_hundredths_of_its_radius() {
    let (mut field, mut freeze) = blank(200, 200);
    let fast = dab([100.0, 100.0], [100.0, 0.0], 20.0);
    brush::apply(&mut field, &mut freeze, Brush::Forward, &fast);
    // At its centre, a corner of the cells, against the movement.
    assert!((f64::from(field.data.at(25, 25)[0]) + 13.0).abs() < HELD);
    assert!(field.largest() <= 0.65 * 20.0 + HELD);
}

#[test]
fn reconstruct_takes_a_field_back_towards_no_displacement() {
    let (mut field, mut freeze) = blank(200, 200);
    for value in &mut field.data.data {
        *value = [3.0, -2.0];
    }
    let before = field.clone();
    let halfway = Dab {
        strength: 0.5,
        ..dab([100.0, 100.0], [0.0, 0.0], 30.0)
    };
    brush::apply(&mut field, &mut freeze, Brush::Reconstruct, &halfway);
    // Halved at the dab's centre, a corner of the cells.
    assert_eq!(field.sample(25, 25), [1.5, -1.0]);
    for row in 0..field.data.height {
        for column in 0..field.data.width {
            let (after, was) = (field.sample(column, row), before.sample(column, row));
            assert!(length(after) <= length(was) + EXACT, "at {column}, {row}");
        }
    }
    // Beyond its radius, nothing changed.
    assert_eq!(field.sample(0, 0), [3.0, -2.0]);
    assert_eq!(field.sample(25, 33), [3.0, -2.0]);
}

#[test]
fn what_is_frozen_is_held_where_a_brush_passes_until_it_is_thawed() {
    let (mut field, mut freeze) = blank(200, 200);
    let small = dab([100.0, 100.0], [0.0, 0.0], 20.0);
    brush::apply(&mut field, &mut freeze, Brush::Freeze, &small);
    assert_eq!(freeze.at(25, 25), 255);
    assert_eq!(freeze.at(0, 0), 0);
    let push = dab([100.0, 100.0], [6.0, 0.0], 40.0);
    brush::apply(&mut field, &mut freeze, Brush::Forward, &push);
    // Frozen whole at the centre, it does not move; beyond the frozen disc it follows the brush.
    assert_eq!(field.sample(25, 25), [0.0, 0.0]);
    assert!(field.sample(25, 33)[0] < 0.0);
    brush::apply(&mut field, &mut freeze, Brush::Thaw, &small);
    assert_eq!(freeze.at(25, 25), 0);
    brush::apply(&mut field, &mut freeze, Brush::Forward, &push);
    assert!(field.sample(25, 25)[0] < 0.0);
}

#[test]
fn each_brush_moves_the_content_its_own_way() {
    // Where the picture is taken from for the point 20 to the right of a dab at (100, 100)
    // (sample (30, 25)), or 20 below it (sample (25, 30)).
    let moved = |kind: Brush, delta: [f64; 2], at: (u32, u32)| -> [f64; 2] {
        let (mut field, mut freeze) = blank(200, 200);
        brush::apply(
            &mut field,
            &mut freeze,
            kind,
            &dab([100.0, 100.0], delta, 40.0),
        );
        field.sample(at.0, at.1)
    };
    let (right, below) = ((30, 25), (25, 30));
    // From above it as the content turns clockwise, from below it the other way.
    assert!(moved(Brush::TwirlCw, [0.0, 0.0], right)[1] < 0.0);
    assert!(moved(Brush::TwirlCcw, [0.0, 0.0], right)[1] > 0.0);
    // From farther out as pucker draws the content in, from nearer as bloat swells it.
    assert!(moved(Brush::Pucker, [0.0, 0.0], right)[0] > 0.0);
    assert!(moved(Brush::Bloat, [0.0, 0.0], right)[0] < 0.0);
    // From behind a brush moving right, as the content follows it.
    assert!(moved(Brush::Forward, [5.0, 0.0], right)[0] < 0.0);
    // From below for push left moving right (the content goes up, to the left of the
    // movement), and from the left moving down (the content goes right).
    assert!(moved(Brush::PushLeft, [5.0, 0.0], right)[1] > 0.0);
    assert!(moved(Brush::PushLeft, [0.0, 5.0], below)[0] < 0.0);
}

#[test]
fn smooth_spreads_a_lone_displacement_over_its_neighbours() {
    let (mut field, mut freeze) = blank(200, 200);
    *field.data.at_mut(25, 25) = [8.0, 0.0];
    let wide = dab([100.0, 100.0], [0.0, 0.0], 40.0);
    brush::apply(&mut field, &mut freeze, Brush::Smooth, &wide);
    let (centre, beside) = (field.sample(25, 25)[0], field.sample(26, 25)[0]);
    assert!(centre > 0.0 && centre < 8.0, "{centre}");
    assert!(beside > 0.0, "{beside}");
}

#[test]
fn a_dab_changes_the_field_only_within_the_rectangle_it_tells() {
    let (mut field, mut freeze) = blank(300, 200);
    let before = field.clone();
    let twirl = dab([150.0, 100.0], [0.0, 0.0], 30.0);
    let rect = brush::apply(&mut field, &mut freeze, Brush::TwirlCw, &twirl);
    // The corners from (120, 72) to (180, 128), and a cell about them.
    assert_eq!(rect, [116.0, 68.0, 68.0, 64.0]);
    let [x, y, width, height] = rect;
    let mut changed = 0;
    for row in 0..field.data.height {
        for column in 0..field.data.width {
            if field.sample(column, row) != before.sample(column, row) {
                changed += 1;
                let point = (f64::from(column * CELL), f64::from(row * CELL));
                assert!((x..=x + width).contains(&point.0), "{point:?}");
                assert!((y..=y + height).contains(&point.1), "{point:?}");
            }
        }
    }
    assert_ne!(changed, 0);
}

#[test]
fn a_field_that_folds_a_cell_has_a_least_determinant_below_none() {
    let mut field = Field::zero((16, 8), CELL);
    for row in 0..field.data.height {
        *field.data.at_mut(3, row) = [-8.0, 0.0];
    }
    assert_eq!(jacobian::least(&field), -1.0);
    assert_eq!(jacobian::least(&Field::zero((16, 8), CELL)), 1.0);
}

#[test]
fn a_change_that_would_fold_is_scaled_down_until_the_determinant_is_the_least() {
    let before = Field::zero((16, 8), CELL);
    let mut after = before.clone();
    for row in 0..after.data.height {
        *after.data.at_mut(3, row) = [-8.0, 0.0];
    }
    jacobian::limit(&before, &mut after, [0.0, 0.0, 16.0, 8.0], LEAST);
    // The determinant 1 − 2t is the least at t = 0.35: the column moves by 2.8 of its 8.
    let least = jacobian::least(&after);
    assert!((least - LEAST).abs() <= FOLD, "{least}");
    assert!((f64::from(after.data.at(3, 0)[0]) + 2.8).abs() < 1e-4);
    // A change that folds nothing is kept whole.
    let mut gentle = before.clone();
    *gentle.data.at_mut(3, 1) = [-1.0, 0.5];
    let kept = gentle.clone();
    jacobian::limit(&before, &mut gentle, [0.0, 0.0, 16.0, 8.0], LEAST);
    assert_eq!(gentle, kept);
}

// ---------------------------------------------------------------------------------------------
// A picture drawn through a field.
// ---------------------------------------------------------------------------------------------

/// A picture of `width` × `height` whose pixels are each told apart: red its column, green its
/// row, opaque.
fn counted(width: u32, height: u32) -> Plane<[f32; 4]> {
    let mut picture = Plane::new(width, height, [0.0_f32; 4]);
    for row in 0..height {
        for column in 0..width {
            *picture.at_mut(column, row) = [column as f32, row as f32, 0.5, 1.0];
        }
    }
    picture
}

/// A field over a picture of `picture` pixels that moves every point by `by`.
fn uniform(picture: (u32, u32), by: [f32; 2]) -> Field {
    let mut field = Field::zero(picture, CELL);
    field.data.data.fill(by);
    field
}

#[test]
fn a_field_of_no_displacement_draws_the_picture_below_it_exactly() {
    let input = counted(40, 30);
    let field = Field::zero((40, 30), CELL);
    let whole = sample::backward(&input, (0, 0), &field, None, [0, 0, 40, 30], 0);
    assert_eq!(whole, input);
    // A part of it, from a part of the picture whose corner is elsewhere.
    let part = sample::backward(&input, (5, 7), &field, None, [10, 12, 30, 25], 0);
    assert_eq!((part.width, part.height), (20, 13));
    for row in 0..13 {
        for column in 0..20 {
            assert_eq!(part.at(column, row), input.at(column + 5, row + 5));
        }
    }
}

#[test]
fn a_scale_of_none_draws_the_picture_below_and_one_of_a_half_moves_it_half_as_far() {
    let input = counted(40, 30);
    let field = uniform((40, 30), [2.0, 0.0]);
    let output = [4, 4, 30, 26];
    let (width, height) = (26_u32, 22_u32);
    let none = Plane::new(width, height, 0.0_f32);
    let half = Plane::new(width, height, 0.5_f32);
    let still = sample::backward(&input, (0, 0), &field, Some(&none), output, 0);
    let halved = sample::backward(&input, (0, 0), &field, Some(&half), output, 0);
    let whole = sample::backward(&input, (0, 0), &field, None, output, 0);
    for row in 0..height {
        for column in 0..width {
            let (x, y) = (column + 4, row + 4);
            assert_eq!(still.at(column, row), input.at(x, y));
            assert_eq!(halved.at(column, row), input.at(x + 1, y));
            assert_eq!(whole.at(column, row), input.at(x + 2, y));
        }
    }
}

#[test]
fn at_a_level_of_the_pyramid_a_displacement_is_scaled_by_two_to_the_minus_level() {
    // A picture of 80 × 60 drawn at level 1, 40 × 30: a displacement of (4, −2) picture
    // pixels is (2, −1) of the level.
    let input = counted(40, 30);
    let field = uniform((80, 60), [4.0, -2.0]);
    let drawn = sample::backward(&input, (0, 0), &field, None, [0, 4, 30, 30], 1);
    assert_eq!((drawn.width, drawn.height), (30, 26));
    for row in 0..26 {
        for column in 0..30 {
            assert_eq!(drawn.at(column, row), input.at(column + 2, row + 3));
        }
    }
}

#[test]
fn beyond_the_picture_below_its_edge_pixels_are_repeated() {
    let input = counted(40, 30);
    let field = uniform((40, 30), [-100.0, 0.0]);
    let drawn = sample::backward(&input, (0, 0), &field, None, [0, 0, 40, 30], 0);
    for row in 0..30 {
        for column in 0..40 {
            assert_eq!(drawn.at(column, row), input.at(0, row));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The face that the reshapers are held to.
// ---------------------------------------------------------------------------------------------

/// The picture that the face is in.
const PICTURE: (u32, u32) = (1000, 1000);

/// The centre of the face.
const CENTRE: [f64; 2] = [500.0, 500.0];

/// Its width F.
const WIDTH: f64 = 400.0;

/// Its height H.
const HEIGHT: f64 = 520.0;

/// The width of each of its eyes, we.
const EYE: f64 = 80.0;

/// Half the opening of their lids.
const OPEN: f64 = 14.4;

/// The radius of its irises.
const IRIS: f64 = 15.0;

/// Point `index` of `points` put at `at`.
fn put(points: &mut [[f64; 3]], index: usize, at: [f64; 2]) {
    points[index] = [at[0], at[1], 0.0];
}

/// The point of the ellipse of half axes `half` about `centre` at `degrees` from its right
/// towards its bottom.
fn on_ellipse(centre: [f64; 2], half: [f64; 2], degrees: f64) -> [f64; 2] {
    let angle = degrees.to_radians();
    [
        centre[0] + half[0] * angle.cos(),
        centre[1] + half[1] * angle.sin(),
    ]
}

/// The centres of the face's right eye (on the left of the picture) and of its left eye.
fn eye_centres() -> [[f64; 2]; 2] {
    let y = CENTRE[1] - 0.08 * HEIGHT;
    [[CENTRE[0] - 0.22 * WIDTH, y], [CENTRE[0] + 0.22 * WIDTH, y]]
}

/// The 478 points of a face laid out plainly about [`CENTRE`]: its oval an ellipse of [`WIDTH`]
/// × [`HEIGHT`] (P10 at its top, P454 at its right, P152 at its bottom, P234 at its left), its
/// eyes ellipses of [`EYE`] across with their irises and brows, its nose and its lips; every
/// other point at the centre.
fn face_points() -> Vec<[f64; 3]> {
    let mut points = vec![[CENTRE[0], CENTRE[1], 0.0]; mesh::POINTS];
    for (place, &index) in mesh::OVAL.iter().enumerate() {
        let k = place as f64;
        let degrees = if place <= 8 {
            -90.0 + 11.25 * k
        } else if place <= 18 {
            9.0 * (k - 8.0)
        } else if place <= 28 {
            90.0 + 9.0 * (k - 18.0)
        } else {
            180.0 + 11.25 * (k - 28.0)
        };
        let at = on_ellipse(CENTRE, [0.5 * WIDTH, 0.5 * HEIGHT], degrees);
        put(&mut points, index, at);
    }
    let [right, left] = eye_centres();
    let eyes = [
        (
            mesh::RIGHT_EYE,
            mesh::RIGHT_IRIS,
            mesh::RIGHT_BROW,
            right,
            -1.0,
        ),
        (mesh::LEFT_EYE, mesh::LEFT_IRIS, mesh::LEFT_BROW, left, 1.0),
    ];
    for (contour, iris, brow, centre, outward) in eyes {
        // The lower lid from the outer corner under the eye to the inner, then the upper lid
        // from beside the outer corner over it.
        for (place, &index) in contour.iter().enumerate() {
            let degrees = if place <= 8 {
                22.5 * place as f64
            } else {
                -22.5 * (place - 8) as f64
            };
            let at = on_ellipse(centre, [0.5 * EYE, OPEN], degrees);
            put(
                &mut points,
                index,
                [centre[0] + outward * (at[0] - centre[0]), at[1]],
            );
        }
        put(&mut points, iris[0], centre);
        let rim = [[IRIS, 0.0], [0.0, IRIS], [-IRIS, 0.0], [0.0, -IRIS]];
        for (&index, offset) in iris[1..].iter().zip(rim) {
            put(
                &mut points,
                index,
                [centre[0] + offset[0], centre[1] + offset[1]],
            );
        }
        // The brow's lower edge from its outer end to its inner, then its upper edge.
        for (place, &index) in brow.iter().enumerate() {
            let along = 0.6 - 0.3 * (place % 5) as f64;
            let above = if place < 5 { 0.8 } else { 1.0 };
            let at = [centre[0] + outward * along * EYE, centre[1] - above * EYE];
            put(&mut points, index, at);
        }
    }
    put(&mut points, mesh::NOSE_BRIDGE, [CENTRE[0], right[1]]);
    put(
        &mut points,
        mesh::NOSE_TIP,
        [CENTRE[0], CENTRE[1] + 0.06 * HEIGHT],
    );
    // The lips from their right corner along the lower lip to the left corner, then back.
    let mouth = [CENTRE[0], CENTRE[1] + 0.25 * HEIGHT];
    for (contour, half) in [
        (mesh::OUTER_LIPS, [72.0, 26.0]),
        (mesh::INNER_LIPS, [56.0, 6.0]),
    ] {
        for (place, &index) in contour.iter().enumerate() {
            let at = on_ellipse(mouth, half, 18.0 * place as f64);
            put(&mut points, index, [2.0 * mouth[0] - at[0], at[1]]);
        }
    }
    points
}

/// What a face of `points` measures.
fn measured(points: &[[f64; 3]]) -> Measured {
    Measured::of(points).unwrap()
}

/// No other face is near.
fn nowhere(_: [f64; 2]) -> f64 {
    f64::INFINITY
}

/// The scene of the face of [`face_points`] alone: a subject, sure, seen straight on.
fn one_face() -> Scene {
    Scene {
        picture: PICTURE,
        faces: vec![Face {
            landmarks: face_points(),
            score: 0.95,
            presence: 1.0,
            yaw: 0.0,
            pitch: 0.0,
            subject: true,
            own: Own::default(),
        }],
        people: Vec::new(),
        background: None,
        face_skin: None,
    }
}

#[test]
fn the_face_laid_out_for_the_tests_measures_what_it_was_laid_out_to() {
    let measured = measured(&face_points());
    assert!((measured.width - WIDTH).abs() < EXACT);
    assert!((measured.height - HEIGHT).abs() < EXACT);
    assert!((measured.eyes - 0.44 * WIDTH).abs() < EXACT);
    assert_eq!(measured.oval.len(), 36);
}

// ---------------------------------------------------------------------------------------------
// The rules that the reshapers share.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_face_is_reshaped_by_its_size_its_score_its_presence_and_its_yaw_and_only_as_a_subject() {
    let mut scene = one_face();
    let face = scene.faces.remove(0);
    let measured = measured(&face.landmarks);
    let settings = Settings::default();
    assert_eq!(reshape::gate(&face, &measured, &settings), 1.0);
    let narrow = Measured {
        width: 64.0,
        ..measured.clone()
    };
    assert_eq!(reshape::gate(&face, &narrow, &settings), 0.0);
    let middling = Measured {
        width: 112.0,
        ..measured.clone()
    };
    assert!((reshape::gate(&face, &middling, &settings) - 0.5).abs() < EXACT);
    let turned = Face {
        yaw: -45.0,
        ..face.clone()
    };
    assert_eq!(reshape::gate(&turned, &measured, &settings), 0.0);
    let unsure = Face {
        score: 0.5,
        ..face.clone()
    };
    assert_eq!(reshape::gate(&unsure, &measured, &settings), 0.0);
    let faint = Face {
        presence: 0.5,
        ..face.clone()
    };
    assert!((reshape::gate(&faint, &measured, &settings) - 0.5).abs() < EXACT);
    // A face beside the subjects only where every face is reshaped; one turned off never.
    let aside = Face {
        subject: false,
        ..face.clone()
    };
    assert_eq!(reshape::gate(&aside, &measured, &settings), 0.0);
    let every = Settings {
        all_faces: true,
        ..settings
    };
    assert_eq!(reshape::gate(&aside, &measured, &every), 1.0);
    let off = Face {
        own: Own {
            off: true,
            ..Own::default()
        },
        ..face
    };
    assert_eq!(reshape::gate(&off, &measured, &every), 0.0);
}

#[test]
fn no_point_is_moved_by_more_than_eight_hundredths_of_the_width_of_the_face_nearest_it() {
    let face = |centre: [f64; 2], width: f64| {
        Some(Measured {
            width,
            height: 1.3 * width,
            eyes: 0.44 * width,
            centre,
            oval: Vec::new(),
        })
    };
    let caps = Caps::of(&[face([100.0, 100.0], 100.0), face([500.0, 500.0], 300.0)]);
    let near_the_small = caps.held([120.0, 100.0], [20.0, 0.0]);
    assert!((near_the_small[0] - 8.0).abs() < EXACT);
    assert_eq!(near_the_small[1], 0.0);
    assert_eq!(caps.held([480.0, 500.0], [20.0, 0.0]), [20.0, 0.0]);
    assert!((length(caps.held([480.0, 500.0], [0.0, -30.0])) - 24.0).abs() < EXACT);
    // Without a face, nothing bounds it.
    assert_eq!(Caps::of(&[]).held([0.0, 0.0], [90.0, 0.0]), [90.0, 0.0]);
}

#[test]
fn a_reshape_of_no_slider_moves_nothing() {
    let reshaped = reshape::field(&one_face(), &Settings::default(), &mut NoPictures);
    assert!(reshaped.field.is_zero());
    let size = (reshaped.field.data.width, reshaped.field.data.height);
    assert_eq!(size, samples(PICTURE, CELL));
    assert_eq!(reshaped.bent, 0);
    assert_eq!(reshaped.faces[0].eyes, 1.0);
    assert_eq!(reshaped.faces[0].gate, 1.0);
    assert_eq!(legs::rows([400.0, 900.0], 0.0, 1000).grow, 0);
}

#[test]
fn a_reshaped_face_moves_no_point_by_more_than_its_cap_and_does_not_fold() {
    let settings = Settings {
        eyes: 1.0,
        face: 1.0,
        chin: 1.0,
        ..Settings::default()
    };
    let reshaped = reshape::field(&one_face(), &settings, &mut NoPictures);
    let field = &reshaped.field;
    assert!(!field.is_zero());
    assert!(field.largest() <= reshape::CAP * WIDTH + ROUNDED);
    assert!(jacobian::least(field) >= LEAST - FOLD);
    let done = reshaped.faces[0];
    assert!((done.eyes - 1.15).abs() < EXACT);
    assert_eq!(
        (done.face, done.chin, done.glasses, done.covered),
        (1.0, 1.0, false, false)
    );
}

#[test]
fn a_face_whose_lower_half_is_covered_is_neither_slimmed_nor_given_a_longer_chin() {
    let mut scene = one_face();
    let (columns, rows) = samples(PICTURE, CELL);
    scene.face_skin = Some(Plane::new(columns, rows, 0));
    let settings = Settings {
        eyes: 1.0,
        face: 1.0,
        chin: 1.0,
        ..Settings::default()
    };
    let done = reshape::field(&scene, &settings, &mut NoPictures).faces[0];
    assert!(done.covered);
    assert_eq!((done.face, done.chin), (0.0, 0.0));
    assert!(done.eyes > 1.0);
}

// ---------------------------------------------------------------------------------------------
// The eyes.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_eyes_are_magnified_by_m_at_their_centres_and_not_moved_on_or_beyond_their_ellipses() {
    let points = face_points();
    let measured = measured(&points);
    let eyes = Eyes::of(&points, &measured, 1.0, &nowhere, PICTURE, &mut NoPictures).unwrap();
    assert!((eyes.magnification - 1.15).abs() < EXACT);
    assert!(!eyes.glasses);
    for eye in [eyes.right, eyes.left] {
        assert!((eye.radii[0] - EYE).abs() < EXACT, "{eye:?}");
        assert!((eye.radii[1] - 0.75 * EYE).abs() < EXACT, "{eye:?}");
        let centre = eye.centre;
        // Near the centre, u(x) = x + D(x) is the centre plus (x − c) / M.
        let step = 1e-4 * eye.radii[0];
        for direction in [[1.0, 0.0], [0.0, 1.0], [0.6, 0.8]] {
            let at = [
                centre[0] + step * direction[0],
                centre[1] + step * direction[1],
            ];
            let moved = eyes.displacement(at);
            let shown = [at[0] + moved[0] - centre[0], at[1] + moved[1] - centre[1]];
            let magnification = step / length(shown);
            let off = (magnification - eyes.magnification).abs();
            assert!(off < MAGNIFIED, "{magnification}");
        }
        // Nothing on its ellipse (but for rounding) or beyond it moves. Its axis is along x.
        for degrees in (0..360).step_by(15) {
            let angle = f64::from(degrees).to_radians();
            for reach in [1.0, 1.0001, 1.2, 2.0] {
                let at = [
                    centre[0] + reach * eye.radii[0] * angle.cos(),
                    centre[1] + reach * eye.radii[1] * angle.sin(),
                ];
                let moved = eye.displacement(at, eyes.amount());
                if reach > 1.0 {
                    assert_eq!(moved, [0.0, 0.0], "at {at:?}");
                } else {
                    assert!(length(moved) < EXACT, "at {at:?}");
                }
            }
        }
    }
}

#[test]
fn eyes_that_are_closed_are_not_enlarged() {
    let mut points = face_points();
    points[mesh::RIGHT_LIDS[0]] = points[mesh::RIGHT_LIDS[1]];
    let measured = measured(&points);
    let eyes = Eyes::of(&points, &measured, 1.0, &nowhere, PICTURE, &mut NoPictures);
    assert_eq!(eyes, None);
}

/// The grey of [`PICTURE`], white, with a dark bar three rows high from row `row` and across
/// `columns` (from the first, the end not taken).
fn barred(row: u32, columns: [u32; 2]) -> Grey {
    let mut plane = Plane::new(PICTURE.0, PICTURE.1, 1.0_f32);
    for y in row..row + 3 {
        for x in columns[0]..columns[1] {
            *plane.at_mut(x, y) = 0.0;
        }
    }
    Grey {
        plane,
        origin: [0.0, 0.0],
        scale: 1.0,
    }
}

#[test]
fn a_frame_of_glasses_on_the_ring_about_an_eye_halves_its_enlargement() {
    let points = face_points();
    let measured = measured(&points);
    let [right, _] = eye_centres();
    // Below the right eye at 1.3 of its radius across, 120 pixels long: all of it on the ring.
    let row = (right[1] + 1.3 * 0.75 * EYE).round() as u32;
    let across = [(right[0] - 60.0) as u32, (right[0] + 60.0) as u32];
    let mut framed = barred(row, across);
    let eyes = Eyes::of(&points, &measured, 1.0, &nowhere, PICTURE, &mut framed).unwrap();
    assert!(eyes.glasses);
    assert!((eyes.magnification - (1.0 + 0.5 * 0.15)).abs() < EXACT);
    // A picture with no frame in it leaves the enlargement whole.
    let mut bare = barred(row, [0, 0]);
    let eyes = Eyes::of(&points, &measured, 1.0, &nowhere, PICTURE, &mut bare).unwrap();
    assert!(!eyes.glasses);
    assert!((eyes.magnification - 1.15).abs() < EXACT);
}

// ---------------------------------------------------------------------------------------------
// The face slimmed and the chin.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_face_is_slimmed_by_at_most_a_fifth_of_each_kernels_radius_towards_its_middle() {
    let points = face_points();
    let measured = measured(&points);
    let slimming = Slimming::of(&points, &measured, 1.0, 0.0, &nowhere).unwrap();
    // Every point of the jaw but the chin and the two beside it draws in.
    assert_eq!(slimming.kernels.len(), 18);
    let mut most = 0.0_f64;
    for kernel in &slimming.kernels {
        assert!(
            length(kernel.shift) <= 0.2 * kernel.radius + EXACT,
            "{kernel:?}"
        );
        assert!(kernel.radius <= 0.25 * WIDTH + EXACT, "{kernel:?}");
        // Towards the middle line of the face, x = 500.
        assert!(
            kernel.shift[0] * (CENTRE[0] - kernel.centre[0]) > 0.0,
            "{kernel:?}"
        );
        most = most.max(0.2 * kernel.radius);
    }
    // At the jaw the picture is taken from farther out, by no more than the most of a kernel
    // (at the chin the two sides' kernels meet and cancel, but for rounding).
    for &index in &mesh::JAW {
        let at = [points[index][0], points[index][1]];
        let moved = slimming.displacement(at);
        assert!(length(moved) <= most + EXACT, "at {index}: {moved:?}");
        let outward = moved[0] * (at[0] - CENTRE[0]).signum();
        assert!(outward >= -EXACT, "at {index}: {moved:?}");
    }
    // Nothing at a slider of 0.
    assert_eq!(Slimming::of(&points, &measured, 0.0, 0.0, &nowhere), None);
}

#[test]
fn a_longer_chin_takes_the_picture_at_the_chin_from_above_it_and_a_shorter_one_from_below() {
    let points = face_points();
    let measured = measured(&points);
    let chin = [points[mesh::CHIN][0], points[mesh::CHIN][1]];
    let lip = [points[mesh::LOWER_LIP][0], points[mesh::LOWER_LIP][1]];
    // The face's way down is the picture's y here: at the chin, 5 % of its height.
    let longer = Chin::of(&points, &measured, 1.0, 0.0, &nowhere).unwrap();
    let moved = longer.displacement(chin);
    assert!(moved[0].abs() < EXACT, "{moved:?}");
    assert!((moved[1] + 0.05 * HEIGHT).abs() < EXACT, "{moved:?}");
    let shorter = Chin::of(&points, &measured, -1.0, 0.0, &nowhere).unwrap();
    assert!((shorter.displacement(chin)[1] - 0.05 * HEIGHT).abs() < EXACT);
    // The lips stay where they are.
    assert_eq!(longer.displacement(lip), [0.0, 0.0]);
    // Nothing for a face tilted beyond 20°, nor at a slider of 0.
    assert_eq!(Chin::of(&points, &measured, 1.0, 25.0, &nowhere), None);
    assert_eq!(Chin::of(&points, &measured, 0.0, 0.0, &nowhere), None);
}

// ---------------------------------------------------------------------------------------------
// The body.
// ---------------------------------------------------------------------------------------------

/// The keypoints of a person standing upright, each one visible: the shoulders 60 apart at y
/// 150, the elbows below them, the hips 40 apart at 320, the knees at 420 (picture pixels).
fn standing() -> Vec<[f64; 4]> {
    let mut keypoints = vec![[200.0, 100.0, 1.0, 1.0]; pose::POINTS];
    let placed = [
        (pose::SHOULDERS[0], 230.0, 150.0),
        (pose::SHOULDERS[1], 170.0, 150.0),
        (pose::ELBOWS[0], 240.0, 250.0),
        (pose::ELBOWS[1], 160.0, 250.0),
        (pose::HIPS[0], 220.0, 320.0),
        (pose::HIPS[1], 180.0, 320.0),
        (pose::KNEES[0], 220.0, 420.0),
        (pose::KNEES[1], 180.0, 420.0),
    ];
    for (index, x, y) in placed {
        keypoints[index] = [x, y, 1.0, 1.0];
    }
    keypoints
}

/// What the bones of a person of `keypoints` are of.
fn kinds(keypoints: &[[f64; 4]]) -> Vec<Kind> {
    body::bones(keypoints)
        .iter()
        .map(|bone| bone.kind)
        .collect()
}

#[test]
fn a_bone_is_slimmed_only_where_both_of_its_keypoints_are_visible() {
    let every = [Kind::Waist, Kind::Arm, Kind::Arm, Kind::Thigh, Kind::Thigh];
    assert_eq!(kinds(&standing()), every);
    // The left elbow hidden: no left upper arm.
    let mut elbow = standing();
    elbow[pose::ELBOWS[0]][2] = 0.3;
    let bones = body::bones(&elbow);
    assert_eq!(bones.len(), 4);
    assert!(bones.iter().all(|bone| bone.to != [240.0, 250.0]));
    // A hip hidden: no waist and no thigh from it.
    let mut hip = standing();
    hip[pose::HIPS[1]][2] = 0.2;
    assert_eq!(kinds(&hip), [Kind::Arm, Kind::Arm, Kind::Thigh]);
}

#[test]
fn the_waist_is_slimmed_by_at_most_twelve_hundredths_of_the_distance_from_its_line() {
    let waist = Bone {
        from: [200.0, 150.0],
        to: [200.0, 320.0],
        kind: Kind::Waist,
    };
    for y in (140..=340).step_by(5) {
        for x in (100..=300).step_by(10) {
            let at = [f64::from(x), f64::from(y)];
            let moved = waist.displacement(at, 1.0);
            let away = at[0] - 200.0;
            assert!(length(moved) <= 0.12 * away.abs() + EXACT, "at {at:?}");
            // The picture is taken from farther from the line.
            assert!(moved[0] * away >= 0.0, "at {at:?}");
        }
    }
    // At its narrowest, 0.65 of the way down, by 12 % at a slider of 1 and 6 % at a half.
    let narrowest = [250.0, 150.0 + 0.65 * 170.0];
    let moved = waist.displacement(narrowest, 1.0);
    assert!((moved[0] - 0.12 * 50.0).abs() < EXACT && moved[1].abs() < EXACT);
    assert!((waist.displacement(narrowest, 0.5)[0] - 0.06 * 50.0).abs() < EXACT);
}

#[test]
fn an_upper_arm_and_a_thigh_move_nothing_beyond_the_ends_of_their_bones() {
    for kind in [Kind::Arm, Kind::Thigh] {
        let bone = Bone {
            from: [230.0, 150.0],
            to: [230.0, 250.0],
            kind,
        };
        // Beside the bone's middle, the picture is taken from farther out.
        assert!(bone.displacement([245.0, 200.0], 1.0)[0] > 0.0, "{kind:?}");
        // Before its first end and after its other, and far beside it, nothing.
        let outside = [
            [245.0, 149.0],
            [245.0, 140.0],
            [245.0, 251.0],
            [230.0, 260.0],
            [300.0, 200.0],
        ];
        for at in outside {
            assert_eq!(bone.displacement(at, 1.0), [0.0, 0.0], "{kind:?} at {at:?}");
        }
    }
}

/// A mask of a picture of 400 × 600 at the corner samples of its cells: 255 within `rect`
/// (`[x0, y0, x1, y1]`, picture pixels, both ends taken), 0 elsewhere.
fn mask(rect: [f64; 4]) -> Plane<u8> {
    let (columns, rows) = samples((400, 600), CELL);
    let mut plane = Plane::new(columns, rows, 0_u8);
    for row in 0..rows {
        for column in 0..columns {
            let (x, y) = (f64::from(column * CELL), f64::from(row * CELL));
            if (rect[0]..=rect[2]).contains(&x) && (rect[1]..=rect[3]).contains(&y) {
                *plane.at_mut(column, row) = 255;
            }
        }
    }
    plane
}

#[test]
fn the_body_is_slimmed_in_its_mask_and_its_band_and_not_in_another_persons_mask() {
    let scene = Scene {
        picture: (400, 600),
        faces: Vec::new(),
        people: vec![
            Person {
                keypoints: standing(),
                mask: Some(mask([150.0, 100.0, 250.0, 500.0])),
            },
            Person {
                keypoints: vec![[0.0; 4]; pose::POINTS],
                mask: Some(mask([256.0, 100.0, 330.0, 500.0])),
            },
        ],
        background: None,
        face_skin: None,
    };
    let settings = Settings {
        body: 1.0,
        protect: protect::BAND,
        ..Settings::default()
    };
    let reshaped = reshape::field(&scene, &settings, &mut NoPictures);
    let field = &reshaped.field;
    assert!(!field.is_zero());
    assert!(jacobian::least(field) >= LEAST - FOLD);
    // Beside the left upper arm, in the person's mask, the picture is taken from farther out.
    assert!(field.at(248.0, 200.0)[0] > 0.0);
    // In the other person's mask, and far from the body, nothing.
    for (x, y) in [
        (260.0, 200.0),
        (300.0, 300.0),
        (60.0, 300.0),
        (200.0, 580.0),
    ] {
        assert_eq!(field.at(x, y), [0.0, 0.0], "at {x}, {y}");
    }
    assert_eq!(reshaped.bent, 0);
}

#[test]
fn the_first_level_of_protection_lets_a_warp_act_in_the_mask_and_its_band_and_not_in_another() {
    // The person's mask holds the columns up to 20, another person's those from 30.
    let window = Window {
        i0: 0,
        j0: 0,
        i1: 50,
        j1: 20,
    };
    let own = |column: u32, _row: u32| column <= 20;
    let mut other = Plane::new(51, 21, 0_u8);
    for row in 0..21 {
        for column in 30..51 {
            *other.at_mut(column, row) = 255;
        }
    }
    let weights = protect::weights(&own, &[&other], window, 4.0, 16.0);
    assert_eq!(weights.at(10, 5), 1.0);
    // Two samples, 8 pixels, out of the mask: w(8 / 16).
    assert!((weights.at(22, 5) - falloff::w(0.5)).abs() < EXACT);
    assert!(weights.in_band(22, 5) && !weights.in_band(10, 5));
    // Beyond the band, and in the other's mask, none.
    assert_eq!(weights.at(26, 5), 0.0);
    assert_eq!(weights.at(35, 5), 0.0);
}

#[test]
fn the_second_level_of_protection_takes_from_the_displacement_near_a_line_what_crosses_it() {
    let window = Window {
        i0: 10,
        j0: 10,
        i1: 40,
        j1: 40,
    };
    let mut part = Field {
        cell: 4.0,
        data: Plane::new(window.columns(), window.rows(), [1.0_f32, 1.0]),
    };
    let line = Segment {
        from: [40.0, 100.0],
        to: [160.0, 100.0],
        strength: 1.0,
    };
    protect::straighten(&mut part, window, 4.0, &[line], 12.0);
    // On the line (picture (100, 100)) the displacement goes along it alone; 40 from it
    // (picture (100, 140)) it is whole; 8 from it, what crosses it is lessened.
    assert_eq!(part.sample(15, 15), [1.0, 0.0]);
    assert_eq!(part.sample(15, 25), [1.0, 1.0]);
    let near = part.sample(15, 17);
    assert_eq!(near[0], 1.0);
    assert!(near[1] > 0.0 && near[1] < 1.0, "{near:?}");
}

// ---------------------------------------------------------------------------------------------
// The legs.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_legs_grow_the_picture_by_twelve_hundredths_of_the_band_times_the_slider_rounded() {
    assert_eq!(legs::grow([400.0, 900.0], 1.0), 60);
    assert_eq!(legs::grow([400.0, 900.0], 0.5), 30);
    assert_eq!(legs::grow([400.0, 908.0], 0.7), 43);
    assert_eq!(legs::grow([400.0, 900.0], 0.0), 0);
    assert_eq!(legs::grow([900.0, 400.0], 1.0), 0);
    assert_eq!(legs::rows([400.0, 900.0], 1.0, 1200).grow, 60);
}

#[test]
fn the_legs_rows_are_the_picture_above_the_band_and_the_picture_shifted_by_the_growth_below_it() {
    let rows = legs::rows([400.0, 900.0], 1.0, 1200);
    assert_eq!(rows.source.len(), 1260);
    for (row, &source) in rows.source.iter().enumerate() {
        let centre = row as f64 + 0.5;
        if centre <= 400.0 {
            assert_eq!(source, centre);
        } else if centre >= 960.0 {
            assert_eq!(source, centre - 60.0);
        }
    }
    // Monotonic, and stretched (by less than a row a row) in the band alone.
    for pair in rows.source.windows(2) {
        let step = pair[1] - pair[0];
        assert!(step > 0.0 && step <= 1.0 + EXACT, "{step}");
    }
    assert!(rows.source[650] - rows.source[649] < 0.9);
}

#[test]
fn grown_of_takes_a_row_of_the_picture_back_where_picture_of_took_it() {
    let rows = legs::rows([380.5, 910.25], 0.8, 1200);
    assert_eq!(rows.grow, 51);
    for step in 0..=2520 {
        let grown = f64::from(step) * 0.5;
        let back = rows.grown_of(rows.picture_of(grown));
        assert!((back - grown).abs() < EXACT, "{grown}: {back}");
    }
    for step in 0..=2400 {
        let picture = f64::from(step) * 0.5;
        let there = rows.picture_of(rows.grown_of(picture));
        assert!((there - picture).abs() < EXACT, "{picture}: {there}");
    }
}

#[test]
fn legs_of_no_slider_leave_every_row_as_it_is() {
    let rows = legs::rows([400.0, 900.0], 0.0, 300);
    assert_eq!(rows.grow, 0);
    let every: Vec<f64> = (0..300).map(|row| f64::from(row) + 0.5).collect();
    assert_eq!(rows.source, every);
    assert_eq!(rows.picture_of(123.25), 123.25);
    assert_eq!(rows.grown_of(123.25), 123.25);
}

// ---------------------------------------------------------------------------------------------
// Straight lines.
// ---------------------------------------------------------------------------------------------

/// A grey picture of `width` × `height`, white, with a black rectangle filled from (x0, y0) to
/// (x1, y1) of `rect`, the ends not taken.
fn rectangle(width: u32, height: u32, rect: [u32; 4]) -> Plane<f32> {
    let mut grey = Plane::new(width, height, 1.0_f32);
    for y in rect[1]..rect[3] {
        for x in rect[0]..rect[2] {
            *grey.at_mut(x, y) = 0.0;
        }
    }
    grey
}

#[test]
fn the_four_sides_of_a_drawn_rectangle_are_found() {
    let found = lines::detect(&rectangle(200, 150, [40, 30, 160, 120]), 50.0);
    // Each side by its middle, its angle and its length.
    let sides = [
        ([100.0, 30.0], 0.0, 120.0),
        ([100.0, 120.0], 0.0, 120.0),
        ([40.0, 75.0], 90.0, 90.0),
        ([160.0, 75.0], 90.0, 90.0),
    ];
    for (middle, degrees, long) in sides {
        let along = found.iter().find(|segment| {
            let off = (segment.angle().to_degrees() - degrees).abs();
            off.min(180.0 - off) < 1.0 && segment.distance(middle) <= SIDE
        });
        let Some(segment) = along else {
            panic!("no side through {middle:?} at {degrees}° in {found:?}");
        };
        assert!(segment.length() >= SIDE_LENGTH * long, "{segment:?}");
    }
}

#[test]
fn a_line_shorter_than_the_least_length_is_not_found() {
    let found = lines::detect(&rectangle(120, 80, [40, 30, 70, 50]), 60.0);
    assert_eq!(found, [] as [Segment; 0]);
}
