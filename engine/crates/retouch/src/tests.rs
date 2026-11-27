//! The retouching held to planes made for it: colours taken into `OKLab` and back, and the
//! filters on constants, spots, ramps and steps.
//!
//! None of these has run yet: they were written without a build (2026-11-27 and 28).

#![allow(
    clippy::float_cmp,
    reason = "samples that are to stay as they were are compared to the bit"
)]

use super::*;

// ---------------------------------------------------------------------------------------------
// The bounds of this file. Those marked GUESS were written without the tests having run.
// ---------------------------------------------------------------------------------------------

/// How far a colour may come back from `OKLab` (the brief's bound).
const ROUND_TRIP: f32 = 1e-5;

/// How far white may be from L = 1, a = b = 0 (M2 as published gives 4e-8).
const WHITE: f32 = 1e-6;

/// How far a blurred or resampled constant may be from the constant. GUESS.
const CONSTANT: f32 = 1e-5;

/// How far the sum of a blurred spot may be from the spot's, as a share of it. GUESS.
const SUM: f32 = 1e-4;

/// How far the guided filter under a constant guide may be from the box mean of the box means.
/// GUESS.
const GUIDED: f32 = 1e-4;

/// How far the guided filter of a step by itself may be from the step. GUESS.
const STEP: f32 = 0.05;

/// How far a ramp resampled bicubically may be from the ramp, inside. GUESS.
const RAMP: f32 = 1e-4;

/// How far frequency separation that changes nothing may be from its input (the brief's bound).
const IDENTITY: f32 = 1e-5;

/// The share of a bump of the middle band that full smoothing leaves. GUESS.
const BUMP_LEFT: f32 = 0.4;

/// The share of the fine texture that smoothing at a texture of 1 keeps. GUESS.
const TEXTURE_KEPT: f32 = 0.8;

/// The mean difference, per channel, between stripes filled in by Criminisi and the stripes.
/// GUESS (a patch of the stripes matches exactly, so it should be 0).
const STRIPES: f32 = 0.02;

/// The least mean of the sclera's mask over the inside of a light grey region. GUESS.
const SCLERA_KEPT: f32 = 0.8;

/// The most mean of the sclera's mask over the inside of a light red region beside it. GUESS.
const SCLERA_DROPPED: f32 = 0.2;

/// The least mean weight that the skin fallback gives the person's own colour, which the noise
/// of the skin spreads (about 0.66 by the noise's spread). GUESS.
const SKIN_OWN: f32 = 0.5;

/// The most mean weight that the skin fallback gives a colour far from the person's. GUESS.
const SKIN_FAR: f32 = 0.05;

/// How near a planted spot a blemish found is to be, in pixels. GUESS.
const SPOT_NEAR: f32 = 2.5;

/// The share of a planted spot's depth that its repair leaves. GUESS.
const SPOT_LEFT: f32 = 0.25;

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// A small generator of numbers, the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A number of 0..1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1_u64 << 24) as f32
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }
}

/// A plane of `width × height` whose sample (x, y) is `at(x, y)`, made row after row.
fn plane<T>(width: u32, height: u32, mut at: impl FnMut(u32, u32) -> T) -> Plane<T> {
    let data = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| at(x, y))
        .collect();
    Plane {
        width,
        height,
        data,
    }
}

/// The largest difference of two planes of one size, sample by sample.
fn largest_difference(a: &Plane<f32>, b: &Plane<f32>) -> f32 {
    a.data
        .iter()
        .zip(&b.data)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

/// The colour of a premultiplied pixel with its alpha taken out.
fn straight(pixel: [f32; 4]) -> [f32; 3] {
    [
        pixel[0] / pixel[3],
        pixel[1] / pixel[3],
        pixel[2] / pixel[3],
    ]
}

// ---------------------------------------------------------------------------------------------
// OKLab
// ---------------------------------------------------------------------------------------------

#[test]
fn oklab_takes_linear_rec2020_there_and_back_within_a_hundred_thousandth() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..10_000 {
        let rgb = [
            rng.range(-0.2, 2.0),
            rng.range(-0.2, 2.0),
            rng.range(-0.2, 2.0),
        ];
        let back = oklab::to_linear_2020(oklab::from_linear_2020(rgb));
        for (a, b) in rgb.iter().zip(back) {
            assert!((a - b).abs() < ROUND_TRIP, "{rgb:?} came back as {back:?}");
        }
    }
}

#[test]
fn white_is_a_lightness_of_one_without_colour_and_black_is_nothing() {
    let [l, a, b] = oklab::from_linear_2020([1.0, 1.0, 1.0]);
    assert!((l - 1.0).abs() < WHITE, "{l}");
    assert!(a.abs() < WHITE && b.abs() < WHITE, "{a} {b}");
    assert_eq!(oklab::from_linear_2020([0.0; 3]), [0.0; 3]);
}

#[test]
fn grey_has_no_chroma_and_the_red_of_rec2020_has_much() {
    assert!(oklab::chroma(oklab::from_linear_2020([0.18; 3])) < WHITE);
    assert!(oklab::chroma(oklab::from_linear_2020([1.0, 0.0, 0.0])) > 0.3);
}

