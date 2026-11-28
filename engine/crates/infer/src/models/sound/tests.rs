//! The processing of the models of sound, tried with fake runs: no runtime, no model file. Each
//! fake checks the tensors that it is given and answers as its model would, from what it is
//! given: the identity, a gain of its own, or values that tell where they were read.
//!
//! The bounds of this file, each a guess until it is first run but the one of the vocals of
//! MDX-NET, which the brief sets:
//!
//! | what | bound |
//! |---|---|
//! | a sound through fakes of unity gains and of the identity filter, against itself | 1e-4 |
//! | a sound through fakes that take all away, limited to 20 dB, against a tenth of it | 1e-4 |
//! | the vocals of an identity MDX-NET, against the sound below its bins, compensated | 1e-3 |
//! | a stem of four identity estimates against a quarter of the mixture, and their sum | 1e-4 |
//! | the stem of the one estimate not silent, against the mixture; the others, silence | 1e-4 |
//! | pieces joined by their weights, against the sound (1 to 10) they were cut of | 1e-5 |
//! | a weight, a mask and the four masks added up, the share of a limited attenuation | 1e-6 |
//! | the features of a silent frame, against those of libDF's first states | 1e-5 |
//! | the normalised feature of a low bin of one magnitude after 1000 frames | 1e-3 |
//!
//! The widths of the ERB bands are worked out by hand from libDF's way of making them (read, not
//! copied): a guess too until the test is first run.

use std::cell::{Cell, RefCell};
use std::f64::consts::{PI, TAU};

use rustfft::num_complex::Complex32;

use super::{beat_this, dfn3, joined, mdx, piece_of, spleeter, weights, yamnet, Pieces};
use crate::error::InferError;
use crate::models::Run;
use crate::tensor::{Input, Output, OutputData};
use crate::Cancel;

/// How far a sound may come back from the fakes of `DeepFilterNet3`. GUESS.
const DFN3_BACK: f32 = 1e-4;

/// How far the vocals of an identity MDX-NET may lie from the sound below its bins times its
/// compensation (the brief's bound).
const MDX_BACK: f32 = 1e-3;

/// How far a stem of Spleeter's fakes may lie from what its mask makes of the mixture. GUESS.
const STEMS_BACK: f32 = 1e-4;

/// How far pieces joined by their weights may lie from the sound they were cut of, of values from
/// 1 to 10 (a few roundings of a weighed mean). GUESS.
const JOINED_BACK: f32 = 1e-5;

/// How far a weight, a mask, a sum of masks or the share of a limited attenuation may lie from
/// what it is worked out to be. GUESS.
const SHARE: f32 = 1e-6;

/// How far the features of a silent frame may lie from those of libDF's first states. GUESS.
const SILENT_FEATURE: f32 = 1e-5;

/// How far the normalised feature of a low bin of one magnitude may lie from the root of that
/// magnitude after 1000 frames. GUESS.
const UNIT_FEATURE: f32 = 1e-3;

/// The samples over which the tones of the tests fade in and out.
const FADE: usize = 8_192;

/// The names of the outputs of the encoder of `DeepFilterNet3`, in the registry's order.
const ENCODED: [&str; 7] = ["e0", "e1", "e2", "e3", "emb", "c0", "lsnr"];

/// What a run gives.
type Ran = Result<Vec<Output>, InferError>;

/// An output of floats called `name`, of `shape`.
fn output(name: &str, shape: &[i64], data: Vec<f32>) -> Output {
    Output {
        name: name.to_owned(),
        shape: shape.to_vec(),
        data: OutputData::F32(data),
    }
}

/// The shape and the values of a tensor of floats.
fn floats_of(input: &Input) -> (&[usize], &[f32]) {
    let Input::F32 { shape, data } = input else {
        panic!("a tensor of floats was given");
    };
    (shape.as_slice(), data.as_slice())
}

/// The largest difference between two sounds of one length (infinite where one is not a number).
fn largest_difference(sound: &[f32], other: &[f32]) -> f32 {
    assert_eq!(sound.len(), other.len());
    sound.iter().zip(other).fold(0.0, |most, (a, b)| {
        let difference = (a - b).abs();
        if difference.is_nan() {
            f32::INFINITY
        } else {
            most.max(difference)
        }
    })
}

/// How much of a sound of `length` samples sounds at sample `at`: half a Hann window over its
/// first and its last [`FADE`] samples, all of it between.
fn fade(at: usize, length: usize) -> f64 {
    let edge = at.min(length.saturating_sub(at + 1));
    if edge >= FADE {
        1.0
    } else {
        0.5 - 0.5 * (PI * edge as f64 / FADE as f64).cos()
    }
}

/// `length` samples at `rate` of the sines `parts` (frequency in Hz, amplitude), faded in and
/// out ([`fade`]): no frequency but theirs, and silence at either end.
fn tones(length: usize, rate: f64, parts: &[(f64, f64)]) -> Vec<f32> {
    (0..length)
        .map(|at| {
            let time = at as f64 / rate;
            let sum: f64 = parts
                .iter()
                .map(|&(frequency, amplitude)| amplitude * (TAU * frequency * time).sin())
                .sum();
            (sum * fade(at, length)) as f32
        })
        .collect()
}

/// `length` samples at `rate` of two tones and some noise, the same at every run.
fn noise_and_tones(length: usize, rate: f64) -> Vec<f32> {
    let mut state = 0x2545_f491_u32;
    (0..length)
        .map(|at| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f64::from(state >> 8) / 16_777_216.0 - 0.5;
            let time = at as f64 / rate;
            let tone = 0.3 * (TAU * 440.0 * time).sin() + 0.2 * (TAU * 2_500.0 * time).sin();
            (tone + 0.1 * noise) as f32
        })
        .collect()
}

/// A fake that counts its runs in `runs`, sets `cancel` and gives `outputs`.
fn cancelling<'a>(
    cancel: &'a Cancel,
    runs: &'a Cell<u32>,
    outputs: Vec<Output>,
) -> impl Fn(Vec<Input>) -> Ran + 'a {
    move |_: Vec<Input>| {
        runs.set(runs.get() + 1);
        cancel.cancel();
        Ok(outputs.clone())
    }
}

