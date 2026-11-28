//! The tests of the mattes of Magic Mask: bytes, union, Smart Refine, resizing, the paint, Matte
//! Finesse on synthetic mattes, Smoothing and Consistency, and the parts of people.
//!
//! Guessed bounds (each a guess until the verification pass runs them):
//!
//! | test | bound | why |
//! |---|---|---|
//! | `clean_black_takes_a_speck_out_of_the_black_and_clean_white_fills_a_hole` | below 0.05, above 0.95 | a pixel against a mean of about 1/(2πσ²) of σ 3 |
//! | `grow_and_shrink_move_the_edge_by_their_radius` | exact 0 and 1 | a box of 21 rows, of which 5 or 15 are across the edge |
//! | `denoise_takes_a_lone_speck_and_keeps_an_edge` | exact | the median of 9 of which 1 differs |
//! | `post_filter_keeps_a_hard_edge_and_what_is_far_from_it` | within 0.02 | a filter of a box of 6 about a step |
//! | `the_box_radii_of_a_gaussian_add_up_to_its_variance` | within 15 % | odd widths only near σ² (σ 3 gives 8 of 9) |
//! | `a_gaussian_keeps_a_constant_and_spreads_a_point_alike_each_way` | 1e-5 | floats of 32 bits summed |
//! | the parts | above 0.9, below 0.1 | pixels well inside or outside their regions, edges smoothed over a pixel |

use super::*;

/// Whether `a` and `b` are within `tolerance` of each other.
fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

/// A matte of `width × height` of `at(x, y)` at each pixel.
fn matte_of(width: u32, height: u32, at: impl Fn(u32, u32) -> f32) -> Matte {
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            data.push(at(x, y));
        }
    }
    Matte {
        width,
        height,
        data,
    }
}

/// The value of pixel (`x`, `y`) of `matte`.
fn value(matte: &Matte, x: u32, y: u32) -> f32 {
    matte.data[y as usize * matte.width as usize + x as usize]
}

/// A matte of 32 × 1080 (so that the radii of Matte Finesse are its pixels), 1 above row 540.
fn half_white() -> Matte {
    matte_of(32, 1080, |_, y| if y < 540 { 1.0 } else { 0.0 })
}

/// Matte Finesse that is new but for what `set` sets.
fn finesse_of(set: impl FnOnce(&mut MaskFinesse)) -> MaskFinesse {
    let mut finesse = MaskFinesse::default();
    set(&mut finesse);
    finesse
}

#[test]
fn a_matte_is_kept_as_bytes_of_shares_and_read_back_as_it_was() {
    let matte = matte_of(3, 2, |x, y| (x + 3 * y) as f32 * 51.0 / 255.0);
    let bytes = matte.to_bytes();
    assert_eq!(bytes, [0, 51, 102, 153, 204, 255]);
    assert_eq!(Matte::of_bytes(3, 2, &bytes), Some(matte));
    // As many bytes as pixels, or none.
    assert_eq!(Matte::of_bytes(3, 2, &bytes[..5]), None);
    // Values beyond 0..1 are held to it.
    let wide = Matte {
        width: 2,
        height: 1,
        data: vec![-0.5, 1.5],
    };
    assert_eq!(wide.to_bytes(), [0, 255]);
}

#[test]
fn the_union_of_mattes_is_the_most_of_each_pixel_at_the_size_of_the_first() {
    let a = matte_of(2, 2, |x, _| if x == 0 { 1.0 } else { 0.25 });
    let b = matte_of(2, 2, |_, y| if y == 0 { 0.5 } else { 0.0 });
    let united = union(&[a, b]).expect("two mattes");
    assert_eq!(united.data, [1.0, 0.5, 1.0, 0.25]);
    // One of another size is resized to the first's: a matte of one pixel is all of it.
    let small = Matte::new(1, 1, 0.75);
    let united = union(&[Matte::new(4, 3, 0.0), small]).expect("two mattes");
    assert_eq!((united.width, united.height), (4, 3));
    assert!(united.data.iter().all(|&v| v == 0.75));
    assert_eq!(union(&[]), None);
}