#[test]
fn a_premultiplied_plane_is_put_back_only_where_its_oklab_changed() {
    let rgba = plane(4, 1, |x, _| {
        let alpha = 0.25 * x as f32;
        [0.3 * alpha, 0.5 * alpha, 0.1 * alpha, alpha]
    });
    let before = oklab::of_premultiplied(&rgba);
    assert_eq!(before.data[0], [0.0; 3], "no alpha is black");
    let mut after = before.clone();
    after.data[2][0] += 0.1;
    let mut out = rgba.clone();
    oklab::put_into(&mut out, &before, &after);
    assert_eq!(out.data[1], rgba.data[1]);
    assert_eq!(out.data[3], rgba.data[3]);
    assert_eq!(out.data[2][3], rgba.data[2][3], "the alpha is kept");
    let lighter = oklab::from_linear_2020(straight(out.data[2]));
    assert!(lighter[0] > before.data[2][0] + 0.09);
}

// ---------------------------------------------------------------------------------------------
// Filters
// ---------------------------------------------------------------------------------------------

#[test]
fn a_gaussian_of_a_constant_is_that_constant_by_its_weights_and_by_box_means() {
    let constant = plane(37, 23, |_, _| 0.37_f32);
    for sigma in [0.6, 3.0, 8.0, 20.0] {
        let blurred = filter::gaussian(&constant, sigma);
        assert_eq!((blurred.width, blurred.height), (37, 23));
        assert!(
            largest_difference(&blurred, &constant) < CONSTANT,
            "σ {sigma}"
        );
    }
    let colour = [0.1_f32, 0.5, 2.0, 1.0];
    let rgba = plane(19, 31, |_, _| colour);
    for sigma in [2.5, 12.0] {
        let blurred = filter::gaussian_rgba(&rgba, sigma);
        for pixel in &blurred.data {
            for (got, want) in pixel.iter().zip(colour) {
                assert!((got - want).abs() < CONSTANT, "σ {sigma}");
            }
        }
    }
}

#[test]
fn a_gaussian_keeps_the_sum_of_spots_that_do_not_reach_the_edges() {
    let mut spots = plane(96, 96, |_, _| 0.0_f32);
    spots.data[48 * 96 + 48] = 1.0;
    spots.data[50 * 96 + 45] = 0.5;
    for sigma in [1.5, 6.0, 11.0] {
        let blurred = filter::gaussian(&spots, sigma);
        let sum: f32 = blurred.data.iter().sum();
        assert!((sum - 1.5).abs() < SUM * 1.5, "σ {sigma}: {sum}");
    }
}

#[test]
fn a_gaussian_reads_as_far_as_its_reach_and_no_farther() {
    for sigma in [2.0_f32, 7.5, 9.0, 30.0] {
        let reach = filter::gaussian_reach(sigma) as usize;
        let side = 2 * reach + 21;
        let centre = side / 2;
        let mut spot = plane(side as u32, 1, |_, _| 0.0_f32);
        spot.data[centre] = 1.0;
        let blurred = filter::gaussian(&spot, sigma);
        assert!(blurred.data[centre + reach] > 0.0, "σ {sigma}");
        assert_eq!(blurred.data[centre + reach + 1], 0.0, "σ {sigma}");
        assert_eq!(blurred.data[centre - reach - 1], 0.0, "σ {sigma}");
    }
}

#[test]
fn a_box_mean_is_the_mean_of_its_window_cut_to_the_plane() {
    let ramp = plane(9, 7, |x, y| (x + 10 * y) as f32);
    let mean = filter::box_mean(&ramp, 1);
    assert!(
        (mean.data[3 * 9 + 4] - 34.0).abs() < 1e-5,
        "a ramp's mean is its middle"
    );
    assert!(
        (mean.data[0] - 5.5).abs() < 1e-5,
        "the corner's window holds four"
    );
    assert_eq!(filter::box_mean(&ramp, 0), ramp);
}

#[test]
fn the_guided_filter_under_a_constant_guide_is_the_box_mean_of_box_means() {
    let mut rng = Rng(7);
    let input = plane(40, 30, |_, _| rng.unit());
    let guide = plane(40, 30, |_, _| 0.4_f32);
    let filtered = filter::guided(&guide, &input, 3, 1e-3);
    let means = filter::box_mean(&filter::box_mean(&input, 3), 3);
    assert!(largest_difference(&filtered, &means) < GUIDED);
}

#[test]
fn the_guided_filter_of_a_step_by_itself_keeps_the_step() {
    let step = plane(40, 12, |x, _| if x < 20 { 0.0 } else { 1.0 });
    let filtered = filter::guided(&step, &step, 3, 1e-4);
    assert!(largest_difference(&filtered, &step) < STEP);
}