/// A fake encoder of `DeepFilterNet3`: it checks the features that it is given (the ERB levels
/// and the low bins of one block, moved two frames ahead, so that the last two frames are
/// zeros), keeps the frames of each block in `blocks`, and gives each of its outputs as one value
/// a frame, the value its place in the registry's order, in the opposite order (the decoders
/// find them by their names).
fn fake_encoder(blocks: &RefCell<Vec<usize>>) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| {
        assert_eq!(inputs.len(), 2);
        let (erb_shape, erb) = floats_of(&inputs[0]);
        let (spec_shape, spec) = floats_of(&inputs[1]);
        let count = erb_shape[2];
        assert_eq!(erb_shape, [1, 1, count, dfn3::BANDS]);
        assert_eq!(spec_shape, [1, 2, count, dfn3::DF_BINS]);
        let ahead = count - dfn3::LOOKAHEAD;
        assert!(erb[ahead * dfn3::BANDS..].iter().all(|&value| value == 0.0));
        assert_ne!(
            erb[(ahead - 1) * dfn3::BANDS..ahead * dfn3::BANDS],
            [0.0; dfn3::BANDS]
        );
        for plane in spec.chunks(count * dfn3::DF_BINS) {
            assert!(plane[ahead * dfn3::DF_BINS..]
                .iter()
                .all(|&value| value == 0.0));
        }
        blocks.borrow_mut().push(count);
        Ok(ENCODED
            .iter()
            .enumerate()
            .rev()
            .map(|(place, name)| output(name, &[1, 1, count as i64, 1], vec![place as f32; count]))
            .collect())
    }
}

/// The places (in the registry's order of the encoder's outputs) of what a fake decoder is
/// given, and the frames of its block.
fn places_of(inputs: &[Input]) -> (Vec<f32>, usize) {
    let places = inputs.iter().map(|input| floats_of(input).1[0]).collect();
    (places, floats_of(&inputs[0]).0[2])
}

/// A fake ERB decoder of `DeepFilterNet3`: it checks that it is given the encoder's `emb`, `e3`,
/// `e2`, `e1` and `e0`, in that order, and gives every band of every frame the gain `gain`.
fn fake_gains(gain: f32) -> impl Fn(Vec<Input>) -> Ran {
    move |inputs: Vec<Input>| {
        let (places, count) = places_of(&inputs);
        assert_eq!(places, [4.0, 3.0, 2.0, 1.0, 0.0]);
        Ok(vec![output(
            "m",
            &[1, 1, count as i64, dfn3::BANDS as i64],
            vec![gain; count * dfn3::BANDS],
        )])
    }
}

/// The coefficients of a deep filter (`[frames][96][5]`, complex) that takes of each low bin the
/// noisy bin of the frame `tap` places on from two before it, times one: 2 is the frame itself.
fn picking(frames: usize, tap: usize) -> Vec<f32> {
    let mut coefficients = vec![0.0; frames * dfn3::DF_BINS * dfn3::ORDER * 2];
    for at in 0..frames * dfn3::DF_BINS {
        coefficients[(at * dfn3::ORDER + tap) * 2] = 1.0;
    }
    coefficients
}

/// A fake deep filter of `DeepFilterNet3`: it checks that it is given the encoder's `emb` and
/// `c0`, in that order, and gives the coefficients that pick `tap` ([`picking`]), or zeros.
fn fake_filter(tap: Option<usize>) -> impl Fn(Vec<Input>) -> Ran {
    move |inputs: Vec<Input>| {
        let (places, count) = places_of(&inputs);
        assert_eq!(places, [4.0, 5.0]);
        let coefficients = tap.map_or_else(
            || vec![0.0; count * dfn3::DF_BINS * dfn3::ORDER * 2],
            |tap| picking(count, tap),
        );
        Ok(vec![output(
            "coefs",
            &[1, count as i64, 96, 10],
            coefficients,
        )])
    }
}

/// A fake model that gives back what it is given, as one output called `name`.
fn identity(name: &str) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| {
        let (shape, data) = floats_of(&inputs[0]);
        let shape: Vec<i64> = shape.iter().map(|&size| size as i64).collect();
        Ok(vec![output(name, &shape, data.to_vec())])
    }
}

