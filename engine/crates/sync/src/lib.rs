//! Laying recordings of one event on one clock: the cameras of a shoot, and the recorder that
//! took its sound, each started by hand at a moment of its own. `DaVinci Resolve` does it where
//! a multicam clip is made (Reference Manual of Resolve 20, pp. 890–891), where clips of a
//! timeline are aligned (pp. 809–810) and where the sound of a recorder is joined to the picture
//! of a camera (pp. 438–443): by timecode, by an In or an Out point set on each, or by the
//! sound that all of them heard.
//!
//! Everything here is a function of numbers: of samples, of features, of times. Nothing reads a
//! file, starts a thread or looks at a clock; the engine reads the sound and keeps what is
//! made of it.
//!
//! # By sound
//!
//! 1. [`features()`]: of the sound of each recording, mixed to one channel at
//!    [`ANALYSIS_RATE`] samples a second, how sharply it rises, a hundred times a second
//!    ([`Extractor`], [`Features`]). They are kept with the media: an hour is 1.4 MB.
//! 2. [`coarse()`]: the lag at which the features of two recordings rise together, to the
//!    hundredth of a second, and how surely ([`Coarse`]); [`inside`] for a short recording
//!    that lies wholly within a long one.
//! 3. [`fine()`]: about that lag, the sound itself in short windows, to the sample ([`windows`],
//!    [`Matcher`], [`fit`]); and from how the lag of the windows changes along the recordings,
//!    the drift of the one clock against the other ([`Drift`]), which is told and not put
//!    right.
//! 4. [`by_sound`] makes of these the [`Alignment`] that every way of aligning gives.
//!
//! # By timecode, and by In and Out
//!
//! [`by_timecode`] and [`by_mark`] give the same [`Alignment`] from where each recording says
//! that it lies on the clock ([`Clock`]: the timecode of a picture at its rate, or the time
//! reference of a Broadcast Wave file), or from a point set on each.
//!
//! # Many recordings
//!
//! [`place()`] lays any number of recordings on one timeline from what was found of pairs of
//! them, and lists those that could not be laid with the reason. [`same_camera`] says which
//! recordings are of one camera, to share an angle.
//!
//! # Times
//!
//! A lag found by sound is a whole number of samples, a [`columbina_model::Time`] whose scale
//! is the rate of the sound. Lags of other kinds, and places on the common timeline, are
//! counted in [`FLICKS`], 705600000 to the second, which every usual rate of samples and of
//! frames divides: [`framed`] turns a place into the frame of a timeline that a clip starts
//! at and what of its source is passed over to start there.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::single_range_in_vec_init,
    reason = "the numerical code counts samples and features in floats and back, and names \
              the two recordings and their sums alike but for which of the two they are of"
)]

pub mod align;
pub mod camera;
pub mod clock;
pub mod coarse;
pub mod features;
mod fft;
pub mod fine;
pub mod line;
pub mod place;

pub use align::{by_sound, judged, Alignment, Drift, Method, Outcome, Reason, Sound};
pub use camera::{same_camera, Angle, Described, Rule, Rules};
pub use clock::{
    by_mark, by_timecode, flicks_of, framed, in_scale, overlap, Clock, Framed, FLICKS,
};
pub use coarse::{
    coarse, confidence_of, inside, Coarse, CoarseOptions, ACCEPTED, FEWEST_FEATURES, MOST_DRIFT,
    RATIO_MOST, RATIO_SURE, REJECTED,
};
pub use features::{
    features, Extractor, Feature, Features, ANALYSIS_RATE, FEATURE_RATE, LOWEST_RATE, VERSION,
};
pub use fine::{fine, fit, windows, Fine, FineOptions, Matcher, Measure, Weighting, Window};
pub use line::{fit as fit_line, Line, Point, Track, FEWEST_FOR_A_SLOPE};
pub use place::{place, Link, Pair, PlaceOptions, Placed, Placement, Residual, Unplaced};

/// Why two recordings cannot be laid against each other by their sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    /// Sound at a rate that features are not made of.
    #[error(
        "features are made of sound of a whole number of hundreds of samples a second, from \
         1000 up, not of {0}"
    )]
    Rate(u32),
    /// Features that are not alike: of another kind, another version or another rate.
    #[error("the features of the two recordings are not of one kind, version and rate")]
    Mismatch,
    /// A recording that is silent.
    #[error("one of the recordings is silent")]
    Silent,
    /// A recording of less than half a second, or a clip longer than what it is sought in.
    #[error("one of the recordings is too short to be laid against the other")]
    TooShort,
    /// Nothing of the one is found in the other.
    #[error("the recordings do not rise together at any lag that lets them overlap enough")]
    NoOverlap,
}

/// Where between three scores a step apart the top of the peak lies, from the middle one: the
/// top of the parabola through them, between −0.5 and 0.5 of a step; 0 where they do not bend
/// downwards.
pub(crate) fn vertex(before: f64, top: f64, after: f64) -> f64 {
    let bend = before - 2.0 * top + after;
    if bend < 0.0 {
        (0.5 * (before - after) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_of_a_peak_lies_towards_its_higher_neighbour() {
        assert!(vertex(1.0, 2.0, 1.0).abs() < 1e-12);
        // y = 4 − (x − 0.25)² at −1, 0 and 1.
        let parabola = |x: f64| 4.0 - (x - 0.25).powi(2);
        let top = vertex(parabola(-1.0), parabola(0.0), parabola(1.0));
        assert!((top - 0.25).abs() < 1e-12);
        assert!(vertex(2.0, 2.0, 2.0).abs() < 1e-12);
        assert!(vertex(1.0, 0.0, 3.0).abs() < 1e-12);
        // What is not the highest of the three is taken no further than half a step.
        assert!((vertex(2.5, 2.0, 0.0) + 0.5).abs() < 1e-12);
    }
}