#[test]
fn bicubic_keeps_a_constant_and_a_ramp_and_makes_the_size_asked() {
    let colour = [0.2_f32, 0.4, 1.5, 1.0];
    let constant = plane(13, 9, |_, _| colour);
    for (width, height) in [(26, 18), (5, 4), (13, 9), (40, 3)] {
        let out = filter::bicubic(&constant, width, height);
        assert_eq!(
            (out.width, out.height, out.data.len()),
            (width, height, (width * height) as usize)
        );
        for pixel in &out.data {
            for (got, want) in pixel.iter().zip(colour) {
                assert!((got - want).abs() < CONSTANT, "{width}×{height}");
            }
        }
    }
    let ramp = plane(16, 4, |x, _| x as f32);
    let doubled = filter::resample(&ramp, 32, 4);
    for (i, &got) in doubled.data.iter().enumerate().take(28).skip(4) {
        // Sample i of the new size lies at (i + ½)·16/32 − ½ = i/2 − ¼ of the old.
        let want = 0.5 * i as f32 - 0.25;
        assert!((got - want).abs() < RAMP, "sample {i}: {got} for {want}");
    }
}

// ---------------------------------------------------------------------------------------------
// Smoothing
// ---------------------------------------------------------------------------------------------

/// A plane of opaque colours of some variety.
fn colours(width: u32, height: u32, seed: u64) -> Plane<[f32; 4]> {
    let mut rng = Rng(seed);
    plane(width, height, |_, _| {
        [
            rng.range(0.05, 0.9),
            rng.range(0.05, 0.9),
            rng.range(0.05, 0.9),
            1.0,
        ]
    })
}

#[test]
fn frequency_separation_at_strength_zero_and_texture_one_returns_its_input() {
    let rgba = colours(31, 27, 11);
    let mask = plane(31, 27, |_, _| 1.0_f32);
    let out = smooth::frequency_separation(&rgba, &mask, 0.0, 1.0, 6.0);
    for (got, want) in out.data.iter().zip(&rgba.data) {
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < IDENTITY);
        }
    }
    assert_eq!(out, rgba, "and to the bit");
}

#[test]
fn frequency_separation_leaves_what_its_mask_leaves_out_to_the_bit() {
    let rgba = colours(32, 20, 12);
    let mask = plane(32, 20, |x, _| if x < 16 { 0.0 } else { 1.0 });
    let out = smooth::frequency_separation(&rgba, &mask, 0.8, 0.9, 4.0);
    for (i, (got, want)) in out.data.iter().zip(&rgba.data).enumerate() {
        if i % 32 < 16 {
            assert_eq!(got, want, "pixel {i}");
        }
    }
    assert_ne!(out, rgba, "the other half is smoothed");
}

#[test]
fn smoothing_takes_the_middle_band_away_and_keeps_the_fine_one() {
    let bump = |x: u32, y: u32| {
        let (dx, dy) = (x as f32 - 32.0, y as f32 - 32.0);
        0.05 * (-(dx * dx + dy * dy) / 32.0).exp()
    };
    let checker = |x: u32, y: u32| {
        if (x + y).is_multiple_of(2) {
            0.01
        } else {
            -0.01
        }
    };
    let mut lab = plane(64, 64, |x, y| {
        [0.6 + bump(x, y) + checker(x, y), 0.02, 0.02]
    });
    let mask = plane(64, 64, |_, _| 1.0_f32);
    let bands = smooth::Bands {
        strength: 1.0,
        texture: 1.0,
        fine: 1.0,
        low: smooth::Low::Gaussian(12.0),
        colour: 12.0,
    };
    smooth::separate(&mut lab, &mask, bands);
    let at = |x: usize, y: usize| lab.data[y * 64 + x][0];
    // The bump's top: the mean of the four about it (the checkerboard sums to nothing there),
    // less the ground.
    let left = 0.25 * (at(31, 31) + at(32, 31) + at(31, 32) + at(32, 32)) - 0.6;
    assert!(left < BUMP_LEFT * 0.05, "{left} of the bump is left");
    let kept = 0.5 * (at(8, 8) - at(9, 8));
    assert!(
        kept > TEXTURE_KEPT * 0.01,
        "{kept} of the checkerboard is kept"
    );
}

// ---------------------------------------------------------------------------------------------
// Inpainting and healing
// ---------------------------------------------------------------------------------------------

/// Whether (x, y) lies in the square [from, to) × [from, to).
fn in_square(x: u32, y: u32, from: u32, to: u32) -> bool {
    (from..to).contains(&x) && (from..to).contains(&y)
}