#[test]
fn pieces_that_overlap_by_half_cover_a_sound_from_before_it_and_are_joined_by_their_weights() {
    let pieces = Pieces {
        length: 8,
        step: 4,
        before: 2,
    };
    assert_eq!(pieces.starts(0), [] as [isize; 0]);
    assert_eq!(pieces.starts(1), [-2]);
    assert_eq!(pieces.starts(10), [-2, 2, 6]);
    let sound: Vec<f32> = (1..=10).map(|value| value as f32).collect();
    assert_eq!(
        piece_of(&sound, -2, 8),
        [0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
    );
    assert_eq!(
        piece_of(&sound, 6, 8),
        [7.0, 8.0, 9.0, 10.0, 0.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(piece_of(&sound, 12, 8), [0.0; 8]);
    assert_eq!(piece_of(&sound, -9, 8), [0.0; 8]);
    let mut each = |start: isize| -> Result<Vec<Vec<f32>>, InferError> {
        Ok(vec![piece_of(&sound, start, 8), vec![1.0; 8]])
    };
    let mut told = Vec::new();
    let made = joined(
        sound.len(),
        pieces,
        2,
        &Cancel::new(),
        &mut |share: f64| told.push(share),
        &mut each,
    )
    .unwrap();
    assert!(largest_difference(&made[0], &sound) < JOINED_BACK);
    assert!(largest_difference(&made[1], &[1.0; 10]) < JOINED_BACK);
    assert_eq!(told.len(), 3);
    assert_eq!(told.last(), Some(&1.0));
}

#[test]
fn the_weights_of_a_piece_are_hanns_window_over_it_nought_at_its_two_ends() {
    assert!(largest_difference(&weights(5), &[0.0, 0.5, 1.0, 0.5, 0.0]) < SHARE);
    assert_eq!(weights(1), [1.0]);
    assert_eq!(weights(0), [] as [f32; 0]);
}

#[test]
fn yamnet_frames_a_sound_as_yamnet_does_one_window_and_one_more_for_each_hop_it_reaches() {
    assert_eq!(yamnet::windows(0), 0);
    assert_eq!(yamnet::windows(1), 1);
    assert_eq!(yamnet::windows(yamnet::WINDOW), 1);
    assert_eq!(yamnet::windows(yamnet::WINDOW + 1), 2);
    assert_eq!(yamnet::windows(yamnet::WINDOW + yamnet::HOP), 2);
    assert_eq!(yamnet::windows(yamnet::WINDOW + yamnet::HOP + 1), 3);
    // An hour of 16 kHz: a window every 0.48 s.
    assert_eq!(yamnet::windows(16_000 * 3_600), 7_499);
    let samples: Vec<f32> = (0..20_000).map(|at| at as f32).collect();
    let second = yamnet::window(&samples, 1);
    assert_eq!(second.len(), yamnet::WINDOW);
    assert_eq!((second[0], second[12_319]), (7_680.0, 19_999.0));
    assert!(second[12_320..].iter().all(|&sample| sample == 0.0));
    assert_eq!(yamnet::window(&samples, 3), vec![0.0; yamnet::WINDOW]);
}

#[test]
fn yamnet_scores_each_window_in_order_by_one_run_of_its_samples() {
    // Each sample holds the thousand that it is in.
    let samples: Vec<f32> = (0..40_000).map(|at| (at / 1_000) as f32).collect();
    let runs = Cell::new(0);
    let fake = |inputs: Vec<Input>| -> Ran {
        runs.set(runs.get() + 1);
        assert_eq!(inputs.len(), 1);
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [yamnet::WINDOW]);
        // The window's first sample as the first class's score, its last as the last class's.
        let mut scores = vec![0.5; yamnet::CLASSES];
        scores[0] = data[0];
        scores[yamnet::CLASSES - 1] = data[yamnet::WINDOW - 1];
        Ok(vec![output("scores", &[1, 521], scores)])
    };
    let scores = yamnet::scores(&samples, &fake, &Cancel::new()).unwrap();
    assert_eq!(runs.get(), 5);
    let ends: Vec<(f32, f32)> = scores
        .iter()
        .map(|row| (row[0], row[yamnet::CLASSES - 1]))
        .collect();
    // The last window reaches past the sound, which is read as silence there.
    assert_eq!(
        ends,
        [
            (0.0, 15.0),
            (7.0, 23.0),
            (15.0, 30.0),
            (23.0, 38.0),
            (30.0, 0.0)
        ]
    );
    assert!(scores.iter().all(|row| row[1..yamnet::CLASSES - 1]
        .iter()
        .all(|&score| score == 0.5)));
}

#[test]
fn the_class_map_names_each_class_at_its_index_whatever_its_quotes_and_line_ends() {
    let csv = "index,mid,display_name\r\n\
               0,/m/09x0r,Speech\r\n\
               1,/m/0ytgt,\"Child speech, kid speaking\"\r\n\
               3,/m/07sr1lc,\"A \"\"shout\"\", loud\"\n";
    assert_eq!(
        yamnet::class_names(csv),
        [
            "Speech",
            "Child speech, kid speaking",
            "",
            "A \"shout\", loud"
        ]
    );
    assert_eq!(yamnet::class_names(""), [] as [String; 0]);
}

#[test]
fn beat_this_cuts_a_spectrogram_into_chunks_that_overlap_by_their_borders_the_last_at_its_end() {
    assert_eq!(beat_this::chunk_starts(0), [] as [isize; 0]);
    assert_eq!(beat_this::chunk_starts(100), [-6]);
    assert_eq!(beat_this::chunk_starts(1_488), [-6]);
    assert_eq!(beat_this::chunk_starts(1_489), [-6, -5]);
    assert_eq!(beat_this::chunk_starts(3_000), [-6, 1_482, 1_506]);
    assert_eq!(beat_this::chunk_starts(4_464), [-6, 1_482, 2_970]);
}

#[test]
fn beat_this_keeps_of_each_frame_the_logits_of_the_first_chunk_that_gives_it_within_its_borders() {
    let (frames, bins) = (3_000, beat_this::BINS);
    // Each frame holds its index in its first bin.
    let mut spect = vec![0.0; frames * bins];
    for frame in 0..frames {
        spect[frame * bins] = frame as f32;
    }
    let chunks = Cell::new(0_u16);
    let fake = |inputs: Vec<Input>| -> Ran {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, beat_this::CHUNK, bins]);
        let chunk = f32::from(chunks.get());
        chunks.set(chunks.get() + 1);
        // The frame read and ten thousand for each chunk before; the downbeats the negation.
        let beat: Vec<f32> = (0..beat_this::CHUNK)
            .map(|at| data[at * bins] + 10_000.0 * chunk)
            .collect();
        let downbeat = beat.iter().map(|logit| -logit).collect();
        // Given in the other order: they are found by their names.
        Ok(vec![
            output("downbeat", &[1, 1_500], downbeat),
            output("beat", &[1, 1_500], beat),
        ])
    };
    let (beat, downbeat) = beat_this::logits(&spect, frames, &fake, &Cancel::new()).unwrap();
    assert_eq!(chunks.get(), 3);
    assert_eq!((beat.len(), downbeat.len()), (frames, frames));
    for frame in 0..frames {
        // The first chunk keeps 0..1488 and the second 1488..2976; the third, from 1506,
        // overlaps the second and gives only what lies after it.
        let chunk = match frame {
            0..1_488 => 0.0,
            1_488..2_976 => 1.0,
            _ => 2.0,
        };
        assert_eq!(
            beat[frame],
            frame as f32 + 10_000.0 * chunk,
            "the beat of frame {frame}"
        );
        assert_eq!(downbeat[frame], -beat[frame]);
    }
}

