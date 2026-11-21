//! Three and more recordings of one event laid on one timeline by their sound, each pair of
//! them aligned as the engine would: the features, the judgement, the windows, and the tree
//! of the surest pairs; with a recording of something else, and a silent one, that are not
//! laid.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::similar_names,
    reason = "samples and features of tests"
)]

mod common;

use columbina_model::Rate;
use columbina_sync::{
    by_sound, coarse, features, fine, flicks_of, framed, in_scale, judged, place, CoarseOptions,
    Feature, Features, FineOptions, Method, Outcome, Pair, PlaceOptions, Placement, Reason, FLICKS,
};
use common::{low_passed, noisy, reverberant, scaled, speech, RATE};

/// A second of the sound of the tests, in samples.
const SECOND: usize = RATE as usize;

/// A sample of the sound of the tests, in flicks.
const SAMPLE: i64 = (FLICKS / RATE) as i64;

/// Every pair of the recordings aligned by sound, as the engine does it: the features of each
/// made once, each pair judged, and the windows measured of those that are taken.
fn pairs_of(recordings: &[Vec<f32>]) -> Vec<Pair> {
    let rises: Vec<Features> = recordings
        .iter()
        .map(|sound| features(sound, RATE, Feature::SpectralFlux).unwrap())
        .collect();
    let mut pairs = Vec::new();
    for first in 0..recordings.len() {
        for second in first + 1..recordings.len() {
            let found = coarse(&rises[first], &rises[second], &CoarseOptions::default());
            let outcome = match judged(found) {
                Ok(found) => {
                    let (ours, theirs) = (&recordings[first], &recordings[second]);
                    let refined = fine(
                        ours,
                        theirs,
                        RATE,
                        &found.in_samples(RATE),
                        &FineOptions::default(),
                    );
                    Outcome::Aligned(by_sound(
                        RATE,
                        ours.len() as u64,
                        theirs.len() as u64,
                        &found,
                        refined.as_ref(),
                    ))
                }
                Err(why) => Outcome::Failed(why),
            };
            pairs.push(Pair {
                first,
                second,
                outcome,
            });
        }
    }
    pairs
}

/// Where each recording that was laid starts, in samples of the sound of the tests.
fn starts(placement: &Placement) -> Vec<(usize, i64)> {
    placement
        .placed
        .iter()
        .map(|placed| (placed.index, in_scale(placed.at, RATE).ticks))
        .collect()
}

/// The event: 90 s of speech. A recorder that ran for its first minute; a camera at a
/// distance, from 20 s and 137 samples to 80 s; and a second camera, close but noisy, from 35 s
/// and 5 samples to 55 s.
fn event() -> Vec<Vec<f32>> {
    let sound = speech(11, 90);
    let far = &sound[20 * SECOND + 137..80 * SECOND];
    let far = noisy(
        &reverberant(&scaled(&low_passed(far, 9), 0.05), 344, 0.5),
        41,
        6.0,
    );
    let near = noisy(&sound[35 * SECOND + 5..55 * SECOND], 42, 10.0);
    vec![sound[..60 * SECOND].to_vec(), far, near]
}

#[test]
fn three_recordings_of_one_event_are_laid_on_one_timeline_to_the_sample() {
    let recordings = event();
    let pairs = pairs_of(&recordings);
    assert_eq!(pairs.len(), 3);
    let placement = place(3, &pairs, &PlaceOptions::default());
    assert_eq!(placement.about, Some(0));
    assert_eq!(placement.unplaced.len(), 0);
    let starts = starts(&placement);
    assert_eq!(starts[0], (0, 0));
    assert!((starts[1].1 - 160_137).abs() <= 1, "{starts:?}");
    assert!((starts[2].1 - 280_005).abs() <= 1, "{starts:?}");
    assert!(placement
        .placed
        .iter()
        .skip(1)
        .all(|placed| placed.by.is_some_and(|by| by.method == Method::Sound)));
    // The pair that the tree left out agrees with where the tree put its two, to a sample.
    assert_eq!(placement.residuals.len(), 1);
    assert!(placement.worst().ticks <= SAMPLE, "{placement:?}");
    // On a timeline of 25 frames a second the distant camera starts at frame 501, 263 samples
    // into itself.
    let put = framed(placement.placed[1].at, Rate { num: 25, den: 1 });
    assert_eq!(put.frame, 501);
    let passed = in_scale(put.skip, RATE).ticks;
    assert!((passed - 183).abs() <= 1, "{put:?}");
    assert_eq!(
        flicks_of(placement.placed[1].at) + put.skip.ticks,
        501 * i64::from(FLICKS / 25)
    );
}

#[test]
fn a_recording_of_something_else_and_a_silent_one_are_listed_and_not_laid() {
    let mut recordings = event();
    // Another event, and a recorder whose microphone was off.
    recordings.push(speech(12, 40));
    recordings.push(vec![0.0; 20 * SECOND]);
    let pairs = pairs_of(&recordings);
    assert_eq!(pairs.len(), 10);
    let placement = place(5, &pairs, &PlaceOptions::default());
    let starts = starts(&placement);
    assert_eq!(starts.len(), 3);
    assert_eq!(starts[0], (0, 0));
    assert!((starts[1].1 - 160_137).abs() <= 1, "{starts:?}");
    assert!((starts[2].1 - 280_005).abs() <= 1, "{starts:?}");
    assert_eq!(placement.unplaced.len(), 2);
    let (other, silent) = (placement.unplaced[0], placement.unplaced[1]);
    assert_eq!(other.index, 3);
    assert!(
        matches!(other.reason, Reason::NoOverlap | Reason::LowConfidence),
        "{other:?}"
    );
    assert_eq!((silent.index, silent.reason), (4, Reason::Silent));
    // Four of them, with the one that is of something else: three are laid still.
    let four = place(4, &pairs, &PlaceOptions::default());
    assert_eq!(four.placed.len(), 3);
    assert_eq!(four.unplaced.len(), 1);
    assert_eq!(four.unplaced[0].index, 3);
    // And three: the recorder, the distant camera, and as the third the one that is of
    // something else, which is not laid.
    let kept = [0, 1, 3];
    let three: Vec<Pair> = pairs
        .iter()
        .filter(|pair| kept.contains(&pair.first) && kept.contains(&pair.second))
        .map(|pair| Pair {
            first: pair.first.min(2),
            second: pair.second.min(2),
            outcome: pair.outcome,
        })
        .collect();
    assert_eq!(three.len(), 3);
    let placement = place(3, &three, &PlaceOptions::default());
    let starts = self::starts(&placement);
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[0], (0, 0));
    assert!((starts[1].1 - 160_137).abs() <= 1, "{starts:?}");
    assert_eq!(placement.unplaced.len(), 1);
    assert_eq!(placement.unplaced[0].index, 2);
    assert_ne!(placement.unplaced[0].reason, Reason::Silent);
}
