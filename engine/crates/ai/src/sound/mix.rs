//! The mix of a clip's stems (video spec §15.1): what the mixer hears of a clip whose sound is
//! processed by models, made of its original sound and of the stems that a job made of it, and
//! the gain of the Dialogue Leveler after that. Pure sample maths: nothing here allocates, so
//! that the reader of the stems (the server's `play/mix/stems.rs`) runs it on each run that it
//! reads.
//!
//! The stems of each process, in their order (§15.1): Voice Isolation's voice `v`; the Dialogue
//! Separator's dialogue `d` and its dry version `dry`; the Music Remixer's vocals, drums and bass
//! `s0`, `s1`, `s2`, the other being the original `o` less them. Each mix is a sum of parts that
//! make the original whole, so that its settings at rest give the original back:
//!
//! - Voice Isolation of amount `a` (0 to 1): `v + (1 − a)(o − v)`, the voice alone at 1 and the
//!   original at 0.
//! - Dialogue Separator of gains `g_v`, `g_b` and `g_a`: `dry·g_v + (o − d)·g_b + (d − dry)·g_a`,
//!   the dry voice, the background (all that is not the dialogue) and the ambience (what the room
//!   adds to the voice). The spec writes its first part `d·g_v`, which at 0 dB would give the
//!   original and the ambience once more; the voice is the dry one.
//! - Music Remixer of gains `g_0` to `g_3`: `Σ g_i s_i + g_3 (o − Σ s_i)`.
//!
//! A sample is mixed alone, so that the runs may interleave any number of channels, the stems
//! interleaving them as the original does.

/// How a clip's stems are mixed (§15.1): each gain a factor (a stem that is muted or off is 0),
/// the amount a share.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mix {
    /// Voice Isolation: how much the voice is taken alone, from 0 (the original) to 1 (the
    /// voice).
    Isolation {
        /// The share of the voice alone.
        amount: f32,
    },
    /// Dialogue Separator: the gains of the dry voice, of the background and of the ambience.
    Separator {
        /// The gain of the dry voice.
        voice: f32,
        /// The gain of all that is not the dialogue.
        background: f32,
        /// The gain of what the room adds to the voice.
        ambience: f32,
    },
    /// Music Remixer: the gains of the vocals, the drums, the bass and the other.
    Remixer {
        /// The gains, in that order.
        gains: [f32; 4],
    },
    /// No stems: the original as it is.
    #[default]
    None,
}

impl Mix {
    /// How many stems it mixes: what its process makes (1, 2 or 3; none for [`Mix::None`]).
    #[must_use]
    pub fn stems(&self) -> usize {
        match self {
            Mix::Isolation { .. } => 1,
            Mix::Separator { .. } => 2,
            Mix::Remixer { .. } => 3,
            Mix::None => 0,
        }
    }

    /// `out` made of `original` and its `stems`, a slice of each in the order of its process,
    /// each as long as `original`. `out` is the original where fewer stems are given than it
    /// mixes, and beyond the end of the shortest stem; nothing is written of `out` beyond the
    /// end of `original`.
    pub fn mix(&self, original: &[f32], stems: &[&[f32]], out: &mut [f32]) {
        let length = out.len().min(original.len());
        let (out, original) = (&mut out[..length], &original[..length]);
        out.copy_from_slice(original);
        match (*self, stems) {
            (Mix::Isolation { amount }, [voices, ..]) => {
                let kept = 1.0 - amount;
                for ((out, &heard), &alone) in out.iter_mut().zip(original).zip(voices.iter()) {
                    *out = alone + kept * (heard - alone);
                }
            }
            (
                Mix::Separator {
                    voice,
                    background,
                    ambience,
                },
                [dialogue, clean, ..],
            ) => {
                let samples = out.iter_mut().zip(original).zip(dialogue.iter());
                for (((out, &heard), &said), &dry) in samples.zip(clean.iter()) {
                    *out = dry * voice + (heard - said) * background + (said - dry) * ambience;
                }
            }
            (Mix::Remixer { gains }, [first, second, third, ..]) => {
                let samples = out.iter_mut().zip(original).zip(first.iter());
                let samples = samples.zip(second.iter()).zip(third.iter());
                for ((((out, &heard), &vocal), &drum), &low) in samples {
                    let stems = vocal + drum + low;
                    *out = gains[0] * vocal
                        + gains[1] * drum
                        + gains[2] * low
                        + gains[3] * (heard - stems);
                }
            }
            _ => {}
        }
    }
}