#[test]
fn the_chunk_of_a_short_piece_is_its_spectrogram_between_silences_as_long_as_the_model_takes() {
    let (frames, bins) = (100, beat_this::BINS);
    // Every bin of frame f holds f + 1.
    let spect: Vec<f32> = (0..frames * bins)
        .map(|at| (at / bins + 1) as f32)
        .collect();
    let fake = |inputs: Vec<Input>| -> Ran {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, beat_this::CHUNK, bins]);
        for at in 0..beat_this::CHUNK {
            let held = if (6..106).contains(&at) {
                (at - 5) as f32
            } else {
                0.0
            };
            assert!(
                data[at * bins..(at + 1) * bins]
                    .iter()
                    .all(|&value| value == held),
                "frame {at} of the chunk"
            );
        }
        Ok(vec![
            output("beat", &[1, 1_500], vec![1.0; 1_500]),
            output("downbeat", &[1, 1_500], vec![-1.0; 1_500]),
        ])
    };
    let logits = beat_this::logits(&spect, frames, &fake, &Cancel::new()).unwrap();
    assert_eq!(logits, (vec![1.0; frames], vec![-1.0; frames]));
}

#[test]
fn a_beat_is_a_frame_above_nought_that_is_the_largest_of_the_seven_about_it() {
    let mut beat = vec![-5.0_f32; 100];
    beat[10] = 5.0;
    // Within three frames of a larger one: not a peak.
    beat[13] = 3.0;
    // Four frames on: a peak of its own.
    beat[17] = 2.0;
    // The largest about it, but not above nought.
    beat[30] = -0.5;
    // Two alike side by side: one beat between them. Three alike: the first two made one, the
    // third one of its own, as `deduplicate_peaks` makes them.
    beat[40] = 4.0;
    beat[41] = 4.0;
    beat[60..63].fill(4.0);
    let (beats, downbeats) = beat_this::peaks(&beat, &[-1.0; 100]);
    assert_eq!(beats, [0.2, 0.34, 0.81, 1.21, 1.24]);
    assert_eq!(downbeats, [] as [usize; 0]);
}

#[test]
fn each_downbeat_is_moved_to_the_beat_nearest_it_and_two_on_one_beat_count_once() {
    let mut beat = vec![-5.0_f32; 200];
    for frame in [10, 20, 50, 100] {
        beat[frame] = 3.0;
    }
    let mut downbeat = vec![-5.0_f32; 200];
    // Near the first beat; between the first two, nearer the first; near the third; between the
    // third and the fourth, as near each (the first is taken); past the last.
    for frame in [12, 15, 45, 75, 190] {
        downbeat[frame] = 2.0;
    }
    let (beats, downbeats) = beat_this::peaks(&beat, &downbeat);
    assert_eq!(beats, [0.2, 0.4, 1.0, 2.0]);
    assert_eq!(downbeats, [0, 2, 3]);
    // No beats, no downbeats.
    let (beats, downbeats) = beat_this::peaks(&[-1.0; 200], &downbeat);
    assert_eq!(beats, [] as [f64; 0]);
    assert_eq!(downbeats, [] as [usize; 0]);
}

#[test]
fn the_erb_bands_of_deepfilternet3_are_those_that_libdf_makes_of_960_samples_at_48_khz() {
    let widths = dfn3::erb_widths();
    assert_eq!(
        widths,
        [
            2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 5, 5, 7, 7, 8, 10, 12, 13, 15, 18, 20, 24, 28,
            31, 37, 42, 50, 56, 67
        ]
    );
    assert_eq!(widths.iter().sum::<usize>(), dfn3::BINS);
}

#[test]
fn the_limit_of_the_attenuation_is_the_share_of_the_noisy_sound_mixed_back_in() {
    assert_eq!(dfn3::limit_of(dfn3::NO_LIMIT_DB), None);
    assert_eq!(dfn3::limit_of(-120.0), None);
    assert_eq!(dfn3::limit_of(f32::NAN), None);
    assert_eq!(dfn3::limit_of(0.0), Some(1.0));
    assert_eq!(dfn3::limit_of(0.005), Some(1.0));
    let twenty = dfn3::limit_of(20.0).unwrap_or(0.0);
    assert!((twenty - 0.1).abs() < SHARE, "20 dB: {twenty}");
    let six = dfn3::limit_of(-6.0).unwrap_or(0.0);
    assert!((six - 0.501_187).abs() < SHARE, "6 dB: {six}");
}

#[test]
fn the_features_of_a_silent_frame_are_those_of_libdfs_first_states() {
    let widths = dfn3::erb_widths();
    let silent = vec![vec![Complex32::new(0.0, 0.0); dfn3::BINS]; 2];
    let features = dfn3::features(&silent, &widths);
    assert_eq!(features.real, vec![0.0; 2 * dfn3::DF_BINS]);
    assert_eq!(features.imaginary, vec![0.0; 2 * dfn3::DF_BINS]);
    assert_eq!(features.erb.len(), 2 * dfn3::BANDS);
    // A silent band is at −100 dB. The running means start from −60 dB (the lowest band) to
    // −90 dB (the highest) and move a hundredth of the way to the level at each frame; the
    // feature is the level less its mean, over 40.
    let expected: [(usize, f32); 3] = [
        (0, (-100.0 - (-60.0 * 0.99 - 1.0)) / 40.0),
        (31, (-100.0 - (-90.0 * 0.99 - 1.0)) / 40.0),
        (32, (-100.0 - ((-60.0 * 0.99 - 1.0) * 0.99 - 1.0)) / 40.0),
    ];
    for (at, feature) in expected {
        let made = features.erb[at];
        assert!(
            (made - feature).abs() < SILENT_FEATURE,
            "{at}: {made} against {feature}"
        );
    }
}