#[test]
fn smart_refine_moves_the_edge_to_its_threshold_and_keeps_what_is_wholly_in_or_out() {
    assert!(close(threshold(0.0) as f32, 0.5, 1e-9));
    assert!(close(threshold(1.0) as f32, 0.25, 1e-9));
    assert!(close(threshold(-1.0) as f32, 0.75, 1e-9));
    let soft = Matte {
        width: 5,
        height: 1,
        data: vec![0.0, 0.25, 0.5, 0.75, 1.0],
    };
    // Expanded: where it was a quarter it is a half.
    let mut expanded = soft.clone();
    refine(&mut expanded, 1.0);
    assert!(close(expanded.data[1], 0.5, 1e-5), "{:?}", expanded.data);
    assert!(expanded.data[2] > 0.5 && expanded.data[3] > 0.75);
    // Contracted: where it was three quarters it is a half.
    let mut contracted = soft.clone();
    refine(&mut contracted, -1.0);
    assert!(
        close(contracted.data[3], 0.5, 1e-5),
        "{:?}",
        contracted.data
    );
    assert!(contracted.data[2] < 0.5);
    // What is wholly out or in stays so; no refine changes nothing.
    for refined in [&expanded, &contracted] {
        assert_eq!((refined.data[0], refined.data[4]), (0.0, 1.0));
    }
    let mut kept = soft.clone();
    refine(&mut kept, 0.0);
    assert_eq!(kept, soft);
}

#[test]
fn a_matte_resized_lays_the_centres_of_both_sizes_over_each_other() {
    let two = Matte {
        width: 2,
        height: 1,
        data: vec![0.0, 1.0],
    };
    let four = resized(&two, 4, 1);
    assert_eq!(four.data, [0.0, 0.25, 0.75, 1.0]);
    // Down too, and the same size is the same matte.
    let tall = resized(&two, 2, 3);
    assert_eq!(tall.data, [0.0, 1.0, 0.0, 1.0, 0.0, 1.0]);
    assert_eq!(resized(&two, 2, 1), two);
    // Nothing of a matte that has no pixel.
    assert_eq!(resized(&Matte::new(0, 0, 1.0), 2, 2), Matte::new(2, 2, 0.0));
}

#[test]
fn a_new_finesse_and_a_white_clip_of_100_change_nothing() {
    let matte = matte_of(16, 12, |x, y| ((x * 7 + y * 3) % 11) as f32 / 10.0);
    assert_eq!(finesse(&matte, &MaskFinesse::default()), matte);
    // White Clip 100 and Black Clip 0 clip nothing, and Iterations without a clean do nothing.
    let unclipped = finesse_of(|f| {
        f.white_clip = 100.0;
        f.black_clip = 0.0;
        f.iterations = 4;
    });
    assert_eq!(finesse(&matte, &unclipped), matte);
}

#[test]
fn black_and_white_clip_stretch_the_levels_between_them() {
    let matte = Matte {
        width: 5,
        height: 1,
        data: vec![0.1, 0.2, 0.35, 0.8, 0.9],
    };
    let clipped = finesse(
        &matte,
        &finesse_of(|f| {
            f.black_clip = 20.0;
            f.white_clip = 80.0;
        }),
    );
    let wanted = [0.0, 0.0, 0.25, 1.0, 1.0];
    for (got, want) in clipped.data.iter().zip(wanted) {
        assert!(close(*got, want, 1e-6), "{:?}", clipped.data);
    }
    // White Clip at or below Black Clip cuts the matte at Black Clip.
    let cut = finesse(
        &matte,
        &finesse_of(|f| {
            f.black_clip = 30.0;
            f.white_clip = 30.0;
        }),
    );
    assert_eq!(cut.data, [0.0, 0.0, 1.0, 1.0, 1.0]);
}

