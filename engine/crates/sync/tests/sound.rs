//! Two recordings of one sound laid against each other: the lag is known, since the second is
//! cut from the first, and it is found to the feature and to the sample, through noise, through
//! a room and a distance, and beside a clock that drifts; and recordings that share nothing
//! are told so.
//!
//! The sound is made here, the same each run (`common`): 8000 samples a second, a hop of 80.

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

use columbina_model::{Rate, Time};
use columbina_sync::{
    by_sound, coarse, features, fine, inside, judged, Alignment, Coarse, CoarseOptions, Extractor,
    Feature, Features, FineOptions, Reason, SyncError, Weighting, ACCEPTED,
};
use common::{
    bursts, chirps, drifted, low_passed, noisy, reverberant, scaled, speech, spiky, stretched, RATE,
};

/// A second of the sound of the tests, in samples.
const SECOND: usize = RATE as usize;

/// The features of a sound of the tests.
fn rises(sound: &[f32]) -> Features {
    features(sound, RATE, Feature::SpectralFlux).unwrap()
}

/// What the features of two sounds find, and the alignment that the windows make of it.
fn laid_with(first: &[f32], second: &[f32], options: &FineOptions) -> (Coarse, Alignment) {
    let found = coarse(&rises(first), &rises(second), &CoarseOptions::default()).unwrap();
    let refined = fine(first, second, RATE, &found.in_samples(RATE), options);
    let aligned = by_sound(
        RATE,
        first.len() as u64,
        second.len() as u64,
        &found,
        refined.as_ref(),
    );
    (found, aligned)
}

fn laid(first: &[f32], second: &[f32]) -> (Coarse, Alignment) {
    laid_with(first, second, &FineOptions::default())
}

/// A lag of whole samples of the sound of the tests.
fn samples(ticks: i64) -> Time {
    Time { ticks, scale: RATE }
}

#[test]
fn a_part_of_a_recording_is_found_where_it_was_cut_from_to_the_feature_and_to_the_sample() {
    let whole = speech(1, 60);
    // 1234 hops into it: the features of the part are those of the whole, 1234 later.
    let from = 1234 * 80;
    let (found, aligned) = laid(&whole, &whole[from..from + 20 * SECOND]);
    assert!((found.track.lag - 1234.0).abs() < 0.1, "{found:?}");
    assert!(found.confidence >= 0.99, "{found:?}");
    assert_eq!((found.blocks, found.of), (1, 1));
    assert_eq!(aligned.lag, samples(98_720));
    let sound = aligned.sound.unwrap();
    assert!(sound.refined && sound.rest.abs() < 0.05, "{sound:?}");
    assert!((sound.over - 20.0).abs() < 1e-6);
    assert!(sound.strength > 0.9);
    // Where they are one sound, no clock drifts.
    let drift = sound.drift.unwrap();
    assert!(
        drift.ppm.abs() < 0.5 && drift.apart.abs() < 1e-5,
        "{drift:?}"
    );
    // 37 samples further, between two hops: the features are a feature off at most, and the
    // windows find the sample.
    let from = from + 37;
    let (found, aligned) = laid(&whole, &whole[from..from + 20 * SECOND]);
    assert!((found.track.lag - 1234.46).abs() < 1.0, "{found:?}");
    assert!(found.confidence >= 0.99, "{found:?}");
    assert_eq!(aligned.lag, samples(98_757));
}

#[test]
fn bursts_of_noise_and_chirps_are_found_as_speech_is() {
    let knocks = bursts(2, 60);
    let (found, aligned) = laid(&knocks, &knocks[40_011..40_011 + 20 * SECOND]);
    assert!(found.confidence >= 0.99, "{found:?}");
    assert_eq!(aligned.lag, samples(40_011));
    let sweeps = chirps(3, 60);
    let (found, aligned) = laid(&sweeps, &sweeps[24_005..24_005 + 20 * SECOND]);
    assert!(found.confidence >= 0.99, "{found:?}");
    assert_eq!(aligned.lag, samples(24_005));
}

#[test]
fn a_second_recording_that_starts_first_has_a_lag_below_nought() {
    let whole = speech(1, 60);
    // The first starts 20 s into the sound, the second 5 s and 3 samples into it.
    let (found, aligned) = laid(&whole[20 * SECOND..], &whole[5 * SECOND + 3..45 * SECOND]);
    assert!((found.track.lag + 1500.0).abs() < 1.0, "{found:?}");
    assert_eq!(aligned.lag, samples(-119_997));
    // They run together from the start of the first to the end of the second: 25 s.
    assert!((aligned.sound.unwrap().over - 25.0).abs() < 1e-3);
}