#[test]
fn a_low_bin_of_one_magnitude_is_normalised_toward_the_root_of_that_magnitude() {
    let widths = dfn3::erb_widths();
    // Bin 5 of 4i as libDF's analysis scales it: 960 × 4i as the plain transform gives it.
    let mut frame = vec![Complex32::new(0.0, 0.0); dfn3::BINS];
    frame[5] = Complex32::new(0.0, 3_840.0);
    let features = dfn3::features(&vec![frame; 1_000], &widths);
    let last = 999 * dfn3::DF_BINS + 5;
    assert_eq!(features.real[last], 0.0);
    let made = features.imaginary[last];
    assert!((made - 2.0).abs() < UNIT_FEATURE, "{made}");
}

#[test]
fn the_features_are_moved_ahead_by_the_lookahead_with_zeros_after_them() {
    let rows = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    assert_eq!(
        dfn3::ahead(&rows, 2, 2),
        [5.0, 6.0, 7.0, 8.0, 0.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(dfn3::ahead(&rows, 2, 0), rows);
    assert_eq!(dfn3::ahead(&rows, 2, 9), [0.0; 8]);
}

#[test]
fn the_deep_filter_weighs_the_noisy_frames_from_two_before_each_to_two_after_it() {
    let widths = dfn3::erb_widths();
    let count = 6;
    // Bin b of frame f is (f + 1) + b·i.
    let frames: Vec<Vec<Complex32>> = (0..count)
        .map(|frame| {
            (0..dfn3::BINS)
                .map(|bin| Complex32::new(frame as f32 + 1.0, bin as f32))
                .collect()
        })
        .collect();
    let unity = vec![1.0; count * dfn3::BANDS];
    // Tap 2 is the frame itself.
    assert_eq!(
        dfn3::cleaned(&frames, &unity, &picking(count, 2), &widths, None),
        frames
    );
    // Tap 4 is two frames after it, tap 0 two before it: nothing past the block.
    for (tap, by) in [(4, 2), (0, -2)] {
        let made = dfn3::cleaned(&frames, &unity, &picking(count, tap), &widths, None);
        for (frame, bins) in made.iter().enumerate() {
            let source = usize::try_from(frame as isize + by)
                .ok()
                .and_then(|source| frames.get(source));
            for (bin, value) in bins.iter().enumerate() {
                let expected = if bin < dfn3::DF_BINS {
                    source.map_or(Complex32::new(0.0, 0.0), |source| source[bin])
                } else {
                    frames[frame][bin]
                };
                assert_eq!(*value, expected, "tap {tap}, frame {frame}, bin {bin}");
            }
        }
    }
}

#[test]
fn each_bin_above_those_of_the_deep_filter_takes_the_gain_of_its_band() {
    let widths = dfn3::erb_widths();
    let frames = [vec![Complex32::new(1.0, -1.0); dfn3::BINS]];
    let gains: Vec<f32> = (0..dfn3::BANDS).map(|band| band as f32).collect();
    let made = dfn3::cleaned(&frames, &gains, &picking(1, 2), &widths, None);
    let mut first = 0;
    for (band, &width) in widths.iter().enumerate() {
        for (offset, &value) in made[0][first..first + width].iter().enumerate() {
            let bin = first + offset;
            // The low bins are the deep filter's, made of the noisy bins alone.
            let gain = if bin < dfn3::DF_BINS {
                1.0
            } else {
                band as f32
            };
            assert_eq!(
                value,
                Complex32::new(gain, -gain),
                "bin {bin} of band {band}"
            );
        }
        first += width;
    }
}

#[test]
fn deepfilternet3_of_unity_gains_and_the_identity_filter_gives_the_sound_back_not_delayed() {
    // 31 s: two blocks, the second run with the second before it and meeting the first in a
    // fade.
    let samples = noise_and_tones(31 * 48_000, 48_000.0);
    let blocks = RefCell::new(Vec::new());
    let (enc, erb, df) = (fake_encoder(&blocks), fake_gains(1.0), fake_filter(Some(2)));
    let mut told = Vec::new();
    let enhanced = dfn3::enhance(
        &samples,
        dfn3::NO_LIMIT_DB,
        &enc,
        &erb,
        &df,
        &Cancel::new(),
        &mut |share: f64| told.push(share),
    )
    .unwrap();
    assert!(largest_difference(&enhanced, &samples) < DFN3_BACK);
    // 30.1 s and 2 s, a frame every 10 ms and one more.
    assert_eq!(*blocks.borrow(), [3_011, 201]);
    assert_eq!(told, [0.5, 1.0]);
}

#[test]
fn deepfilternet3_mixes_the_noisy_sound_back_in_as_far_as_its_attenuation_is_limited() {
    let samples = noise_and_tones(48_000, 48_000.0);
    let blocks = RefCell::new(Vec::new());
    let (enc, erb, df) = (fake_encoder(&blocks), fake_gains(0.0), fake_filter(None));
    let mut quiet = |_: f64| {};
    let cancel = Cancel::new();
    let limited = dfn3::enhance(&samples, 20.0, &enc, &erb, &df, &cancel, &mut quiet).unwrap();
    let tenth: Vec<f32> = samples.iter().map(|sample| sample * 0.1).collect();
    assert!(largest_difference(&limited, &tenth) < DFN3_BACK);
    let unlimited = dfn3::enhance(
        &samples,
        dfn3::NO_LIMIT_DB,
        &enc,
        &erb,
        &df,
        &cancel,
        &mut quiet,
    )
    .unwrap();
    assert_eq!(unlimited, vec![0.0; samples.len()]);
}

#[test]
fn mdx_net_is_given_the_3072_lowest_bins_but_the_three_lowest_and_gives_back_every_bin() {
    // Each value of the spectra tells its channel, its frame and its bin.
    let spectra: [Vec<Vec<Complex32>>; 2] = std::array::from_fn(|channel| {
        (0..mdx::DIM_T)
            .map(|frame| {
                (0..mdx::BINS)
                    .map(|bin| Complex32::new(bin as f32 + 1.0, (channel * 1_000 + frame) as f32))
                    .collect()
            })
            .collect()
    });
    let input = mdx::model_input(&spectra);
    let (shape, data) = floats_of(&input);
    assert_eq!(shape, [1, 4, mdx::DIM_F, mdx::DIM_T]);
    let place =
        |part: usize, bin: usize, frame: usize| (part * mdx::DIM_F + bin) * mdx::DIM_T + frame;
    for (channel, frames) in spectra.iter().enumerate() {
        let (real, imaginary) = (2 * channel, 2 * channel + 1);
        for frame in [0, 100, mdx::DIM_T - 1] {
            for bin in 0..mdx::LOW_BINS {
                let given = (
                    data[place(real, bin, frame)],
                    data[place(imaginary, bin, frame)],
                );
                assert_eq!(given, (0.0, 0.0));
            }
            for bin in [mdx::LOW_BINS, 1_000, mdx::DIM_F - 1] {
                let given = (
                    data[place(real, bin, frame)],
                    data[place(imaginary, bin, frame)],
                );
                let value = frames[frame][bin];
                assert_eq!(given, (value.re, value.im));
            }
        }
    }
    // What the model gives back is a spectrum of every bin of a frame, nought where it gives
    // nothing.
    for (channel, frames) in spectra.iter().enumerate() {
        let back = mdx::spectrum_of(data, channel);
        assert_eq!(back.len(), mdx::DIM_T);
        for (frame, bins) in back.iter().enumerate() {
            assert_eq!(bins.len(), mdx::BINS);
            for (bin, value) in bins.iter().enumerate() {
                let given = if (mdx::LOW_BINS..mdx::DIM_F).contains(&bin) {
                    frames[frame][bin]
                } else {
                    Complex32::new(0.0, 0.0)
                };
                assert_eq!(*value, given, "channel {channel}, frame {frame}, bin {bin}");
            }
        }
    }
}

#[test]
fn mdx_net_of_an_identity_gives_back_what_lies_below_its_bins_by_segments_overlapping_by_half() {
    let length = 270_000;
    // Tones below the 3072 bins that the model is given, and one above them.
    let below = tones(
        length,
        44_100.0,
        &[(440.0, 0.3), (1_000.0, 0.2), (3_000.0, 0.1)],
    );
    let above = tones(length, 44_100.0, &[(20_000.0, 0.1)]);
    let left: Vec<f32> = below
        .iter()
        .zip(&above)
        .map(|(low, high)| low + high)
        .collect();
    // A shorter right channel, read as silence past its end.
    let right = tones(length - 1_000, 44_100.0, &[(660.0, 0.25), (5_000.0, 0.1)]);
    let runs = Cell::new(0);
    let fake = |inputs: Vec<Input>| -> Ran {
        runs.set(runs.get() + 1);
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 4, mdx::DIM_F, mdx::DIM_T]);
        for part in 0..4 {
            for bin in 0..mdx::LOW_BINS {
                let row = (part * mdx::DIM_F + bin) * mdx::DIM_T;
                assert!(data[row..row + mdx::DIM_T]
                    .iter()
                    .all(|&value| value == 0.0));
            }
        }
        Ok(vec![output("output", &[1, 4, 3_072, 256], data.to_vec())])
    };
    let mut told = Vec::new();
    let mut tell = |share: f64| told.push(share);
    let (vocals_left, vocals_right) =
        mdx::vocals(&left, &right, &fake, &Cancel::new(), &mut tell).unwrap();
    // From half a frame before the sound, a segment every half segment: three of them.
    assert_eq!(runs.get(), 3);
    assert_eq!(told.last(), Some(&1.0));
    let compensated = |sound: &[f32]| -> Vec<f32> {
        let mut made: Vec<f32> = sound
            .iter()
            .map(|sample| sample * mdx::COMPENSATE)
            .collect();
        made.resize(length, 0.0);
        made
    };
    assert!(largest_difference(&vocals_left, &compensated(&below)) < MDX_BACK);
    assert!(largest_difference(&vocals_right, &compensated(&right)) < MDX_BACK);
}