#[test]
fn clean_black_takes_a_speck_out_of_the_black_and_clean_white_fills_a_hole() {
    let speck = matte_of(32, 1080, |x, y| if (x, y) == (16, 540) { 1.0 } else { 0.0 });
    let cleaned = finesse(&speck, &finesse_of(|f| f.clean_black = 50.0));
    assert!(
        value(&cleaned, 16, 540) < 0.05,
        "{}",
        value(&cleaned, 16, 540)
    );
    let hole = matte_of(32, 1080, |x, y| if (x, y) == (16, 540) { 0.0 } else { 1.0 });
    let filled = finesse(&hole, &finesse_of(|f| f.clean_white = 50.0));
    assert!(
        value(&filled, 16, 540) > 0.95,
        "{}",
        value(&filled, 16, 540)
    );
    // What is deep within the white or the black stays as it was.
    let half = half_white();
    let kept = finesse(
        &half,
        &finesse_of(|f| {
            f.clean_black = 50.0;
            f.clean_white = 50.0;
            f.iterations = 2;
        }),
    );
    assert!(close(value(&kept, 16, 100), 1.0, 1e-4));
    assert!(close(value(&kept, 16, 1000), 0.0, 1e-4));
}

#[test]
fn in_out_ratio_moves_a_blurred_edge_out_or_in() {
    let half = half_white();
    let blurred = |ratio: f64| {
        finesse(
            &half,
            &finesse_of(|f| {
                f.blur = 40.0;
                f.in_out_ratio = ratio;
            }),
        )
    };
    let (out, even, inward) = (blurred(100.0), blurred(0.0), blurred(-100.0));
    // Five rows below the edge, the blur spread outward is the most, the inward the least.
    let below = |matte: &Matte| value(matte, 16, 545);
    assert!(below(&out) > below(&even) && below(&even) > below(&inward));
    // Five rows above it, inward takes the most away.
    let above = |matte: &Matte| value(matte, 16, 535);
    assert!(above(&inward) < above(&even));
    // Far from the edge nothing changes.
    for matte in [&out, &even, &inward] {
        assert!(close(value(matte, 16, 100), 1.0, 1e-4));
        assert!(close(value(matte, 16, 1000), 0.0, 1e-4));
    }
}

#[test]
fn grow_and_shrink_move_the_edge_by_their_radius() {
    let half = half_white();
    let with_shape = |shape: FinesseShape| {
        finesse(
            &half,
            &finesse_of(|f| {
                f.shape = shape;
                f.radius = 10.0;
            }),
        )
    };
    let grown = with_shape(FinesseShape::Grow);
    assert_eq!(value(&grown, 16, 545), 1.0);
    assert_eq!(value(&grown, 16, 555), 0.0);
    let shrunk = with_shape(FinesseShape::Shrink);
    assert_eq!(value(&shrunk, 16, 535), 0.0);
    assert_eq!(value(&shrunk, 16, 525), 1.0);
    // No shape, or no radius, changes nothing.
    assert_eq!(with_shape(FinesseShape::None), half);
    let unshaped = finesse(&half, &finesse_of(|f| f.shape = FinesseShape::Grow));
    assert_eq!(unshaped, half);
    // Opening takes a speck smaller than the radius away; closing fills such a hole.
    let speck = matte_of(32, 1080, |x, y| {
        if (15..18).contains(&x) && (539..542).contains(&y) {
            1.0
        } else {
            0.0
        }
    });
    let opened = finesse(
        &speck,
        &finesse_of(|f| {
            f.shape = FinesseShape::Opening;
            f.radius = 10.0;
        }),
    );
    assert_eq!(value(&opened, 16, 540), 0.0);
    let hole = matte_of(32, 1080, |x, y| 1.0 - value(&speck, x, y));
    let closed = finesse(
        &hole,
        &finesse_of(|f| {
            f.shape = FinesseShape::Closing;
            f.radius = 10.0;
        }),
    );
    assert_eq!(value(&closed, 16, 540), 1.0);
}