#[test]
fn criminisi_fills_a_hole_in_stripes_with_the_stripes() {
    let stripe = |x: u32| if (x / 3).is_multiple_of(2) { 0.9 } else { 0.1 };
    let truth = plane(48, 48, |x, _| {
        let value = stripe(x);
        [value, 0.5 * value, 0.25, 1.0]
    });
    let hole = plane(48, 48, |x, y| u8::from(in_square(x, y, 19, 29)) * 255);
    let mut damaged = truth.clone();
    for (pixel, &inside) in damaged.data.iter_mut().zip(&hole.data) {
        if inside != 0 {
            *pixel = [1.0, 0.0, 1.0, 1.0];
        }
    }
    let filled = inpaint::criminisi(&damaged, &hole, 9, 30, &|| false).expect("never cancelled");
    let (mut error, mut count) = (0.0, 0.0);
    for ((got, want), &inside) in filled.data.iter().zip(&truth.data).zip(&hole.data) {
        if inside == 0 {
            assert_eq!(got, want, "a pixel outside the hole is kept");
        } else {
            error += got
                .iter()
                .zip(want)
                .map(|(g, w)| (g - w).abs())
                .sum::<f32>()
                / 4.0;
            count += 1.0;
        }
    }
    assert!(error / count < STRIPES, "{} off the stripes", error / count);
}

#[test]
fn criminisi_gives_nothing_when_cancelled_and_a_plane_without_a_hole_as_it_was() {
    let rgba = colours(24, 24, 3);
    let hole = plane(24, 24, |x, y| u8::from(in_square(x, y, 8, 14)) * 255);
    assert_eq!(inpaint::criminisi(&rgba, &hole, 9, 18, &|| true), None);
    let none = plane(24, 24, |_, _| 0_u8);
    assert_eq!(
        inpaint::criminisi(&rgba, &none, 9, 18, &|| true),
        Some(rgba.clone())
    );
}

#[test]
fn shifted_reads_the_source_at_the_destination_less_the_offset_and_clamps_beyond_it() {
    let source = plane(8, 8, |x, y| [(x + 10 * y) as f32, 0.0, 0.0, 1.0]);
    let moved = heal::shifted(&source, (2, 1), [3, 3, 6, 5]);
    assert_eq!((moved.width, moved.height), (3, 2));
    for j in 0..2_u32 {
        for i in 0..3_u32 {
            let want = ((3 + i - 2) + 10 * (3 + j - 1)) as f32;
            assert_eq!(moved.data[(j * 3 + i) as usize][0], want, "({i}, {j})");
        }
    }
    let beyond = heal::shifted(&source, (-20, 0), [0, 0, 1, 1]);
    assert_eq!(
        beyond.data[0][0], 7.0,
        "beyond the right edge is the last column"
    );
}

#[test]
fn boundary_problem_marks_the_hole_unknown_and_the_ring_known() {
    let dest = plane(10, 10, |_, _| [1.0_f32, 0.75, 0.5, 1.0]);
    let src = plane(10, 10, |_, _| [0.25_f32, 0.25, 0.25, 1.0]);
    let mask = plane(10, 10, |x, y| u8::from(in_square(x, y, 3, 7)) * 200);
    let (values, known) = heal::boundary_problem(&dest, &src, &mask);
    assert_eq!((values.len(), known.len()), (100, 100));
    for y in 0..10_u32 {
        for x in 0..10_u32 {
            let at = (y * 10 + x) as usize;
            let inside = in_square(x, y, 3, 7);
            assert_eq!(known[at], u8::from(!inside), "({x}, {y})");
            let want = if inside {
                [0.0; 4]
            } else {
                [0.75, 0.5, 0.25, 0.0]
            };
            assert_eq!(values[at], want, "({x}, {y})");
        }
    }
    for at in [2 * 10 + 3, 7 * 10 + 6, 4 * 10 + 2, 5 * 10 + 7] {
        assert_eq!(known[at], 1, "the ring about the hole is known");
    }
}

#[test]
fn healing_lays_the_corrected_source_in_by_the_mask() {
    let dest = plane(4, 1, |_, _| [0.5_f32, 0.5, 0.5, 1.0]);
    let source = plane(4, 1, |_, _| [0.25_f32, 0.25, 0.25, 1.0]);
    let mask = plane(4, 1, |x, _| [0_u8, 255, 255, 0][x as usize]);
    let correction = vec![[0.125_f32, 0.125, 0.125, 0.0]; 4];
    let out = heal::laid(&dest, &source, &correction, &mask);
    assert_eq!(out.data[0], dest.data[0], "nothing where the mask is 0");
    assert_eq!(out.data[3], dest.data[3]);
    assert_eq!(
        out.data[1],
        [0.375, 0.375, 0.375, 1.0],
        "S + g where it is full"
    );
}

#[test]
fn proximity_finds_the_offset_of_a_planted_duplicate() {
    // The hole is the disc of the 52 pixels within 4 of (32, 32), of a radius R of 4.07, so the
    // ring of offsets runs from 6.1 to 12.2; its band, 2 pixels wide, and the hole lie within
    // [26, 38)². That square is duplicated where the offset (−12, 1) takes its source from,
    // which lies wholly apart from it: there, and only there, the band matches its source.
    let original = colours(64, 64, 21);
    let planted = (-12_i64, 1_i64);
    let mut rgba = original.clone();
    for y in 26..38_i64 {
        for x in 26..38_i64 {
            let source = ((y - planted.1) * 64 + (x - planted.0)) as usize;
            rgba.data[source] = original.data[(y * 64 + x) as usize];
        }
    }
    let mask = plane(64, 64, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - 32.0, y as f32 + 0.5 - 32.0);
        u8::from(dx * dx + dy * dy <= 16.0) * 255
    });
    for (pixel, &inside) in rgba.data.iter_mut().zip(&mask.data) {
        if inside != 0 {
            *pixel = [1.0, 0.0, 1.0, 1.0];
        }
    }
    assert_eq!(heal::proximity_offset(&rgba, &mask), planted);
    let nothing = plane(64, 64, |_, _| 0_u8);
    assert_eq!(heal::proximity_offset(&rgba, &nothing), (0, 0), "no hole");
}