#[test]
fn spleeter_is_given_the_magnitudes_of_the_1024_lowest_bins_of_each_frame_of_each_channel() {
    let spectra = [
        vec![vec![Complex32::new(3.0, 4.0); spleeter::BINS]; 3],
        vec![vec![Complex32::new(0.0, -2.0); spleeter::BINS]; 1],
    ];
    let given = spleeter::magnitudes(&spectra);
    let (row, right) = (spleeter::GIVEN, spleeter::SEGMENT * spleeter::GIVEN);
    assert_eq!(given.len(), 2 * right);
    assert!(given[..3 * row]
        .iter()
        .all(|&value| (value - 5.0).abs() < SHARE));
    assert!(given[3 * row..right].iter().all(|&value| value == 0.0));
    assert!(given[right..right + row].iter().all(|&value| value == 2.0));
    assert!(given[right + row..].iter().all(|&value| value == 0.0));
}

#[test]
fn the_masks_of_four_estimates_add_up_to_one_and_share_out_what_none_of_them_holds_evenly() {
    let estimates = [
        vec![3.0, 0.0, 1.0],
        vec![4.0, 0.0, 0.0],
        vec![0.0, 0.0, 0.0],
        vec![0.0, 0.0, 0.0],
    ];
    let masks = spleeter::masks(&estimates);
    assert_eq!(masks.len(), 4);
    for value in 0..3 {
        let sum: f32 = masks.iter().map(|mask| mask[value]).sum();
        assert!((sum - 1.0).abs() < SHARE, "{value}: {sum}");
    }
    let near = |mask: usize, value: usize, share: f32| (masks[mask][value] - share).abs() < SHARE;
    // The shares of the squares: 9 and 16 of 25.
    assert!(near(0, 0, 0.36) && near(1, 0, 0.64));
    // Where none holds anything, a quarter each.
    assert!((0..4).all(|mask| near(mask, 1, 0.25)));
    // Where one alone holds something, all of it.
    assert!(near(0, 2, 1.0) && near(1, 2, 0.0));
}