#[test]
fn a_short_clip_is_found_inside_a_long_recording() {
    let long = speech(4, 120);
    let from = 70 * SECOND + 3;
    let clip = &long[from..from + 8 * SECOND];
    let options = CoarseOptions::default();
    let found = inside(&rises(&long), &rises(clip), &options).unwrap();
    assert!((found.track.lag - 7000.04).abs() < 1.0, "{found:?}");
    assert!(found.confidence >= ACCEPTED, "{found:?}");
    // All of the clip overlaps: its 797 features.
    assert_eq!(found.overlap, 797);
    let refined = fine(
        &long,
        clip,
        RATE,
        &found.in_samples(RATE),
        &FineOptions::default(),
    );
    let aligned = by_sound(
        RATE,
        long.len() as u64,
        clip.len() as u64,
        &found,
        refined.as_ref(),
    );
    assert_eq!(aligned.lag, samples(560_003));
    // A lag that is known to within a second is sought there alone.
    let near = CoarseOptions {
        lags: Some((6950, 7050)),
        ..options
    };
    let sought = coarse(&rises(&long), &rises(clip), &near).unwrap();
    assert!((sought.track.lag - 7000.04).abs() < 1.0, "{sought:?}");
    // Sought where it is not, the best there is no better than the rest.
    let elsewhere = CoarseOptions {
        lags: Some((1000, 3000)),
        ..options
    };
    let missed = coarse(&rises(&long), &rises(clip), &elsewhere).unwrap();
    assert!(missed.confidence < 0.01, "{missed:?}");
    // What is longer than a recording is not inside it.
    assert_eq!(
        inside(&rises(clip), &rises(&long), &options),
        Err(SyncError::TooShort)
    );
}

#[test]
fn noise_of_its_own_on_each_recording_leaves_the_lag_where_it_is() {
    let whole = speech(1, 60);
    let part = &whole[98_757..98_757 + 20 * SECOND];
    // 20 dB, 10 dB and 0 dB of the sound over the noise, on both.
    for (snr, strength) in [(20.0, 0.8), (10.0, 0.6), (0.0, 0.3)] {
        let first = noisy(&whole, 120, snr);
        let second = noisy(part, 220, snr);
        let (found, aligned) = laid(&first, &second);
        assert!(
            (found.track.lag - 1234.46).abs() < 1.0,
            "{snr} dB: {found:?}"
        );
        assert!(found.confidence >= ACCEPTED, "{snr} dB: {found:?}");
        assert!(found.strength > strength, "{snr} dB: {found:?}");
        assert_eq!(aligned.lag, samples(98_757), "{snr} dB");
    }
}

#[test]
fn the_microphone_of_a_distant_camera_is_laid_against_a_recorder() {
    let recorder = speech(1, 60);
    let part = &recorder[98_757..98_757 + 20 * SECOND];
    // Another level alone, 34 dB down: the features are the same, to what a float holds.
    let quiet = scaled(part, 0.02);
    let (as_loud, as_quiet) = (rises(part), rises(&quiet));
    for (loud, quiet) in as_loud.values().iter().zip(as_quiet.values()) {
        assert!((loud - quiet).abs() < 1e-3, "{loud} against {quiet}");
    }
    let (found, aligned) = laid(&recorder, &quiet);
    assert!(found.confidence >= 0.99, "{found:?}");
    assert_eq!(aligned.lag, samples(98_757));
    // Without its high frequencies.
    let dull = low_passed(part, 9);
    let (found, aligned) = laid(&recorder, &dull);
    assert!(found.confidence >= 0.99, "{found:?}");
    assert_eq!(aligned.lag, samples(98_757));
    // And all of it: dull, 26 dB down, in a room that echoes after 43 ms, with noise of its
    // own 6 dB below it.
    let camera = noisy(&reverberant(&scaled(&dull, 0.05), 344, 0.5), 300, 6.0);
    let (found, aligned) = laid(&recorder, &camera);
    assert!((found.track.lag - 1234.46).abs() < 1.5, "{found:?}");
    assert!(found.confidence >= ACCEPTED, "{found:?}");
    assert!((aligned.lag.ticks - 98_757).abs() <= 1, "{aligned:?}");
}

