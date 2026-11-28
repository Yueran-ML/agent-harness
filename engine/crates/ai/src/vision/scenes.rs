//! Cuts between shots found without a model (spec §13.1, the research §3.4): the classic
//! detection of content, as the content detector of `PySceneDetect` finds them (BSD-3-Clause:
//! its idea read, none of its code). Two pictures that follow each other are compared by the
//! mean absolute difference of their hue, saturation and value, and a difference is a cut as far
//! as it stands above the differences about it. It is the method of media where the model
//! (`TransNetV2`) is not installed, and the one asked by `"method": "classic"`.
//!
//! - [`hsv`] and [`to_hsv`]: the hue, the saturation and the value of a pixel and of a picture.
//! - [`difference`]: how unlike two pictures of one size are, from 0 to 1.
//! - [`classic`]: the probability of a cut at each difference, `min(1, d / (4 × m))`, where `m`
//!   is the median of the differences within [`REACH_SECONDS`] of it, and never less than
//!   [`LEAST_MEDIAN`].
//! - [`prune`]: the cuts of a run of probabilities: those at a threshold or above that are the
//!   greatest within one frame (Prune, Reference Manual 20, p. 461).
//!
//! A slow fade moves each picture a little away from the one before it: its differences are
//! small and like those about them, so no frame of it is a cut, as Resolve finds none in one
//! either (p. 462). The pictures are those that the server gives a model, display sRGB values
//! 0..1, stretched to [`WIDTH`] × [`HEIGHT`] whatever their shape.

/// The width of the pictures that the classic method compares, in pixels.
pub const WIDTH: usize = 64;

/// The height of the pictures that the classic method compares, in pixels.
pub const HEIGHT: usize = 36;

/// How far before and after a difference the differences that it is weighed against reach, in
/// seconds.
pub const REACH_SECONDS: f64 = 2.0;

/// How many times the median of the differences about it a difference is where it is a cut for
/// certain, a probability of 1: one twice the median is a probability of one half.
pub const TIMES_MEDIAN: f32 = 4.0;

/// The least median that a difference is weighed against, so that the noise of a picture that
/// holds still is no cut: one at which a difference of 27 of 255, the default threshold of the
/// content detector of `PySceneDetect`, is a probability of one half, the default threshold of
/// a detection.
pub const LEAST_MEDIAN: f32 = 27.0 / 510.0;

/// A number that a difference or a probability may be: a value that is not a number, or is
/// below nought, is taken for nought.
fn clean(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.max(0.0)
    }
}

/// The hue, the saturation and the value of a pixel of `rgb`, each from 0 to 1: the hue a turn
/// about the circle of colours from red (0) through green (1/3) and blue (2/3), and 0 for a
/// grey, which has none. A channel beyond 0..1 is held to it, and one that is not a number is 0.
#[must_use]
pub fn hsv(rgb: [f32; 3]) -> [f32; 3] {
    let [red, green, blue] = rgb.map(|channel| clean(channel).min(1.0));
    let value = red.max(green).max(blue);
    let chroma = value - red.min(green).min(blue);
    if chroma <= 0.0 {
        return [0.0, 0.0, value];
    }
    let sector = if red >= green && red >= blue {
        ((green - blue) / chroma).rem_euclid(6.0)
    } else if green >= blue {
        (blue - red) / chroma + 2.0
    } else {
        (red - green) / chroma + 4.0
    };
    [sector / 6.0, chroma / value, value]
}

/// The hue, the saturation and the value of each pixel of a picture ([`hsv`]), in its order.
#[must_use]
pub fn to_hsv(pixels: &[[f32; 3]]) -> Vec<[f32; 3]> {
    pixels.iter().copied().map(hsv).collect()
}

/// How unlike two pictures of one size are, as [`hsv`] gives their pixels: the mean, over the
/// pixels and the three of hue, saturation and value, of the absolute difference of each, from 0
/// to 1. Hues are told apart the shorter way about their circle, and that way is counted twice,
/// so that opposite hues differ as much as black and white do. Pictures of no pixel are alike;
/// where one has more pixels than the other, those beyond the other's are left out.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a mean over fewer pixels than an f64 counts exactly, given as the f32 of a difference"
)]
pub fn difference(before: &[[f32; 3]], after: &[[f32; 3]]) -> f32 {
    let count = before.len().min(after.len());
    if count == 0 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    for (one, other) in before.iter().zip(after) {
        let turn = (one[0] - other[0]).abs().min(1.0);
        let hue = 2.0 * turn.min(1.0 - turn);
        let saturation = (one[1] - other[1]).abs();
        let value = (one[2] - other[2]).abs();
        sum += f64::from(clean(hue) + clean(saturation) + clean(value));
    }
    (sum / (3.0 * count as f64)) as f32
}