#[test]
fn a_mask_reaches_the_bins_above_those_given_as_the_mean_of_its_frame() {
    let frames = vec![vec![Complex32::new(1.0, 2.0); spleeter::BINS]; 2];
    let row = spleeter::GIVEN;
    let mut mask = vec![0.5; 2 * spleeter::SEGMENT * row];
    // The left's first frame: one over its lowest quarter, nought above it; the right's frames,
    // three quarters.
    mask[..row / 4].fill(1.0);
    mask[row / 4..row].fill(0.0);
    mask[spleeter::SEGMENT * row..].fill(0.75);
    let left = spleeter::masked(&frames, &mask, 0);
    let right = spleeter::masked(&frames, &mask, 1);
    let times = |share: f32| Complex32::new(share, 2.0 * share);
    assert_eq!((left[0][10], left[0][300]), (times(1.0), times(0.0)));
    assert_eq!(
        (left[0][row], left[0][spleeter::BINS - 1]),
        (times(0.25), times(0.25))
    );
    assert_eq!((left[1][10], left[1][2_000]), (times(0.5), times(0.5)));
    assert_eq!((right[0][5], right[1][1_500]), (times(0.75), times(0.75)));
}

#[test]
fn spleeter_of_four_identity_estimates_makes_four_quarters_of_the_mixture_that_add_up_to_it() {
    let length = 400_000;
    let left = noise_and_tones(length, 44_100.0);
    let right: Vec<f32> = left.iter().rev().copied().collect();
    let runs = Cell::new(0);
    let echo = identity("y");
    let fake = |inputs: Vec<Input>| -> Ran {
        runs.set(runs.get() + 1);
        assert_eq!(
            floats_of(&inputs[0]).0,
            [2, 1, spleeter::SEGMENT, spleeter::GIVEN]
        );
        echo(inputs)
    };
    let mut told = Vec::new();
    let stems = spleeter::separate(
        &left,
        &right,
        [&fake, &fake, &fake, &fake],
        &Cancel::new(),
        &mut |share: f64| told.push(share),
    )
    .unwrap();
    // Two pieces from a frame before the sound, overlapping by half; four runs each.
    assert_eq!(runs.get(), 8);
    assert_eq!(told, [0.5, 1.0]);
    let quarter = |sound: &[f32]| -> Vec<f32> { sound.iter().map(|sample| sample / 4.0).collect() };
    for (stem_left, stem_right) in &stems {
        assert!(largest_difference(stem_left, &quarter(&left)) < STEMS_BACK);
        assert!(largest_difference(stem_right, &quarter(&right)) < STEMS_BACK);
    }
    let added: Vec<f32> = (0..length)
        .map(|at| stems.iter().map(|(stem, _)| stem[at]).sum::<f32>())
        .collect();
    assert!(largest_difference(&added, &left) < STEMS_BACK);
}

#[test]
fn the_stem_of_the_one_estimate_that_is_not_silent_takes_the_whole_mixture() {
    let length = 300_000;
    let left = noise_and_tones(length, 44_100.0);
    let right: Vec<f32> = left.iter().map(|sample| -0.5 * sample).collect();
    let echo = identity("y");
    let silent = |_: Vec<Input>| -> Ran {
        Ok(vec![output(
            "y",
            &[2, 1, 512, 1_024],
            vec![0.0; 2 * spleeter::SEGMENT * spleeter::GIVEN],
        )])
    };
    let stems = spleeter::separate(
        &left,
        &right,
        [&silent, &silent, &echo, &silent],
        &Cancel::new(),
        &mut |_: f64| {},
    )
    .unwrap();
    // The bass's estimate alone is not silent: its mask is one wherever the mixture sounds, and
    // the others' are nought.
    assert!(largest_difference(&stems[2].0, &left) < STEMS_BACK);
    assert!(largest_difference(&stems[2].1, &right) < STEMS_BACK);
    for stem in [0, 1, 3] {
        assert!(stems[stem]
            .0
            .iter()
            .chain(&stems[stem].1)
            .all(|sample| sample.abs() < STEMS_BACK));
    }
}

#[test]
fn a_sound_of_no_samples_runs_no_model_of_sound_and_gives_sounds_of_none() {
    let refuse = |_: Vec<Input>| -> Ran { panic!("a model was run on no sound") };
    let never: Run<'_> = &refuse;
    let cancel = Cancel::new();
    let mut quiet = |_: f64| {};
    assert_eq!(yamnet::scores(&[], never, &cancel), Ok(Vec::new()));
    assert_eq!(
        beat_this::logits(&[], 0, never, &cancel),
        Ok((Vec::new(), Vec::new()))
    );
    assert_eq!(
        dfn3::enhance(&[], 100.0, never, never, never, &cancel, &mut quiet),
        Ok(Vec::new())
    );
    assert_eq!(
        mdx::vocals(&[], &[], never, &cancel, &mut quiet),
        Ok((Vec::new(), Vec::new()))
    );
    let none: [(Vec<f32>, Vec<f32>); 4] = std::array::from_fn(|_| (Vec::new(), Vec::new()));
    assert_eq!(
        spleeter::separate(&[], &[], [never; 4], &cancel, &mut quiet),
        Ok(none)
    );
}

#[test]
fn a_job_cancelled_before_it_starts_runs_no_model_of_sound() {
    let cancel = Cancel::new();
    cancel.cancel();
    let refuse = |_: Vec<Input>| -> Ran { panic!("a model was run after its job was cancelled") };
    let never: Run<'_> = &refuse;
    let sound = vec![0.25_f32; 100_000];
    let mut quiet = |_: f64| {};
    assert!(matches!(
        yamnet::scores(&sound, never, &cancel),
        Err(InferError::Cancelled)
    ));
    let spect = vec![0.0; 2_000 * beat_this::BINS];
    assert!(matches!(
        beat_this::logits(&spect, 2_000, never, &cancel),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        dfn3::enhance(&sound, 100.0, never, never, never, &cancel, &mut quiet),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        mdx::vocals(&sound, &sound, never, &cancel, &mut quiet),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        spleeter::separate(&sound, &sound, [never; 4], &cancel, &mut quiet),
        Err(InferError::Cancelled)
    ));
}