#[test]
fn denoise_takes_a_lone_speck_and_keeps_an_edge() {
    let speck = matte_of(32, 1080, |x, y| if (x, y) == (16, 540) { 1.0 } else { 0.0 });
    let denoised = finesse(&speck, &finesse_of(|f| f.denoise = 100.0));
    assert_eq!(value(&denoised, 16, 540), 0.0);
    let half = finesse(&half_white(), &finesse_of(|f| f.denoise = 100.0));
    assert_eq!(value(&half, 16, 530), 1.0);
    assert_eq!(value(&half, 16, 550), 0.0);
}

#[test]
fn post_filter_keeps_a_hard_edge_and_what_is_far_from_it() {
    let filtered = finesse(&half_white(), &finesse_of(|f| f.post_filter = 100.0));
    assert!(close(value(&filtered, 16, 100), 1.0, 0.02));
    assert!(close(value(&filtered, 16, 530), 1.0, 0.02));
    assert!(close(value(&filtered, 16, 550), 0.0, 0.02));
    assert!(close(value(&filtered, 16, 1000), 0.0, 0.02));
}

#[test]
fn paint_adds_a_disc_along_its_points_and_takes_one_away() {
    let stroke = |add: bool, points: Vec<[f64; 2]>| MaskStroke {
        frame: 0,
        add,
        size: 0.2,
        points,
    };
    // A disc of a fifth of the height across, at the middle: 10 pixels of radius.
    let mut matte = Matte::new(100, 100, 0.0);
    paint(&mut matte, &stroke(true, vec![[0.5, 0.5]]));
    assert_eq!(value(&matte, 50, 50), 1.0);
    assert_eq!(value(&matte, 50, 58), 1.0);
    assert_eq!(value(&matte, 50, 70), 0.0);
    assert_eq!(value(&matte, 70, 50), 0.0);
    // Along the line between two points.
    let mut line = Matte::new(100, 100, 0.0);
    paint(&mut line, &stroke(true, vec![[0.2, 0.5], [0.8, 0.5]]));
    for x in [20, 35, 50, 65, 79] {
        assert_eq!(value(&line, x, 50), 1.0, "at {x}");
    }
    assert_eq!(value(&line, 50, 30), 0.0);
    // Taken away from a whole matte.
    let mut whole = Matte::new(100, 100, 1.0);
    paint(&mut whole, &stroke(false, vec![[0.5, 0.5]]));
    assert_eq!(value(&whole, 50, 50), 0.0);
    assert_eq!(value(&whole, 10, 10), 1.0);
}

#[test]
fn smoothing_mixes_every_pixel_and_consistency_only_those_that_are_unsure() {
    // Sure everywhere but the first pixel, which is a half; the frames about it are empty.
    let current = matte_of(4, 1, |x, _| if x == 0 { 0.5 } else { 1.0 });
    let empty = Matte::new(4, 1, 0.0);
    let around = [(-1, &empty), (1, &empty)];
    let smoothed = temporal(&current, &around, 100.0, 0.0);
    assert!(
        close(smoothed.data[1], 1.0 / 3.0, 1e-6),
        "{:?}",
        smoothed.data
    );
    assert!(close(smoothed.data[0], 0.5 / 3.0, 1e-6));
    let consistent = temporal(&current, &around, 0.0, 100.0);
    assert_eq!(consistent.data[1], 1.0);
    assert!(
        close(consistent.data[0], 0.5 / 3.0, 1e-6),
        "{:?}",
        consistent.data
    );
    // Halfway, the frames one away weigh a half and those two away a quarter.
    let two = Matte::new(4, 1, 0.0);
    let half = temporal(&current, &[(1, &empty), (2, &two)], 50.0, 0.0);
    assert!(close(half.data[1], 1.0 / 1.75, 1e-6), "{:?}", half.data);
    // Neither, frames beyond the reach, or the frame itself, change nothing.
    assert_eq!(temporal(&current, &around, 0.0, 0.0), current);
    assert_eq!(
        temporal(&current, &[(3, &empty), (0, &empty)], 100.0, 100.0),
        current
    );
}