#[test]
fn the_echo_of_a_room_does_not_move_the_lag() {
    let whole = speech(1, 60);
    let part = &whole[98_757..98_757 + 20 * SECOND];
    // An echo after 43 ms at half the level, and one after 150 ms at six tenths of it.
    for (delay, feedback) in [(344, 0.5), (1200, 0.6)] {
        let (found, aligned) = laid(&whole, &reverberant(part, delay, feedback));
        assert!(
            (found.track.lag - 1234.46).abs() < 1.5,
            "{delay}: {found:?}"
        );
        assert!(found.confidence >= ACCEPTED, "{delay}: {found:?}");
        assert_eq!(aligned.lag, samples(98_757), "{delay}");
    }
}

#[test]
fn the_drift_of_a_clock_is_measured_and_told_in_frames_at_the_end() {
    let whole = speech(5, 130);
    for ppm in [20.0, -20.0, 50.0, -50.0, 100.0, -100.0] {
        // 100 s of the sound from sample 4013, by a clock that is `ppm` slow.
        let second = drifted(&whole, 4013, 100 * SECOND, ppm);
        let (found, aligned) = laid(&whole, &second);
        assert!(found.confidence >= 0.99, "{ppm}: {found:?}");
        // The lag is the one at the start of the second, where the two first run together.
        assert!((aligned.lag.ticks - 4013).abs() <= 1, "{ppm}: {aligned:?}");
        let drift = aligned.sound.unwrap().drift.unwrap();
        assert!((drift.ppm - ppm).abs() < 2.0, "{ppm}: {drift:?}");
        assert!((drift.over - 100.0).abs() < 0.1, "{ppm}: {drift:?}");
        // Over 100 s, a ten-thousandth of that for each hundred parts in a million.
        assert!((drift.apart - ppm * 1e-4).abs() < 3e-4, "{ppm}: {drift:?}");
        assert!(drift.windows >= 20 && drift.of == 24, "{ppm}: {drift:?}");
        let film = Rate { num: 24, den: 1 };
        assert!((drift.frames_apart(film) - ppm * 24e-4).abs() < 0.01);
        // At most 10 ms: no half frame of 24 a second, and more than one of 60 from 84 parts
        // in a million.
        assert!(!drift.warns(film));
        assert_eq!(drift.warns(Rate { num: 60, den: 1 }), ppm.abs() > 90.0);
    }
}

#[test]
fn a_distant_camera_whose_clock_drifts_is_laid_and_its_drift_measured() {
    let whole = speech(5, 130);
    let heard = drifted(&whole, 4013, 100 * SECOND, 60.0);
    let camera = noisy(
        &reverberant(&scaled(&low_passed(&heard, 9), 0.05), 344, 0.5),
        301,
        6.0,
    );
    let (found, aligned) = laid(&whole, &camera);
    assert!(found.confidence >= ACCEPTED, "{found:?}");
    assert!((aligned.lag.ticks - 4013).abs() <= 1, "{aligned:?}");
    let drift = aligned.sound.unwrap().drift.unwrap();
    assert!((drift.ppm - 60.0).abs() < 3.0, "{drift:?}");
}

#[test]
fn recordings_that_share_nothing_are_told_so_and_are_not_laid() {
    let whole = speech(1, 60);
    let options = CoarseOptions::default();
    let unrelated = [
        (speech(6, 60), speech(7, 30)),
        (speech(16, 60), speech(17, 30)),
        (bursts(8, 60), bursts(9, 40)),
        (speech(6, 60), bursts(9, 40)),
        // Two parts of one sound that do not overlap.
        (whole[..30 * SECOND].to_vec(), whole[40 * SECOND..].to_vec()),
    ];
    for (number, (first, second)) in unrelated.iter().enumerate() {
        let found = coarse(&rises(first), &rises(second), &options);
        let confidence = found.as_ref().map_or(0.0, |found| found.confidence);
        assert!(confidence < 0.3, "pair {number}: {found:?}");
        let why = judged(found).unwrap_err();
        assert!(
            matches!(why, Reason::NoOverlap | Reason::LowConfidence),
            "pair {number}: {why:?}"
        );
    }
}