#[test]
fn a_job_cancelled_while_a_model_of_sound_runs_ends_before_the_next_run() {
    let sound = vec![0.25_f32; 600_000];
    let mut quiet = |_: f64| {};

    let (cancel, runs) = (Cancel::new(), Cell::new(0));
    let fake = cancelling(
        &cancel,
        &runs,
        vec![output("scores", &[1, 521], vec![0.0; 521])],
    );
    let scored = yamnet::scores(&sound, &fake, &cancel);
    assert!(matches!(scored, Err(InferError::Cancelled)));
    assert_eq!(runs.get(), 1);

    let (cancel, runs) = (Cancel::new(), Cell::new(0));
    let logits = vec![
        output("beat", &[1, 1_500], vec![0.0; 1_500]),
        output("downbeat", &[1, 1_500], vec![0.0; 1_500]),
    ];
    let fake = cancelling(&cancel, &runs, logits);
    let spect = vec![0.0; 3_000 * beat_this::BINS];
    let found = beat_this::logits(&spect, 3_000, &fake, &cancel);
    assert!(matches!(found, Err(InferError::Cancelled)));
    assert_eq!(runs.get(), 1);

    // The encoder's run cancels the job: neither decoder runs.
    let (cancel, runs) = (Cancel::new(), Cell::new(0));
    let encoded = ENCODED
        .iter()
        .map(|name| output(name, &[1, 1, 1, 1], vec![0.0]))
        .collect();
    let enc = cancelling(&cancel, &runs, encoded);
    let refuse = |_: Vec<Input>| -> Ran { panic!("a decoder ran after its job was cancelled") };
    let enhanced = dfn3::enhance(&sound, 100.0, &enc, &refuse, &refuse, &cancel, &mut quiet);
    assert!(matches!(enhanced, Err(InferError::Cancelled)));
    assert_eq!(runs.get(), 1);

    let (cancel, runs) = (Cancel::new(), Cell::new(0));
    let vocals = vec![output(
        "output",
        &[1, 4, 3_072, 256],
        vec![0.0; 4 * mdx::DIM_F * mdx::DIM_T],
    )];
    let fake = cancelling(&cancel, &runs, vocals);
    let made = mdx::vocals(&sound, &sound, &fake, &cancel, &mut quiet);
    assert!(matches!(made, Err(InferError::Cancelled)));
    assert_eq!(runs.get(), 1);

    // The vocals' run cancels the job: the other three stems are not run.
    let (cancel, runs) = (Cancel::new(), Cell::new(0));
    let stem = vec![output(
        "y",
        &[2, 1, 512, 1_024],
        vec![0.0; 2 * spleeter::SEGMENT * spleeter::GIVEN],
    )];
    let fake = cancelling(&cancel, &runs, stem);
    let stems = spleeter::separate(
        &sound,
        &sound,
        [&fake, &fake, &fake, &fake],
        &cancel,
        &mut quiet,
    );
    assert!(matches!(stems, Err(InferError::Cancelled)));
    assert_eq!(runs.get(), 1);
}

#[test]
fn what_a_run_of_a_model_of_sound_fails_with_reaches_its_caller_as_it_is() {
    let sound = vec![0.25_f32; 50_000];
    let spect = vec![0.0; 100 * beat_this::BINS];
    let mut quiet = |_: f64| {};
    for error in [
        InferError::Cancelled,
        InferError::Missing("deepfilternet3".to_owned()),
    ] {
        let fake = |_: Vec<Input>| -> Ran { Err(error.clone()) };
        let failing: Run<'_> = &fake;
        let cancel = Cancel::new();
        let failed = Some(error.clone());
        assert_eq!(yamnet::scores(&sound, failing, &cancel).err(), failed);
        assert_eq!(
            beat_this::logits(&spect, 100, failing, &cancel).err(),
            failed
        );
        let enhanced = dfn3::enhance(
            &sound, 100.0, failing, failing, failing, &cancel, &mut quiet,
        );
        assert_eq!(enhanced.err(), failed);
        let vocals = mdx::vocals(&sound, &sound, failing, &cancel, &mut quiet);
        assert_eq!(vocals.err(), failed);
        let stems = spleeter::separate(&sound, &sound, [failing; 4], &cancel, &mut quiet);
        assert_eq!(stems.err(), failed);
    }
}

#[test]
fn outputs_that_are_not_of_the_sizes_of_the_models_contracts_are_a_failed_run() {
    let sound = vec![0.25_f32; 50_000];
    let mut quiet = |_: f64| {};
    let cancel = Cancel::new();
    let wrong = |_: Vec<Input>| -> Ran { Ok(vec![output("y", &[3], vec![0.0; 3])]) };
    let short: Run<'_> = &wrong;
    assert!(matches!(
        yamnet::scores(&sound, short, &cancel),
        Err(InferError::Run(_))
    ));
    let spect = vec![0.0; 100 * beat_this::BINS];
    assert!(matches!(
        beat_this::logits(&spect, 100, short, &cancel),
        Err(InferError::Run(_))
    ));
    // A spectrogram of fewer values than its frames hold: no chunk is run.
    let refuse = |_: Vec<Input>| -> Ran { panic!("a chunk of too few values was run") };
    assert!(matches!(
        beat_this::logits(&spect, 101, &refuse, &cancel),
        Err(InferError::Run(_))
    ));
    let blocks = RefCell::new(Vec::new());
    let (enc, erb, df) = (fake_encoder(&blocks), fake_gains(1.0), fake_filter(Some(2)));
    // Gains of the wrong size; an encoder that gives none of what the decoders take.
    let enhanced = dfn3::enhance(&sound, 100.0, &enc, short, &df, &cancel, &mut quiet);
    assert!(matches!(enhanced, Err(InferError::Run(_))));
    let enhanced = dfn3::enhance(&sound, 100.0, short, &erb, &df, &cancel, &mut quiet);
    assert!(matches!(enhanced, Err(InferError::Run(_))));
    let vocals = mdx::vocals(&sound, &sound, short, &cancel, &mut quiet);
    assert!(matches!(vocals, Err(InferError::Run(_))));
    let stems = spleeter::separate(&sound, &sound, [short; 4], &cancel, &mut quiet);
    assert!(matches!(stems, Err(InferError::Run(_))));
}