// ---------------------------------------------------------------------------------------------
// Red eye
// ---------------------------------------------------------------------------------------------

/// How far the centre of pixel (x, y) is from (20, 20).
fn from_twenty(x: u32, y: u32) -> f32 {
    (x as f32 + 0.5 - 20.0).hypot(y as f32 + 0.5 - 20.0)
}

#[test]
fn red_eye_darkens_a_red_disk_and_leaves_the_iris_ring() {
    let display = plane(40, 40, |x, y| {
        let r = from_twenty(x, y);
        if r < 5.0 {
            [0.8_f32, 0.1, 0.1, 1.0]
        } else if r < 9.0 {
            [0.05, 0.04, 0.04, 1.0]
        } else if r < 14.0 {
            [0.35, 0.22, 0.15, 1.0]
        } else {
            [0.6, 0.45, 0.4, 1.0]
        }
    });
    let mut linear = display.clone();
    let mask = redeye::correct(&display, &mut linear, [10, 10, 30, 30], 0.5, 0.5)
        .expect("the red pupil is found");
    for y in 0..40_u32 {
        for x in 0..40_u32 {
            let at = (y * 40 + x) as usize;
            let (before, after) = (display.data[at], linear.data[at]);
            let r = from_twenty(x, y);
            if r < 4.0 {
                assert_eq!(after[0], after[1], "no chroma at ({x}, {y})");
                assert_eq!(after[1], after[2], "no chroma at ({x}, {y})");
                assert!(luma(after) < 0.6 * luma(before), "darker at ({x}, {y})");
                assert_eq!(mask.data[at], 255);
            } else if r > 9.5 {
                assert_eq!(
                    after, before,
                    "the iris and the skin are kept at ({x}, {y})"
                );
                assert_eq!(mask.data[at], 0);
            }
        }
    }
    let mut untouched = display.clone();
    assert_eq!(
        redeye::correct(&display, &mut untouched, [0, 0, 6, 6], 0.5, 0.5),
        None,
        "a box of skin holds no red eye"
    );
    assert_eq!(untouched, display);
}

// ---------------------------------------------------------------------------------------------
// Tone items
// ---------------------------------------------------------------------------------------------

/// A plane of `OKLab` whose lightness runs from 0.5 at the left to 0.975 at the right, of a
/// little yellow.
fn lightness_ramp() -> Plane<[f32; 3]> {
    plane(20, 10, |x, y| {
        [0.5 + 0.025 * x as f32, 0.0, 0.001 * y as f32]
    })
}

#[test]
fn the_tone_items_at_zero_or_where_their_masks_are_empty_change_nothing() {
    let lab = plane(16, 16, |x, y| {
        [0.2 + 0.04 * x as f32, 0.01 * y as f32 - 0.05, 0.02]
    });
    let ones = plane(16, 16, |_, _| 1.0_f32);
    let zeros = plane(16, 16, |_, _| 0.0_f32);
    let mut out = lab.clone();
    tone::brighten_skin(&mut out, &ones, 0.0);
    tone::bright_eyes(&mut out, &ones, &ones, 3.0, 0.0, 0.9);
    tone::white_teeth(&mut out, &ones, 0.0, 0.9);
    assert_eq!(out, lab, "at v = 0");
    tone::brighten_skin(&mut out, &zeros, 0.6);
    tone::bright_eyes(&mut out, &zeros, &zeros, 3.0, 0.8, 0.9);
    tone::white_teeth(&mut out, &zeros, 0.8, 0.9);
    tone::catchlights(&mut out, &zeros);
    assert_eq!(out, lab, "where the masks are 0");
}

#[test]
fn bright_eyes_and_white_teeth_raise_lightness_to_the_cap_and_never_lower_it() {
    let lab = lightness_ramp();
    let ones = plane(20, 10, |_, _| 1.0_f32);
    let zeros = plane(20, 10, |_, _| 0.0_f32);
    let cap = 0.9;
    let mut eyes = lab.clone();
    tone::bright_eyes(&mut eyes, &ones, &zeros, 3.0, 1.0, cap);
    let mut teeth = lab.clone();
    tone::white_teeth(&mut teeth, &ones, 1.0, cap);
    for changed in [&eyes, &teeth] {
        for (after, before) in changed.data.iter().zip(&lab.data) {
            assert!(after[0] >= before[0], "{after:?} from {before:?}");
            assert!(
                after[0] <= before[0].max(cap) + 1e-6,
                "{after:?} from {before:?}"
            );
        }
    }
    assert!(
        eyes.data[0][0] > lab.data[0][0] + 0.07,
        "the sclera far below the cap is raised"
    );
    assert!(eyes.data[0][2] < lab.data[0][2] || lab.data[0][2] == 0.0);
    let light = 15 + 20;
    assert!(
        teeth.data[light][0] > lab.data[light][0],
        "a light tooth is whiter"
    );
    assert!(teeth.data[light][2] < lab.data[light][2], "and less yellow");
}