#[test]
fn a_silent_recording_is_not_laid_against_anything() {
    let whole = rises(&speech(1, 30));
    let nothing = rises(&vec![0.0; 10 * SECOND]);
    assert!(nothing.silent() && !whole.silent());
    let options = CoarseOptions::default();
    for (first, second) in [(&whole, &nothing), (&nothing, &whole), (&nothing, &nothing)] {
        let found = coarse(first, second, &options);
        assert_eq!(found, Err(SyncError::Silent));
        assert_eq!(judged(found), Err(Reason::Silent));
    }
    // Features of other kinds, or of sound of another rate, are not laid against each other.
    let other = features(&speech(1, 30), RATE, Feature::EnergyFlux).unwrap();
    assert_eq!(coarse(&whole, &other, &options), Err(SyncError::Mismatch));
    let faster = features(&speech(1, 30), 16000, Feature::SpectralFlux).unwrap();
    assert_eq!(coarse(&whole, &faster, &options), Err(SyncError::Mismatch));
    // And less than half a second is too short.
    let short = rises(&speech(1, 30)[..3000]);
    assert_eq!(coarse(&whole, &short, &options), Err(SyncError::TooShort));
}

#[test]
fn the_other_feature_and_the_other_weighting_find_the_same_lag() {
    let whole = speech(1, 60);
    let part = &whole[98_720..98_720 + 20 * SECOND];
    // The rise of the energy of the whole frame.
    let of = |sound: &[f32]| features(sound, RATE, Feature::EnergyFlux).unwrap();
    let found = coarse(&of(&whole), &of(part), &CoarseOptions::default()).unwrap();
    assert!((found.track.lag - 1234.0).abs() < 0.1, "{found:?}");
    assert!(found.confidence >= 0.99, "{found:?}");
    // The phase transform, of a part that starts between two hops.
    let phat = FineOptions {
        weighting: Weighting::Phat,
        ..FineOptions::default()
    };
    let part = &whole[98_757..98_757 + 20 * SECOND];
    let (_, aligned) = laid_with(&whole, part, &phat);
    assert_eq!(aligned.lag, samples(98_757));
    assert!(aligned.sound.unwrap().refined);
}

#[test]
fn the_features_of_a_sound_are_the_same_however_it_is_given() {
    let whole = speech(1, 20);
    let at_once = rises(&whole);
    assert_eq!(at_once.len(), (whole.len() - 256) / 80 + 1);
    for part in [1, 7, 80, 255, 256, 1000, 4096] {
        let mut extractor = Extractor::new(RATE, Feature::SpectralFlux).unwrap();
        for piece in whole.chunks(part) {
            extractor.push(piece);
        }
        let in_parts = extractor.finish();
        assert_eq!(in_parts.values(), at_once.values(), "in parts of {part}");
        assert_eq!(in_parts.samples(), at_once.samples());
        assert!((in_parts.level_db() - at_once.level_db()).abs() < 1e-3);
    }
    // And they come back from what is kept of them.
    assert_eq!(Features::from_bytes(&at_once.to_bytes()), Some(at_once));
}

#[test]
fn long_recordings_are_laid_in_blocks_that_agree_on_a_lag_that_drifts() {
    // Ten minutes of features, and 500 s of them from the 50th second by a clock that drifts,
    // with rises of its own among them; blocks of 30 s, so that there are sixteen.
    let first = spiky(21, 60_000);
    let options = CoarseOptions {
        block: 3000,
        ..CoarseOptions::default()
    };
    for ppm in [100.0, -100.0, 0.0] {
        let second: Vec<f32> = stretched(&first, 5000, 50_000, ppm)
            .iter()
            .zip(spiky(22, 50_000))
            .map(|(&shared, own)| shared + 0.5 * own)
            .collect();
        let found = coarse(
            &Features::of_values(RATE, first.clone()),
            &Features::of_values(RATE, second),
            &options,
        )
        .unwrap();
        assert_eq!((found.blocks, found.of), (16, 16), "{ppm}: {found:?}");
        assert!(found.confidence >= 0.99, "{ppm}: {found:?}");
        // At the start of the second, the 5000th feature of the first, the lag is 5000.
        let at_start = found.track.lag_at(5000.0);
        assert!((at_start - 5000.0).abs() < 1.5, "{ppm}: {found:?}");
        assert!((found.track.ppm() - ppm).abs() < 20.0, "{ppm}: {found:?}");
        // In samples, of 80 to a feature.
        let in_samples = found.in_samples(RATE);
        assert!((in_samples.lag_at(400_000.0) - 80.0 * at_start).abs() < 1e-6);
    }
    // Features that share nothing: no two blocks agree, and the surest of them is not sure.
    let other = Features::of_values(RATE, spiky(23, 50_000));
    let found = coarse(&Features::of_values(RATE, first), &other, &options).unwrap();
    assert_eq!((found.blocks, found.of), (1, 16), "{found:?}");
    assert!(found.confidence < 0.3, "{found:?}");
}