/// The points of a body standing in the middle of the picture, all seen, in shares: shoulders
/// at 0.4 of the height, hips at 0.7, ankles at 0.95, eyes at 0.2.
fn standing() -> Vec<[f32; 3]> {
    let mut body = vec![[0.0, 0.0, 0.0]; BODY_POINTS];
    let mut set = |index: usize, x: f32, y: f32| {
        body[index] = [x, y, 1.0];
    };
    set(EYES[0], 0.45, 0.2);
    set(EYES[1], 0.55, 0.2);
    set(pose::SHOULDERS[0], 0.3, 0.4);
    set(pose::SHOULDERS[1], 0.7, 0.4);
    set(ELBOWS[0], 0.25, 0.55);
    set(ELBOWS[1], 0.75, 0.55);
    set(WRISTS[0], 0.22, 0.68);
    set(WRISTS[1], 0.78, 0.68);
    set(pose::HIPS[0], 0.38, 0.7);
    set(pose::HIPS[1], 0.62, 0.7);
    set(pose::KNEES[0], 0.4, 0.83);
    set(pose::KNEES[1], 0.6, 0.83);
    set(pose::ANKLES[0], 0.4, 0.95);
    set(pose::ANKLES[1], 0.6, 0.95);
    body
}

/// The parts of a frame of one standing person: the skin of the face in the top left quarter,
/// hair in the top right, and the body's skin, clothes and the rest everywhere.
fn one_person() -> Parts {
    let quarter = |left: bool| {
        matte_of(
            8,
            8,
            move |x, y| {
                if y < 4 && (x < 4) == left {
                    1.0
                } else {
                    0.0
                }
            },
        )
    };
    let mut classes = vec![Matte::new(8, 8, 1.0); CLASSES];
    classes[BACKGROUND] = Matte::new(8, 8, 0.0);
    classes[FACE_SKIN] = quarter(true);
    classes[HAIR] = quarter(false);
    Parts {
        classes,
        people: vec![Person {
            body: standing(),
            face: None,
        }],
    }
}

/// The value of the matte of `asked` of `parts` at 100 × 100, at the shares (`x`, `y`).
fn part_at(parts: &Parts, asked: &[PersonPart], x: f32, y: f32) -> f32 {
    let made = parts_matte(parts, asked, 100, 100);
    value(
        &made,
        (x * 100.0).round() as u32,
        (y * 100.0).round() as u32,
    )
}

#[test]
fn the_parts_of_a_person_are_the_classes_of_selfie_multiclass_within_their_regions() {
    let parts = one_person();
    // Hair is hair, wherever it is; the face is the skin of the face (no mesh here).
    assert!(part_at(&parts, &[PersonPart::Hair], 0.8, 0.2) > 0.9);
    assert!(part_at(&parts, &[PersonPart::Hair], 0.2, 0.2) < 0.1);
    assert!(part_at(&parts, &[PersonPart::Face], 0.2, 0.2) > 0.9);
    // The torso is the body's skin between the shoulders and the hips, not beside the legs.
    assert!(part_at(&parts, &[PersonPart::Torso], 0.5, 0.55) > 0.9);
    assert!(part_at(&parts, &[PersonPart::Torso], 0.5, 0.9) < 0.1);
    // Arms and legs along their bones.
    assert!(part_at(&parts, &[PersonPart::Arms], 0.25, 0.55) > 0.9);
    assert!(part_at(&parts, &[PersonPart::Arms], 0.5, 0.55) < 0.1);
    assert!(part_at(&parts, &[PersonPart::Legs], 0.4, 0.83) > 0.9);
    assert!(part_at(&parts, &[PersonPart::Legs], 0.5, 0.45) < 0.1);
    // Clothes above the hips are the top's, below them the bottom's.
    assert!(part_at(&parts, &[PersonPart::ClothingTop], 0.5, 0.5) > 0.9);
    assert!(part_at(&parts, &[PersonPart::ClothingTop], 0.5, 0.85) < 0.1);
    assert!(part_at(&parts, &[PersonPart::ClothingBottom], 0.5, 0.85) > 0.9);
    assert!(part_at(&parts, &[PersonPart::ClothingBottom], 0.5, 0.5) < 0.1);
    // Shoes are the rest below the ankles; a hat the rest above the brows.
    assert!(part_at(&parts, &[PersonPart::Shoes], 0.5, 0.98) > 0.9);
    assert!(part_at(&parts, &[PersonPart::Shoes], 0.5, 0.5) < 0.1);
    assert!(part_at(&parts, &[PersonPart::Hat], 0.5, 0.05) > 0.9);
    assert!(part_at(&parts, &[PersonPart::Hat], 0.5, 0.5) < 0.1);
}