#[test]
fn brighten_skin_lifts_the_middle_and_keeps_black_white_and_the_hue() {
    let lab = plane(3, 1, |x, _| [[0.0_f32, 0.5, 1.0][x as usize], 0.04, 0.03]);
    let ones = plane(3, 1, |_, _| 1.0_f32);
    let mut out = lab.clone();
    tone::brighten_skin(&mut out, &ones, 0.5);
    assert_eq!(out.data[0][0], 0.0);
    assert!((out.data[2][0] - 1.0).abs() < 1e-6);
    assert!(out.data[1][0] > 0.55, "{}", out.data[1][0]);
    let (before, after) = (lab.data[1], out.data[1]);
    assert!(
        (before[1] * after[2] - before[2] * after[1]).abs() < 1e-7,
        "the hue is kept"
    );
    assert!(oklab::chroma(after) < oklab::chroma(before));
}

#[test]
fn the_cap_is_a_twentieth_above_the_skins_95th_percentile_and_at_most_0_95() {
    let skin = plane(20, 10, |_, _| 1.0_f32);
    let dim = plane(20, 10, |x, _| [0.3 + 0.02 * x as f32, 0.0, 0.0]);
    // 190 of the 200 samples lie in the 19 columns up to x = 18, whose lightness is 0.66.
    assert!((tone::cap(&dim, &skin) - (0.66 + 0.05)).abs() < 1e-5);
    assert_eq!(tone::cap(&lightness_ramp(), &skin), 0.95);
    let none = plane(20, 10, |_, _| 0.0_f32);
    assert_eq!(tone::cap(&dim, &none), 0.95);
}

#[test]
fn the_sclera_keeps_a_bright_grey_region_and_drops_a_red_one_beside_it() {
    let lab = plane(60, 30, |x, _| {
        if x < 36 {
            [0.3_f32, 0.01, 0.0]
        } else if x < 48 {
            [0.85, 0.0, 0.005]
        } else {
            [0.8, 0.12, 0.05]
        }
    });
    let grown = plane(60, 30, |_, _| 1.0_f32);
    let mask = tone::sclera(&lab, &grown, 40.0);
    let mean = |from: u32, to: u32| {
        let (mut sum, mut count) = (0.0, 0.0);
        for y in 5..25_u32 {
            for x in from..to {
                sum += mask.data[(y * 60 + x) as usize];
                count += 1.0;
            }
        }
        sum / count
    };
    assert!(mean(39, 45) > SCLERA_KEPT, "the grey: {}", mean(39, 45));
    assert!(mean(51, 57) < SCLERA_DROPPED, "the red: {}", mean(51, 57));
    let outside = plane(60, 30, |x, _| if x < 50 { 1.0 } else { 0.0 });
    let held = tone::sclera(&lab, &outside, 40.0);
    assert_eq!(
        held.data[10 * 60 + 55],
        0.0,
        "nothing outside the grown polygon"
    );
}

#[test]
fn catchlights_keep_the_order_of_lightness_and_stay_below_one() {
    // 395 lightnesses of the iris and the sclera up to 0.7, then five catchlights up to 1.3:
    // the eye's 98th percentile (the 392nd or the 393rd of the 400) is among the first, about
    // 0.7, so that the catchlights end below it + 0.1 whatever they were.
    let mut values: Vec<f32> = (0..395).map(|i| 0.2 + 0.5 * i as f32 / 394.0).collect();
    values.extend([0.9, 1.0, 1.1, 1.2, 1.3]);
    let lab = Plane {
        width: 400,
        height: 1,
        data: values.iter().map(|&l| [l, 0.0, 0.0]).collect(),
    };
    let eye = plane(400, 1, |_, _| 1.0_f32);
    let mut out = lab.clone();
    tone::catchlights(&mut out, &eye);
    for pair in out.data.windows(2) {
        assert!(pair[0][0] <= pair[1][0], "{pair:?}");
    }
    for pixel in &out.data {
        assert!(pixel[0] < 1.0, "{pixel:?}");
    }
    assert_eq!(
        out.data[..392],
        lab.data[..392],
        "below the knee nothing changes"
    );
    for (after, before) in out.data[395..].iter().zip(&lab.data[395..]) {
        assert!(
            after[0] < before[0],
            "a catchlight is compressed: {after:?}"
        );
        assert!(
            after[0] < 0.7 + 0.1,
            "within a tenth of the knee: {after:?}"
        );
    }
    assert!(
        out.data[399][0] > out.data[395][0],
        "the catchlights are still apart"
    );
}