/// How many differences on each side of one it is weighed against: [`REACH_SECONDS`] at `rate`
/// frames a second, rounded, at least one and at most a million.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a count of frames held to 1..=1e6 before it is made a whole number"
)]
pub fn reach(rate: f64) -> usize {
    let frames = (rate * REACH_SECONDS).round();
    if frames.is_finite() && frames >= 1.0 {
        frames.min(1e6) as usize
    } else {
        1
    }
}

/// The median of `values`, which it reorders: the value in the middle of them sorted (the
/// higher of the two middle ones of an even count); 0 of none.
fn median_of(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let middle = values.len() / 2;
    let (_, median, _) = values.select_nth_unstable_by(middle, f32::total_cmp);
    *median
}

/// The probability of a cut at each of `differences`, the differences of pictures that follow
/// one another, in order: `min(1, d / (TIMES_MEDIAN × m))`, where `d` is the difference and `m`
/// the median of the differences from `reach` before it to `reach` after it (fewer at the ends),
/// itself among them, and never less than [`LEAST_MEDIAN`]. So a difference is a cut for certain
/// where it is four times as large as most about it, and one of a picture that holds still,
/// whose noise is all its differences, is weighed against [`LEAST_MEDIAN`].
#[must_use]
pub fn classic(differences: &[f32], reach: usize) -> Vec<f32> {
    let mut window: Vec<f32> = Vec::with_capacity(reach.saturating_mul(2).saturating_add(1));
    (0..differences.len())
        .map(|at| {
            let from = at.saturating_sub(reach);
            let to = at
                .saturating_add(reach)
                .saturating_add(1)
                .min(differences.len());
            window.clear();
            window.extend(differences[from..to].iter().copied().map(clean));
            let median = median_of(&mut window).max(LEAST_MEDIAN);
            (clean(differences[at]) / (TIMES_MEDIAN * median)).min(1.0)
        })
        .collect()
}

/// The cuts of `probabilities`, of frames that follow one another, by their places among them:
/// each probability above nought, at `threshold` or above, that is greater than the one before
/// it and no less than the one after it. So of detections within one frame of each other only
/// the greatest is kept, and of equal ones side by side the first (Prune, p. 461).
#[must_use]
pub fn prune(probabilities: &[f32], threshold: f32) -> Vec<usize> {
    let at = |index: usize| {
        probabilities
            .get(index)
            .copied()
            .map_or(f32::NEG_INFINITY, clean)
    };
    (0..probabilities.len())
        .filter(|&index| {
            let value = at(index);
            let before = index.checked_sub(1).map_or(f32::NEG_INFINITY, at);
            let after = index.checked_add(1).map_or(f32::NEG_INFINITY, at);
            value > 0.0 && value >= threshold && value > before && value >= after
        })
        .collect()
}

#[cfg(test)]
mod tests {
    //! Bounds that are worked out by hand, not run yet:
    //!
    //! | test | bound | worked out |
    //! |---|---|---|
    //! | flat colours | the cut's probability is 1 | its difference 0.274 against `4 × LEAST_MEDIAN` = 0.212 |
    //! | slow fade | every probability below 0.5 | a step of 1/119 of value: 0.0028 against 0.212, 0.013 |
    //! | noise | every probability below 0.5 | differences of 0.008 at most (a step of 2/255 of red at a chroma of 0.2) against 0.212 |
    //! | opposite hues | a difference of 1/3 within 1e-6 | hue counted 1, saturation and value 0 |

    use super::*;

    /// Red and blue, as a picture of display sRGB gives them.
    const RED: [f32; 3] = [0.8, 0.1, 0.1];
    const BLUE: [f32; 3] = [0.1, 0.2, 0.9];

    /// A picture of one colour, of the size that the classic method compares.
    fn flat(colour: [f32; 3]) -> Vec<[f32; 3]> {
        vec![colour; WIDTH * HEIGHT]
    }

    /// The probability of a cut at each of `pictures` at `rate` frames a second: 0 at the first,
    /// which follows none, and then that of its difference from the one before.
    fn probabilities_of(pictures: &[Vec<[f32; 3]>], rate: f64) -> Vec<f32> {
        let hsv: Vec<Vec<[f32; 3]>> = pictures.iter().map(|picture| to_hsv(picture)).collect();
        let differences: Vec<f32> = hsv
            .windows(2)
            .map(|pair| difference(&pair[0], &pair[1]))
            .collect();
        let mut probabilities = vec![0.0];
        probabilities.extend(classic(&differences, reach(rate)));
        probabilities
    }