/// The blocks of an envelope of the Dialogue Leveler a second: one each 100 ms (§6.3,
/// `leveler`).
pub const BLOCKS_A_SECOND: i64 = 10;

/// Where a run of samples lies against an envelope of blocks of 100 ms
/// ([`apply_gain_envelope`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Along {
    /// How many channels the run interleaves: 1 or more.
    pub channels: usize,
    /// Its first frame, counted at the rate of the run from the start of the media.
    pub first: i64,
    /// The block of the media that the first gain of the envelope is of: block `b` lasts from
    /// `b` × 100 ms to `b + 1` × 100 ms of the media.
    pub block: i64,
}

/// The factor of a gain in decibels; 1 for one that is not a number.
fn factor(db: f32) -> f32 {
    if db.is_finite() {
        10.0_f32.powf(db / 20.0)
    } else {
        1.0
    }
}

/// The Dialogue Leveler's envelope applied to `out` (§15.1, §15.4): `out` at `rate` samples a
/// second, where `along` says, and `envelope_db` the gains in dB of the blocks that follow one
/// another from block `along.block`. A frame takes the gain of the centres of the two blocks
/// about it, interpolated on a line as factors, so that no step of a block is heard; a frame
/// before the first centre or after the last takes the gain of the nearest. Nothing is done
/// without a gain or a rate.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "places of samples in blocks, far below what a float holds exactly, and a place \
              within the envelope, which is not negative where it is cut to an index"
)]
pub fn apply_gain_envelope(out: &mut [f32], envelope_db: &[f32], rate: u32, along: Along) {
    let (Some(&first), Some(&last)) = (envelope_db.first(), envelope_db.last()) else {
        return;
    };
    if rate == 0 {
        return;
    }
    let (first, last) = (factor(first), factor(last));
    let end = (envelope_db.len() - 1) as f64;
    let blocks = BLOCKS_A_SECOND as f64 / f64::from(rate);
    // The two gains about the frame last met, by the index of the first: a block is converted
    // once, not at each of its frames.
    let mut about: Option<(usize, f32, f32)> = None;
    for (n, frame) in out.chunks_mut(along.channels.max(1)).enumerate() {
        // The place of the frame in blocks from the start of the first, less half a block: the
        // centre of the first block is at 0, of the last at `end`.
        let place = (along.first + n as i64) as f64 * blocks - along.block as f64 - 0.5;
        let gain = if place <= 0.0 {
            first
        } else if place >= end {
            last
        } else {
            let at = place.floor() as usize;
            let (low, high) = match about {
                Some((was, low, high)) if was == at => (low, high),
                _ => {
                    let pair = (factor(envelope_db[at]), factor(envelope_db[at + 1]));
                    about = Some((at, pair.0, pair.1));
                    pair
                }
            };
            let share = (place - at as f64) as f32;
            low + (high - low) * share
        };
        for sample in frame {
            *sample *= gain;
        }
    }
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests, guessed until they are run:
    //!
    //! | bound | what |
    //! |---|---|
    //! | `1e-6` | a mix that gives the original back is within this of it, sample by sample (a few roundings of `f32`) |
    //! | `1e-5` | a gain of the envelope is within this of the factor it should be |

    use super::*;

    /// How near a mix that gives the original back is to it.
    const SAME: f32 = 1e-6;

    /// How near a gain of the envelope is to the factor it should be.
    const GAIN: f32 = 1e-5;

    /// A run of `length` samples that is not silent, with a sign that changes.
    #[allow(clippy::cast_precision_loss, reason = "the samples of a test")]
    fn run(length: usize, seed: f32) -> Vec<f32> {
        (0..length)
            .map(|n| ((n as f32 + seed) * 0.37).sin() * 0.5)
            .collect()
    }

    /// The largest difference of two runs, sample by sample.
    fn farthest(a: &[f32], b: &[f32]) -> f32 {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn the_remixer_at_0_db_gives_the_original_whatever_its_stems_are() {
        let original = run(512, 0.0);
        let (vocals, drums, bass) = (run(512, 1.0), run(512, 2.0), run(512, 3.0));
        let mut out = vec![0.0; 512];
        Mix::Remixer { gains: [1.0; 4] }.mix(&original, &[&vocals, &drums, &bass], &mut out);
        assert!(farthest(&out, &original) < SAME);
    }

    #[test]
    fn the_separator_at_0_db_gives_the_original_whatever_its_stems_are() {
        let original = run(480, 0.5);
        let (dialogue, dry) = (run(480, 4.0), run(480, 5.0));
        let mut out = vec![0.0; 480];
        let separator = Mix::Separator {
            voice: 1.0,
            background: 1.0,
            ambience: 1.0,
        };
        separator.mix(&original, &[&dialogue, &dry], &mut out);
        assert!(farthest(&out, &original) < SAME);
    }

    #[test]
    fn isolation_at_100_gives_the_voice_and_at_0_the_original() {
        let original = run(300, 0.0);
        let voice = run(300, 7.0);
        let mut out = vec![0.0; 300];
        Mix::Isolation { amount: 1.0 }.mix(&original, &[&voice], &mut out);
        assert!(farthest(&out, &voice) < SAME);
        Mix::Isolation { amount: 0.0 }.mix(&original, &[&voice], &mut out);
        assert!(farthest(&out, &original) < SAME);
        // Halfway, the mean of the two.
        Mix::Isolation { amount: 0.5 }.mix(&original, &[&voice], &mut out);
        let mean: Vec<f32> = original
            .iter()
            .zip(&voice)
            .map(|(o, v)| 0.5 * (o + v))
            .collect();
        assert!(farthest(&out, &mean) < SAME);
    }

    #[test]
    fn a_stem_muted_by_the_remixer_is_taken_out_and_the_others_are_left_as_they_were() {
        let (vocals, drums, bass) = (run(256, 1.0), run(256, 2.0), run(256, 3.0));
        let other = run(256, 9.0);
        let original: Vec<f32> = (0..256)
            .map(|n| vocals[n] + drums[n] + bass[n] + other[n])
            .collect();
        let mut out = vec![0.0; 256];
        Mix::Remixer {
            gains: [0.0, 1.0, 1.0, 1.0],
        }
        .mix(&original, &[&vocals, &drums, &bass], &mut out);
        let without: Vec<f32> = (0..256).map(|n| drums[n] + bass[n] + other[n]).collect();
        assert!(farthest(&out, &without) < SAME);
        // The other alone, twice as loud.
        Mix::Remixer {
            gains: [0.0, 0.0, 0.0, 2.0],
        }
        .mix(&original, &[&vocals, &drums, &bass], &mut out);
        let doubled: Vec<f32> = other.iter().map(|sample| 2.0 * sample).collect();
        assert!(farthest(&out, &doubled) < SAME);
    }

    #[test]
    fn the_separator_gives_the_dry_voice_the_background_and_the_ambience_each_by_its_gain() {
        let (dry, room, background) = (run(200, 1.0), run(200, 2.0), run(200, 3.0));
        let dialogue: Vec<f32> = dry.iter().zip(&room).map(|(d, r)| d + r).collect();
        let original: Vec<f32> = dialogue
            .iter()
            .zip(&background)
            .map(|(d, b)| d + b)
            .collect();
        let mut out = vec![0.0; 200];
        let alone = |voice, background, ambience| Mix::Separator {
            voice,
            background,
            ambience,
        };
        for (mix, wanted) in [
            (alone(1.0, 0.0, 0.0), &dry),
            (alone(0.0, 1.0, 0.0), &background),
            (alone(0.0, 0.0, 1.0), &room),
        ] {
            mix.mix(&original, &[&dialogue, &dry], &mut out);
            assert!(farthest(&out, wanted) < SAME, "{mix:?}");
        }
    }

    #[test]
    fn no_mix_and_a_mix_short_of_stems_give_the_original_as_it_is() {
        let original = run(64, 0.0);
        let voice = run(64, 1.0);
        let mut out = vec![9.0; 64];
        Mix::None.mix(&original, &[&voice], &mut out);
        assert_eq!(out, original);
        let mut out = vec![9.0; 64];
        Mix::Remixer { gains: [0.0; 4] }.mix(&original, &[&voice], &mut out);
        assert_eq!(out, original);
        assert_eq!(Mix::default(), Mix::None);
        assert_eq!(Mix::None.stems(), 0);
        assert_eq!(Mix::Isolation { amount: 1.0 }.stems(), 1);
    }

    #[test]
    fn a_stem_shorter_than_the_original_leaves_the_rest_of_the_original() {
        let original = run(100, 0.0);
        let voice = run(60, 1.0);
        let mut out = vec![0.0; 100];
        Mix::Isolation { amount: 1.0 }.mix(&original, &[&voice], &mut out);
        assert!(farthest(&out[..60], &voice) < SAME);
        assert_eq!(out[60..], original[60..]);
    }

    #[test]
    fn a_steady_envelope_multiplies_every_sample_of_every_channel_by_its_factor() {
        let mut out = vec![0.5; 4800 * 2];
        let along = Along {
            channels: 2,
            first: 0,
            block: 0,
        };
        // 20·log10(2): twice as loud.
        let twice = 20.0 * 2.0_f32.log10();
        apply_gain_envelope(&mut out, &[twice; 3], 48_000, along);
        assert!(out.iter().all(|sample| (sample - 1.0).abs() < GAIN));
    }

    #[test]
    #[allow(clippy::cast_precision_loss, reason = "the frames of a test")]
    fn between_the_centres_of_two_blocks_the_gain_goes_on_a_line_and_holds_beyond_them() {
        // Two blocks of 100 ms at 1 kHz: 100 frames each, centres at frames 50 and 150.
        let mut out = vec![1.0; 200];
        let along = Along {
            channels: 1,
            first: 0,
            block: 0,
        };
        let six = 20.0 * 2.0_f32.log10();
        apply_gain_envelope(&mut out, &[0.0, six], 1_000, along);
        assert!((out[0] - 1.0).abs() < GAIN, "{}", out[0]);
        assert!((out[50] - 1.0).abs() < GAIN, "{}", out[50]);
        assert!((out[100] - 1.5).abs() < GAIN, "{}", out[100]);
        assert!((out[150] - 2.0).abs() < GAIN, "{}", out[150]);
        assert!((out[199] - 2.0).abs() < GAIN, "{}", out[199]);
        // Rising all the way between the centres, a hundredth a frame.
        for (step, pair) in out[50..=150].windows(2).enumerate() {
            assert!(pair[1] > pair[0], "{step}");
            let wanted = 1.0 + (step as f32 + 1.0) / 100.0;
            assert!((pair[1] - wanted).abs() < GAIN, "{step}");
        }
    }

    #[test]
    fn a_run_that_starts_within_a_block_takes_the_gains_of_where_it_lies() {
        // The same two blocks as above, read from frame 100 of the media, of blocks 3 and 4.
        let mut whole = vec![1.0; 200];
        let six = 20.0 * 2.0_f32.log10();
        let from_three = Along {
            channels: 1,
            first: 300,
            block: 3,
        };
        apply_gain_envelope(&mut whole, &[0.0, six], 1_000, from_three);
        let mut part = vec![1.0; 100];
        let later = Along {
            channels: 1,
            first: 400,
            block: 3,
        };
        apply_gain_envelope(&mut part, &[0.0, six], 1_000, later);
        assert!(farthest(&part, &whole[100..]) < GAIN);
    }

    #[test]
    fn no_gain_and_no_rate_leave_the_run_as_it_is_and_a_gain_not_a_number_is_0_db() {
        let mut out = vec![0.25; 96];
        let along = Along {
            channels: 2,
            first: 7,
            block: 0,
        };
        apply_gain_envelope(&mut out, &[], 48_000, along);
        apply_gain_envelope(&mut out, &[6.0], 0, along);
        assert_eq!(out, vec![0.25; 96]);
        apply_gain_envelope(&mut out, &[f32::NAN, f32::INFINITY], 48_000, along);
        assert_eq!(out, vec![0.25; 96]);
    }
}