// ---------------------------------------------------------------------------------------------
// Skin
// ---------------------------------------------------------------------------------------------

/// The mean of a plane over the square [from, to) × [from, to).
fn mean_over(plane: &Plane<f32>, from: u32, to: u32) -> f32 {
    let (mut sum, mut count) = (0.0, 0.0);
    for y in from..to {
        for x in from..to {
            sum += plane.data[(y * plane.width + x) as usize];
            count += 1.0;
        }
    }
    sum / count
}

/// A face of 40 × 40: skin of a = 0.04, b = 0.03 with a little noise, and a far colour (green
/// and yellow) over the square [20, 26) × [20, 26).
fn face_of_skin() -> Plane<[f32; 3]> {
    let mut rng = Rng(5);
    plane(40, 40, |x, y| {
        let (a, b) = (rng.range(-0.005, 0.005), rng.range(-0.005, 0.005));
        if in_square(x, y, 20, 26) {
            [0.6, -0.08, 0.09]
        } else {
            [0.7, 0.04 + a, 0.03 + b]
        }
    })
}

#[test]
fn the_skin_fallback_weighs_the_persons_own_colour_above_a_far_one() {
    let lab = face_of_skin();
    let oval = plane(40, 40, |x, y| f32::from(u8::from(in_square(x, y, 5, 35))));
    let features = plane(40, 40, |_, _| 0.0_f32);
    let no_cheeks = plane(40, 40, |_, _| 0.0_f32);
    // The mask took a strip of 10 × 30 pixels of skin: more than enough to model the colour on.
    let taken = plane(40, 40, |x, y| {
        f32::from(u8::from(in_square(x, y, 5, 35) && x < 15))
    });
    let mask = skin::fallback(&lab, &oval, &features, &taken, &no_cheeks, 30.0);
    let own = mean_over(&mask, 27, 33);
    let far = mean_over(&mask, 21, 25);
    assert!(own > SKIN_OWN, "the person's own colour weighs {own}");
    assert!(far < SKIN_FAR, "the far colour weighs {far}");
    assert!(mask.data[2 * 40 + 2] < 1e-3, "nothing outside the oval");
    // A mask that took fewer than 200 pixels, of the far colour: the cheeks are modelled instead.
    let few = plane(40, 40, |x, y| f32::from(u8::from(in_square(x, y, 21, 25))));
    let cheeks = plane(40, 40, |x, y| f32::from(u8::from(in_square(x, y, 27, 34))));
    let mask = skin::fallback(&lab, &oval, &features, &few, &cheeks, 30.0);
    assert!(mean_over(&mask, 27, 33) > SKIN_OWN);
    assert!(mean_over(&mask, 21, 25) < SKIN_FAR);
}

#[test]
fn coverage_is_the_share_of_the_oval_without_its_features_that_the_mask_takes() {
    let oval = plane(20, 10, |_, _| 1.0_f32);
    let features = plane(20, 10, |x, _| if x < 10 { 1.0 } else { 0.0 });
    // All the features and 3 rows of the 10 columns left: 30 of the 100 pixels counted.
    let mask = plane(20, 10, |x, y| if x < 10 || y < 3 { 1.0 } else { 0.0 });
    assert!((skin::coverage(&mask, &oval, &features) - 0.3).abs() < 1e-6);
    let no_oval = plane(20, 10, |_, _| 0.0_f32);
    assert_eq!(skin::coverage(&mask, &no_oval, &features), 0.0);
}

// ---------------------------------------------------------------------------------------------
// Blemishes
// ---------------------------------------------------------------------------------------------

/// The centres of the red spots planted in [`blemished_face`].
const PLANTED: [(f32, f32); 3] = [(40.5, 40.5), (110.5, 55.5), (70.5, 130.5)];

/// A face of 160 × 160 (F = 200): skin with a little noise, three red spots of σ 1.5 pixels at
/// [`PLANTED`], and a dark line two pixels wide across x = 20..140 at y = 99 and 100.
fn blemished_face() -> Plane<[f32; 3]> {
    let mut rng = Rng(9);
    plane(160, 160, |x, y| {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let red: f32 = PLANTED
            .iter()
            .map(|&(sx, sy)| 0.05 * (-((px - sx).powi(2) + (py - sy).powi(2)) / 4.5).exp())
            .sum();
        let line = if (99..101).contains(&y) && (20..140).contains(&x) {
            -0.12
        } else {
            0.0
        };
        let (noise_l, noise_a) = (rng.range(-0.003, 0.003), rng.range(-0.002, 0.002));
        [0.7 + line + noise_l, 0.03 + red + noise_a, 0.04]
    })
}