#[test]
fn the_parts_asked_are_put_together_and_none_asked_keep_nothing() {
    let parts = one_person();
    let both = [PersonPart::Face, PersonPart::Hair];
    assert!(part_at(&parts, &both, 0.2, 0.2) > 0.9);
    assert!(part_at(&parts, &both, 0.8, 0.2) > 0.9);
    assert!(part_at(&parts, &both, 0.5, 0.8) < 0.1);
    assert_eq!(parts_matte(&parts, &[], 10, 10), Matte::new(10, 10, 0.0));
    // Clothes that no one reaches are of the top: the person reaches nothing here.
    let unseen = Parts {
        people: vec![Person {
            body: vec![[0.5, 0.5, 0.0]; BODY_POINTS],
            face: None,
        }],
        ..one_person()
    };
    assert!(part_at(&unseen, &[PersonPart::ClothingTop], 0.5, 0.85) > 0.9);
    assert!(part_at(&unseen, &[PersonPart::ClothingBottom], 0.5, 0.85) < 0.1);
    // A part of points that are not seen is nothing.
    assert!(part_at(&unseen, &[PersonPart::Torso], 0.5, 0.55) < 0.1);
}

#[test]
fn the_oval_of_a_face_s_mesh_is_of_the_face() {
    // A mesh whose oval is a square about (0.5, 0.25), and no skin of the face at all.
    let mut face = vec![[0.5, 0.25]; MESH_POINTS];
    let corners = [[0.4, 0.15], [0.6, 0.15], [0.6, 0.35], [0.4, 0.35]];
    for (place, &index) in mesh::OVAL.iter().enumerate() {
        face[index] = corners[place * corners.len() / mesh::OVAL.len()];
    }
    let mut parts = one_person();
    parts.classes[FACE_SKIN] = Matte::new(8, 8, 0.0);
    parts.people[0].face = Some(face);
    assert!(part_at(&parts, &[PersonPart::Face], 0.5, 0.25) > 0.9);
    assert!(part_at(&parts, &[PersonPart::Face], 0.8, 0.8) < 0.1);
}

#[test]
fn the_box_radii_of_a_gaussian_add_up_to_its_variance() {
    for sigma in [3.0, 10.0, 25.0] {
        let variance: f64 = box_radii(sigma)
            .iter()
            .map(|&radius| {
                let width = (2 * radius + 1) as f64;
                (width * width - 1.0) / 12.0
            })
            .sum();
        let wanted = sigma * sigma;
        assert!(
            (variance - wanted).abs() <= 0.15 * wanted,
            "σ {sigma}: {variance} of {wanted}"
        );
    }
}

#[test]
fn a_gaussian_keeps_a_constant_and_spreads_a_point_alike_each_way() {
    let constant = Matte::new(20, 20, 0.4);
    for sigma in [0.5, 1.5, 6.0] {
        let blurred = gaussian(&constant, sigma);
        assert!(blurred.data.iter().all(|&v| close(v, 0.4, 1e-5)));
    }
    let point = matte_of(21, 21, |x, y| if (x, y) == (10, 10) { 1.0 } else { 0.0 });
    for sigma in [1.5, 6.0] {
        let blurred = gaussian(&point, sigma);
        assert!(close(value(&blurred, 7, 10), value(&blurred, 13, 10), 1e-5));
        assert!(close(value(&blurred, 10, 7), value(&blurred, 10, 13), 1e-5));
        assert!(value(&blurred, 10, 10) > value(&blurred, 12, 10));
    }
    // No σ is the matte as it is.
    assert_eq!(gaussian(&point, 0.0), point);
}