    /// Whether two numbers are within a millionth of each other.
    fn close(found: f32, wanted: f32) -> bool {
        (found - wanted).abs() < 1e-6
    }

    #[test]
    fn a_cut_between_two_flat_colours_is_found_at_the_first_frame_of_the_second() {
        let pictures: Vec<Vec<[f32; 3]>> = (0..120)
            .map(|frame| flat(if frame < 60 { RED } else { BLUE }))
            .collect();
        let probabilities = probabilities_of(&pictures, 25.0);
        assert_eq!(prune(&probabilities, 0.5), [60]);
        assert!(close(probabilities[60], 1.0), "{}", probabilities[60]);
    }

    #[test]
    fn a_slow_fade_from_black_to_white_is_no_cut() {
        let pictures: Vec<Vec<[f32; 3]>> = (0..120_u8)
            .map(|frame| flat([f32::from(frame) / 119.0; 3]))
            .collect();
        let probabilities = probabilities_of(&pictures, 25.0);
        assert_eq!(prune(&probabilities, 0.5), [] as [usize; 0]);
        let largest = probabilities.iter().copied().fold(0.0_f32, f32::max);
        assert!(largest < 0.5, "{largest}");
    }

    #[test]
    fn the_noise_of_a_picture_that_holds_still_is_no_cut() {
        let pictures: Vec<Vec<[f32; 3]>> = (0..100_u8)
            .map(|frame| {
                let shade = 0.5 + f32::from(frame % 3) / 255.0;
                flat([shade, 0.4, 0.3])
            })
            .collect();
        let probabilities = probabilities_of(&pictures, 25.0);
        assert_eq!(prune(&probabilities, 0.5), [] as [usize; 0]);
    }

    #[test]
    fn a_change_like_those_about_it_is_less_of_a_cut_than_one_alone() {
        // The same change of colour, once alone and once among changes as large.
        let alone: Vec<Vec<[f32; 3]>> = (0..60)
            .map(|frame| flat(if frame < 30 { RED } else { BLUE }))
            .collect();
        let busy: Vec<Vec<[f32; 3]>> = (0..60)
            .map(|frame| flat(if frame % 2 == 0 { RED } else { BLUE }))
            .collect();
        let alone = probabilities_of(&alone, 25.0);
        let busy = probabilities_of(&busy, 25.0);
        assert!(busy[30] < alone[30], "{} {}", busy[30], alone[30]);
        assert!(busy[30] <= 0.25 + 1e-6, "{}", busy[30]);
    }

    #[test]
    fn prune_keeps_the_greatest_of_detections_within_one_frame_and_the_first_of_equal_ones() {
        let probabilities = [0.0, 0.6, 0.8, 0.0, 0.7, 0.7, 0.2, 0.9];
        assert_eq!(prune(&probabilities, 0.5), [2, 4, 7]);
        // Below the threshold nothing is a cut, however it stands out.
        assert_eq!(prune(&[0.0, 0.4, 0.0], 0.5), [] as [usize; 0]);
        // And a run of noughts is none at any threshold.
        assert_eq!(prune(&[0.0; 4], 0.0), [] as [usize; 0]);
    }

    #[test]
    fn the_hue_saturation_and_value_of_primaries_and_of_a_grey_are_those_of_the_circle() {
        let found = [
            hsv([1.0, 0.0, 0.0]),
            hsv([0.0, 1.0, 0.0]),
            hsv([0.0, 0.0, 1.0]),
            hsv([0.5, 0.5, 0.5]),
        ];
        let wanted = [
            [0.0, 1.0, 1.0],
            [1.0 / 3.0, 1.0, 1.0],
            [2.0 / 3.0, 1.0, 1.0],
            [0.0, 0.0, 0.5],
        ];
        for (found, wanted) in found.iter().zip(&wanted) {
            assert!(
                found.iter().zip(wanted).all(|(f, w)| close(*f, *w)),
                "{found:?} {wanted:?}"
            );
        }
    }

    #[test]
    fn alike_pictures_do_not_differ_and_opposite_hues_differ_by_a_third() {
        let red = to_hsv(&flat([1.0, 0.0, 0.0]));
        let cyan = to_hsv(&flat([0.0, 1.0, 1.0]));
        assert!(close(difference(&red, &red), 0.0));
        assert!(close(difference(&red, &cyan), 1.0 / 3.0));
        assert!(close(difference(&[], &red), 0.0));
    }

    #[test]
    fn the_reach_is_two_seconds_of_frames_and_never_none() {
        assert_eq!(reach(25.0), 50);
        assert_eq!(reach(24_000.0 / 1001.0), 48);
        assert_eq!(reach(0.0), 1);
        assert_eq!(reach(f64::NAN), 1);
    }
}