#[test]
fn blemish_find_detects_planted_spots_and_rejects_an_elongated_line() {
    let lab = blemished_face();
    let skin = plane(160, 160, |_, _| 1.0_f32);
    let found = blemish::find(&lab, &skin, 200.0, true, false);
    for (sx, sy) in PLANTED {
        let near = found
            .iter()
            .find(|spot| (spot.x - sx).hypot(spot.y - sy) < SPOT_NEAR);
        let Some(spot) = near else {
            panic!("the spot at ({sx}, {sy}) is not among {found:?}");
        };
        assert!(!spot.dark && !spot.mole, "a red spot: {spot:?}");
    }
    for spot in &found {
        let on_line = (spot.y - 100.0).abs() < 6.0 && (15.0..145.0).contains(&spot.x);
        assert!(!on_line, "the line is no blemish: {spot:?}");
    }
    let none = plane(160, 160, |_, _| 0.0_f32);
    assert_eq!(
        blemish::find(&lab, &none, 200.0, true, true),
        [] as [blemish::Found; 0],
        "no skin, no blemish"
    );
}

/// A face of 160 × 160 (F = 200) with a little noise and two dark spots of no redness: a small
/// one (σ 1 pixel) at (40.5, 40.5), and a large and round one (σ 2.5 pixels) at (110.5, 110.5).
/// Their strongest band-passes (σ 0.8 and 1.6 pixels) make them spots of a radius of about 1.7
/// and 3.8 pixels, below and above the 2.4 of a mole.
fn dark_spots_face() -> Plane<[f32; 3]> {
    let mut rng = Rng(17);
    plane(160, 160, |x, y| {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let spot = |cx: f32, cy: f32, sigma: f32| {
            let squared = (px - cx).powi(2) + (py - cy).powi(2);
            -0.1 * (-squared / (2.0 * sigma * sigma)).exp()
        };
        let dark = spot(40.5, 40.5, 1.0) + spot(110.5, 110.5, 2.5);
        let (noise_l, noise_a) = (rng.range(-0.003, 0.003), rng.range(-0.002, 0.002));
        [0.7 + dark + noise_l, 0.03 + noise_a, 0.04]
    })
}

/// The spot of `found` within [`SPOT_NEAR`] of (x, y).
fn found_near(found: &[blemish::Found], x: f32, y: f32) -> Option<blemish::Found> {
    found
        .iter()
        .find(|spot| (spot.x - x).hypot(spot.y - y) < SPOT_NEAR)
        .copied()
}

#[test]
fn blemish_find_tells_a_mole_from_a_small_dark_spot_and_keeps_each_only_as_asked() {
    let lab = dark_spots_face();
    let skin = plane(160, 160, |_, _| 1.0_f32);
    assert_eq!(
        blemish::find(&lab, &skin, 200.0, false, false),
        [] as [blemish::Found; 0],
        "neither is red"
    );
    let dark = blemish::find(&lab, &skin, 200.0, true, false);
    let small = found_near(&dark, 40.5, 40.5).expect("the small dark spot is kept as dark");
    assert!(small.dark && !small.mole, "{small:?}");
    assert_eq!(
        found_near(&dark, 110.5, 110.5),
        None,
        "a mole is kept only with moles"
    );
    let all = blemish::find(&lab, &skin, 200.0, true, true);
    let mole = found_near(&all, 110.5, 110.5).expect("the mole is kept with moles");
    assert!(mole.dark && mole.mole, "{mole:?}");
    assert_eq!(all.len(), 2, "{all:?}");
    let moles = blemish::find(&lab, &skin, 200.0, false, true);
    assert_eq!(moles.len(), 1, "{moles:?}");
    assert!(moles[0].mole, "{moles:?}");
}

/// How far below `ground` the lightness of `lab` is on average within 2 pixels of (48, 48).
fn dip(lab: &Plane<[f32; 3]>, ground: f32) -> f32 {
    let (mut sum, mut count) = (0.0, 0.0);
    for y in 44..52_u32 {
        for x in 44..52_u32 {
            if (x as f32 + 0.5 - 48.0).hypot(y as f32 + 0.5 - 48.0) < 2.0 {
                sum += ground - lab.data[(y * 96 + x) as usize][0];
                count += 1.0;
            }
        }
    }
    sum / count
}

#[test]
fn repair_takes_most_of_a_planted_spot_away_and_nothing_beyond_it() {
    let mut rng = Rng(13);
    let lab = plane(96, 96, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - 48.0, y as f32 + 0.5 - 48.0);
        let spot = -0.1 * (-(dx * dx + dy * dy) / 8.0).exp();
        [
            0.7 + spot + rng.range(-0.003, 0.003),
            0.03 - 0.5 * spot,
            0.04,
        ]
    });
    let mut repaired = lab.clone();
    blemish::repair(&mut repaired, (48.0, 48.0, 5.0), 200.0);
    let (before, after) = (dip(&lab, 0.7), dip(&repaired, 0.7));
    assert!(
        after.abs() < SPOT_LEFT * before,
        "{after} of {before} is left"
    );
    for (i, (got, want)) in repaired.data.iter().zip(&lab.data).enumerate() {
        let (x, y) = ((i % 96) as f32 + 0.5, (i / 96) as f32 + 0.5);
        if (x - 48.0).hypot(y - 48.0) > 7.5 {
            assert_eq!(got, want, "pixel {i} is beyond the repair");
        }
    }
}
