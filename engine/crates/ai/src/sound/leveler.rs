//! The envelopes of the Dialogue Leveler (§15.4 of the video AI spec; Reference Manual 20,
//! pp. 3938–3939): the gain in decibels of each block of 100 ms of a media that brings its
//! dialogue toward an even level. The server keeps them as the series `leveler` (§6.3), made by
//! the job `leveler`, and the mixer applies them after the mix of a clip's stems.
//!
//! The server measures the media's sound (its energy after the K filter of BS.1770, in cells of
//! 10 ms, as `columbina_audio::loudness` makes them) and finds its speech (its VAD series); of
//! those, here:
//!
//! 1. The loudness of each block ([`momentary`]): BS.1770's momentary loudness of the 400 ms about
//!    the block's centre, of the cells that the sound has there.
//! 2. The target ([`target`]): the median loudness of the blocks of speech that are louder than
//!    silence ([`SILENCE_LUFS`]).
//! 3. The correction of each such block ([`correction`]): the share of its difference to the
//!    target that the preset corrects ([`Shares::of`]): Allow Wider Dynamics a half either way;
//!    More Lift three quarters upward and a half downward; Lift Soft Whispery all of it upward
//!    and [`WHISPER_DB`] more, a half downward; Optimize Moderate three fifths either way. Reduce
//!    Loud Dialogue lets it cut and Lift Soft Dialogue lets it raise: a switch that is off leaves
//!    that way at 0 dB.
//! 4. A block that is not speech keeps the correction of the speech nearest it within
//!    [`HOLD_BLOCKS`], so that what lies between words is not pumped up and down; further from
//!    speech it asks 0 dB.
//! 5. The corrections smoothed as a leveler smooths its gain, with an attack of [`ATTACK_S`] and a
//!    release of [`RELEASE_S`]: a cut comes in quickly and a lift slowly. The envelope is made
//!    before it is heard, so a cut is looked ahead for too, by the same attack run backward: the
//!    lower of the two, so that a loud word is cut from its start and a lift begins after it.
//! 6. Held to ±[`MOST_DB`].
//! 7. Background Reduction: [`BACKGROUND_DB`] outside speech, opening within the attack ahead of
//!    speech and closing over the release after it.
//! 8. The Output Gain added.
//!
//! Nothing here reads a file or a clock.

use columbina_model::audio::sound_ai::{DialogueLeveler, LevelerPreset};

/// A block of the envelope: 100 ms of media time, in microseconds (the series `leveler`, §6.3).
pub const BLOCK_US: i64 = 100_000;

/// The cells of the measure of a block: 10 ms each, as the loudness of `columbina_audio` makes
/// them.
pub const CELLS_A_BLOCK: usize = 10;

/// The cells of the window of a block's loudness: 400 ms.
const WINDOW_CELLS: usize = 40;

/// The cells of the window before the block's first: 150 ms, so that the window lies about the
/// block's centre.
const WINDOW_BEFORE: usize = 15;

/// BS.1770's offset of the loudness of a mean weighted power, in dB.
const OFFSET: f64 = -0.691;

/// The loudness at or below which a block is silence (BS.1770's absolute gate), in LUFS: it is
/// neither counted in the target nor corrected.
pub const SILENCE_LUFS: f64 = -70.0;

/// The most that a block is corrected, up or down, in dB.
pub const MOST_DB: f64 = 12.0;

/// What Background Reduction lowers what is not speech by, in dB.
pub const BACKGROUND_DB: f64 = -6.0;

/// The attack of the smoothing of the gain, in seconds: how quickly a cut comes in.
pub const ATTACK_S: f64 = 0.1;

/// The release of the smoothing of the gain, in seconds: how slowly a lift comes in.
pub const RELEASE_S: f64 = 0.6;

/// The blocks of a pause that keep the correction of the speech beside them: half a second.
pub const HOLD_BLOCKS: usize = 5;

/// How much more Lift Soft Whispery raises a soft block, in dB, reached once the block is as far
/// as that below the target.
pub const WHISPER_DB: f64 = 3.0;

/// The loudness of a mean weighted power, in LUFS (BS.1770); −∞ of silence.
#[must_use]
pub fn lufs(energy: f64) -> f64 {
    if energy > 0.0 {
        OFFSET + 10.0 * energy.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// How many blocks a sound of `length_us` microseconds has; the last may be shorter than 100 ms.
#[must_use]
pub fn blocks_of(length_us: i64) -> usize {
    let length = u64::try_from(length_us).unwrap_or(0);
    usize::try_from(length.div_ceil(BLOCK_US as u64)).unwrap_or(usize::MAX)
}

/// The mean energy of the window of each of `blocks` blocks of a sound whose energy after the K
/// filter is `cells` (one each 10 ms from the start of the sound): of the cells from 150 ms
/// before the block's start to 250 ms after it, those that the sound has; 0 where it has none
/// there. A cell that is not a number, or is below 0, is silence.
#[must_use]
pub fn windows(cells: &[f64], blocks: usize) -> Vec<f64> {
    let mut sums = Vec::with_capacity(cells.len() + 1);
    let mut total = 0.0;
    sums.push(total);
    for &cell in cells {
        if cell.is_finite() && cell > 0.0 {
            total += cell;
        }
        sums.push(total);
    }
    let count = cells.len();
    (0..blocks)
        .map(|block| {
            let start = block.saturating_mul(CELLS_A_BLOCK);
            let from = start.saturating_sub(WINDOW_BEFORE).min(count);
            let to = start
                .saturating_add(WINDOW_CELLS - WINDOW_BEFORE)
                .min(count);
            if to > from {
                (sums[to] - sums[from]) / (to - from) as f64
            } else {
                0.0
            }
        })
        .collect()
}

/// The momentary loudness of each of `blocks` blocks (see [`windows`]), in LUFS; −∞ of silence.
#[must_use]
pub fn momentary(cells: &[f64], blocks: usize) -> Vec<f64> {
    windows(cells, blocks).into_iter().map(lufs).collect()
}

/// Which of `blocks` blocks are speech: those at least half of which lies in `segments`, each the
/// microseconds `[from, to)` from the start of the sound.
#[must_use]
pub fn speech_blocks(segments: &[[i64; 2]], blocks: usize) -> Vec<bool> {
    let mut covered = vec![0_i64; blocks];
    for &[from, to] in segments {
        if to <= from || to <= 0 {
            continue;
        }
        let first = from.max(0) / BLOCK_US;
        let last = (to - 1) / BLOCK_US;
        for block in first..=last {
            let Some(slot) = usize::try_from(block)
                .ok()
                .and_then(|at| covered.get_mut(at))
            else {
                break;
            };
            let (start, end) = (block * BLOCK_US, (block + 1) * BLOCK_US);
            *slot += to.min(end) - from.max(start);
        }
    }
    covered
        .into_iter()
        .map(|heard| 2 * heard >= BLOCK_US)
        .collect()
}

/// Whether a block of loudness `lufs` is louder than silence.
fn levelled(lufs: f64) -> bool {
    lufs.is_finite() && lufs > SILENCE_LUFS
}

/// The target of a sound whose blocks have the loudness `momentary`, `speech` saying which are
/// speech: the median loudness of those of speech louder than silence (the mean of the two in the
/// middle of an even count); none where there is none.
#[must_use]
pub fn target(momentary: &[f64], speech: &[bool]) -> Option<f64> {
    let mut heard: Vec<f64> = momentary
        .iter()
        .zip(speech)
        .filter(|&(&lufs, &said)| said && levelled(lufs))
        .map(|(&lufs, _)| lufs)
        .collect();
    if heard.is_empty() {
        return None;
    }
    heard.sort_unstable_by(f64::total_cmp);
    let middle = heard.len() / 2;
    if heard.len().is_multiple_of(2) {
        Some(f64::midpoint(heard[middle - 1], heard[middle]))
    } else {
        Some(heard[middle])
    }
}

/// How a preset corrects (§15.4): the share of the difference to the target that it corrects
/// upward and downward, and how much more it raises a soft block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shares {
    /// The share of a block's shortfall that it is raised by.
    pub up: f64,
    /// The share of a block's excess that it is cut by.
    pub down: f64,
    /// What a soft block is raised by beyond its share, in dB.
    pub whisper_db: f64,
}

impl Shares {
    /// The shares of `preset`.
    #[must_use]
    pub fn of(preset: LevelerPreset) -> Shares {
        let (up, down, whisper_db) = match preset {
            LevelerPreset::AllowWiderDynamics => (0.5, 0.5, 0.0),
            LevelerPreset::MoreLift => (0.75, 0.5, 0.0),
            LevelerPreset::LiftSoft => (1.0, 0.5, WHISPER_DB),
            LevelerPreset::OptimizeModerate => (0.6, 0.6, 0.0),
        };
        Shares {
            up,
            down,
            whisper_db,
        }
    }
}

/// The correction of a block of speech of loudness `lufs` toward `target`, as `settings` correct
/// it (see the module, 3), held to ±[`MOST_DB`]. Lift Soft Whispery's more is reached once the
/// block is [`WHISPER_DB`] below the target, on a line before that, so that a block just below the
/// target is not raised above it.
#[must_use]
pub fn correction(lufs: f64, target: f64, settings: &DialogueLeveler) -> f64 {
    let shares = Shares::of(settings.preset);
    let difference = target - lufs;
    let made = if difference > 0.0 {
        if settings.lift_soft {
            let more = shares.whisper_db * (difference / WHISPER_DB).min(1.0);
            shares.up * difference + more
        } else {
            0.0
        }
    } else if settings.reduce_loud {
        shares.down * difference
    } else {
        0.0
    };
    made.clamp(-MOST_DB, MOST_DB)
}

/// What each block asks before it is smoothed (see the module, 4): its correction where it has
/// one; else that of the block nearest it that has one, within [`HOLD_BLOCKS`] (the earlier of
/// two as near); else 0 dB.
fn asked(corrections: &[Option<f64>]) -> Vec<f64> {
    let count = corrections.len();
    let mut before = Vec::with_capacity(count);
    let mut last: Option<(usize, f64)> = None;
    for (at, correction) in corrections.iter().enumerate() {
        if let Some(value) = correction {
            last = Some((at, *value));
        }
        before.push(last);
    }
    let mut after = vec![None; count];
    let mut next: Option<(usize, f64)> = None;
    for (at, correction) in corrections.iter().enumerate().rev() {
        if let Some(value) = correction {
            next = Some((at, *value));
        }
        after[at] = next;
    }
    (0..count)
        .map(|at| {
            if let Some(value) = corrections[at] {
                return value;
            }
            let back = before[at].map(|(was, value)| (at - was, value));
            let ahead = after[at].map(|(is, value)| (is - at, value));
            let near = match (back, ahead) {
                (Some(back), Some(ahead)) if ahead.0 < back.0 => Some(ahead),
                (Some(back), _) => Some(back),
                (None, ahead) => ahead,
            };
            near.filter(|&(distance, _)| distance <= HOLD_BLOCKS)
                .map_or(0.0, |(_, value)| value)
        })
        .collect()
}

/// The share of the way toward what is asked that a gain smoothed with the time `seconds` goes in
/// one block.
fn share_of(seconds: f64) -> f64 {
    1.0 - (-(BLOCK_US as f64 / 1e6) / seconds).exp()
}

/// `values` followed by a gain of one pole a block: `rise` of the way where a value is above the
/// gain so far, `fall` where it is below; the first value as it is.
fn followed(values: impl Iterator<Item = f64>, rise: f64, fall: f64) -> Vec<f64> {
    let mut gain: Option<f64> = None;
    values
        .map(|value| {
            let next = if let Some(now) = gain {
                let share = if value > now { rise } else { fall };
                now + share * (value - now)
            } else {
                value
            };
            gain = Some(next);
            next
        })
        .collect()
}

/// `values` followed backward: from the last to the first, given back in their order.
fn followed_back(values: &[f64], rise: f64, fall: f64) -> Vec<f64> {
    let mut back = followed(values.iter().rev().copied(), rise, fall);
    back.reverse();
    back
}

/// The corrections asked, smoothed (see the module, 5): forward, a cut at the attack and a lift
/// at the release; backward, a cut looked ahead for at the attack; the lower of the two.
fn smoothed_corrections(asked: &[f64]) -> Vec<f64> {
    let (attack, release) = (share_of(ATTACK_S), share_of(RELEASE_S));
    let forward = followed(asked.iter().copied(), release, attack);
    let backward = followed_back(asked, attack, attack);
    forward
        .into_iter()
        .zip(backward)
        .map(|(ahead, behind)| ahead.min(behind))
        .collect()
}

/// The gains of Background Reduction asked, smoothed (see the module, 7): forward, opening at
/// the attack and closing at the release; backward, opening at the attack ahead of speech; the
/// higher of the two.
fn smoothed_background(asked: &[f64]) -> Vec<f64> {
    let (attack, release) = (share_of(ATTACK_S), share_of(RELEASE_S));
    let forward = followed(asked.iter().copied(), attack, release);
    let backward = followed_back(asked, attack, attack);
    forward
        .into_iter()
        .zip(backward)
        .map(|(ahead, behind)| ahead.max(behind))
        .collect()
}

/// The envelope of the Dialogue Leveler of `settings` (see the module) of a sound whose blocks
/// have the loudness `momentary` (LUFS), `speech` saying which of them are speech: the gain of
/// each block, in dB, as the series `leveler` keeps it. Its `on` is not looked at: a leveler that
/// is off is not asked for.
#[must_use]
pub fn envelope(momentary: &[f64], speech: &[bool], settings: &DialogueLeveler) -> Vec<f32> {
    let said = |at: usize| speech.get(at).copied().unwrap_or(false);
    let target = target(momentary, speech);
    let corrections: Vec<Option<f64>> = momentary
        .iter()
        .enumerate()
        .map(|(at, &lufs)| {
            target
                .filter(|_| said(at) && levelled(lufs))
                .map(|target| correction(lufs, target, settings))
        })
        .collect();
    let levelling = smoothed_corrections(&asked(&corrections));
    let background = if settings.background_reduction {
        let asked: Vec<f64> = (0..momentary.len())
            .map(|at| if said(at) { 0.0 } else { BACKGROUND_DB })
            .collect();
        smoothed_background(&asked)
    } else {
        vec![0.0; momentary.len()]
    };
    let output = if settings.output_gain_db.is_finite() {
        settings.output_gain_db
    } else {
        0.0
    };
    levelling
        .iter()
        .zip(&background)
        .map(|(gain, under)| (gain.clamp(-MOST_DB, MOST_DB) + under + output) as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests, guessed until they are run:
    //!
    //! | bound | what |
    //! |---|---|
    //! | `1e-9` | a loudness worked out of cells of one energy is within this of that energy's loudness (rounding of sums) |
    //! | `1e-4` | a gain settled within a long stretch of one level is within this of its correction (the smoothing has gone far more than 20 blocks, and the gain is an `f32`) |
    //! | `1e-6` | a gain one or a few blocks after a step is within this of the one pole's formula |
    //! | `1e-3` | a gain held across a pause, or gone back to 0 dB beyond it, is within this of what it is held to |

    use super::*;

    /// How near a loudness of cells of one energy is to that energy's.
    const SAME: f64 = 1e-9;

    /// How near a settled gain is to its correction.
    const SETTLED: f64 = 1e-4;

    /// How near a gain just after a step is to the formula of one pole.
    const STEP: f64 = 1e-6;

    /// How near a gain held across a pause is to what it is held to.
    const HELD: f64 = 1e-3;

    /// The energy of a loudness, in LUFS.
    fn energy(lufs: f64) -> f64 {
        10.0_f64.powf((lufs - OFFSET) / 10.0)
    }

    /// The loudness of each block of stretches, each a loudness and a count of blocks.
    fn sections(parts: &[(f64, usize)]) -> Vec<f64> {
        parts
            .iter()
            .flat_map(|&(lufs, blocks)| std::iter::repeat_n(lufs, blocks))
            .collect()
    }

    /// The gain of block `at` of `gains`, as a number of `f64`.
    fn gain(gains: &[f32], at: usize) -> f64 {
        f64::from(gains[at])
    }

    #[test]
    fn the_loudness_of_a_steady_sound_is_its_own_in_every_block_to_its_ends() {
        let cells = vec![energy(-23.0); 1000];
        let loudness = momentary(&cells, 100);
        assert_eq!(loudness.len(), 100);
        assert!(loudness.iter().all(|lufs| (lufs + 23.0).abs() < SAME));
        // 0.95 s: ten blocks, the last of 50 ms, whose window holds the cells that there are.
        assert_eq!(blocks_of(950_000), 10);
        let short = momentary(&cells[..95], 10);
        assert!((short[9] + 23.0).abs() < SAME, "{}", short[9]);
        // A block whose window holds no cell is silence, as is what is not a number.
        assert_eq!(momentary(&cells[..10], 4)[3], f64::NEG_INFINITY);
        assert_eq!(momentary(&[f64::NAN; 40], 2)[0], f64::NEG_INFINITY);
        assert_eq!(blocks_of(0), 0);
        assert_eq!(blocks_of(-5), 0);
        assert_eq!(blocks_of(100_001), 2);
    }

    #[test]
    fn the_window_of_a_block_lies_about_its_centre() {
        // A loud cell at 200 ms is in the windows of the blocks that begin from 0 to 300 ms only:
        // from 150 ms before a block's start to 250 ms after it.
        let mut cells = vec![0.0; 100];
        cells[20] = 40.0;
        let made = windows(&cells, 10);
        // Block 0 holds cells 0 to 24 (25 cells), block 1 cells 0 to 34 (35), the others 40.
        assert_eq!(made[0], 40.0 / 25.0);
        assert_eq!(made[1], 40.0 / 35.0);
        assert_eq!(made[2], 1.0);
        assert_eq!(made[3], 1.0);
        assert_eq!(made[4], 0.0);
    }

    #[test]
    fn a_block_is_speech_where_half_of_it_or_more_lies_in_a_segment() {
        let segments = [[0, 150_000], [260_000, 330_000], [450_000, 450_000]];
        assert_eq!(
            speech_blocks(&segments, 5),
            [true, true, false, false, false]
        );
        // Two segments in one block add up.
        assert_eq!(speech_blocks(&[[0, 30_000], [40_000, 70_000]], 1), [true]);
        // Beyond the blocks, and before the sound, nothing.
        assert_eq!(
            speech_blocks(&[[-50_000, -1], [900_000, 1_000_000]], 3),
            [false; 3]
        );
    }

    #[test]
    fn the_target_is_the_median_loudness_of_the_speech_louder_than_silence() {
        let loudness = [-20.0, -30.0, -80.0, -25.0, f64::NEG_INFINITY];
        assert_eq!(target(&loudness, &[true; 5]), Some(-25.0));
        // An even count: the mean of the two in the middle.
        assert_eq!(
            target(&loudness, &[true, true, true, false, true]),
            Some(-25.0)
        );
        assert_eq!(target(&[-20.0, -22.0], &[true, true]), Some(-21.0));
        assert_eq!(target(&loudness, &[false; 5]), None);
        assert_eq!(target(&[-75.0, f64::NAN], &[true, true]), None);
    }

    #[test]
    fn each_preset_corrects_its_share_of_the_difference_to_the_median_once_settled() {
        // Speech 6 dB under the target, at it, and 6 dB over it, 5 s each.
        let loudness = sections(&[(-31.0, 50), (-25.0, 50), (-19.0, 50)]);
        let speech = vec![true; 150];
        for (preset, soft, loud) in [
            (LevelerPreset::AllowWiderDynamics, 3.0, -3.0),
            (LevelerPreset::MoreLift, 4.5, -3.0),
            (LevelerPreset::LiftSoft, 9.0, -3.0),
            (LevelerPreset::OptimizeModerate, 3.6, -3.6),
        ] {
            let settings = DialogueLeveler {
                preset,
                ..DialogueLeveler::default()
            };
            let gains = envelope(&loudness, &speech, &settings);
            assert_eq!(gains.len(), 150);
            assert!(
                (gain(&gains, 25) - soft).abs() < SETTLED,
                "{preset:?}: {}",
                gains[25]
            );
            assert!(
                gain(&gains, 75).abs() < SETTLED,
                "{preset:?}: {}",
                gains[75]
            );
            assert!(
                (gain(&gains, 125) - loud).abs() < SETTLED,
                "{preset:?}: {}",
                gains[125]
            );
        }
    }

    #[test]
    fn a_switch_that_is_off_leaves_its_way_at_0_db() {
        let loudness = sections(&[(-31.0, 50), (-25.0, 50), (-19.0, 50)]);
        let speech = vec![true; 150];
        let no_cut = DialogueLeveler {
            reduce_loud: false,
            ..DialogueLeveler::default()
        };
        let gains = envelope(&loudness, &speech, &no_cut);
        assert!((gain(&gains, 25) - 3.0).abs() < SETTLED);
        assert!(gain(&gains, 125).abs() < SETTLED, "{}", gains[125]);
        let no_lift = DialogueLeveler {
            lift_soft: false,
            ..DialogueLeveler::default()
        };
        let gains = envelope(&loudness, &speech, &no_lift);
        assert!(gain(&gains, 25).abs() < SETTLED, "{}", gains[25]);
        assert!((gain(&gains, 125) + 3.0).abs() < SETTLED);
    }

    #[test]
    fn lift_soft_whispery_reaches_its_3_db_more_once_a_block_is_3_db_under_the_target() {
        let lift = DialogueLeveler {
            preset: LevelerPreset::LiftSoft,
            ..DialogueLeveler::default()
        };
        assert_eq!(correction(-26.0, -25.0, &lift), 2.0);
        assert_eq!(correction(-28.0, -25.0, &lift), 6.0);
        assert_eq!(correction(-29.0, -25.0, &lift), 7.0);
        assert_eq!(correction(-25.0, -25.0, &lift), 0.0);
        assert_eq!(correction(-21.0, -25.0, &lift), -2.0);
    }

    #[test]
    fn a_correction_is_held_to_12_db() {
        let loudness = sections(&[(-45.0, 50), (-25.0, 50), (-5.0, 50)]);
        let speech = vec![true; 150];
        let lift = DialogueLeveler {
            preset: LevelerPreset::LiftSoft,
            ..DialogueLeveler::default()
        };
        let gains = envelope(&loudness, &speech, &lift);
        assert!(
            (gain(&gains, 25) - MOST_DB).abs() < SETTLED,
            "{}",
            gains[25]
        );
        assert!((gain(&gains, 125) + 10.0).abs() < SETTLED, "{}", gains[125]);
        let all = DialogueLeveler {
            preset: LevelerPreset::OptimizeModerate,
            ..DialogueLeveler::default()
        };
        assert_eq!(correction(15.0, -25.0, &all), -MOST_DB);
    }

    #[test]
    fn the_output_gain_is_added_to_every_block() {
        let loudness = sections(&[(-31.0, 50), (-25.0, 50), (-19.0, 50)]);
        let louder = DialogueLeveler {
            output_gain_db: 4.5,
            ..DialogueLeveler::default()
        };
        let gains = envelope(&loudness, &[true; 150], &louder);
        assert!((gain(&gains, 25) - 7.5).abs() < SETTLED);
        assert!((gain(&gains, 75) - 4.5).abs() < SETTLED);
        assert!((gain(&gains, 125) - 1.5).abs() < SETTLED);
    }

    #[test]
    fn a_cut_comes_in_at_the_start_of_a_loud_word_and_is_looked_ahead_for() {
        let asked: Vec<f64> = sections(&[(3.0, 50), (-3.0, 50)]);
        let made = smoothed_corrections(&asked);
        let attack = share_of(ATTACK_S);
        assert!((made[50] + 3.0).abs() < STEP, "{}", made[50]);
        // The block before it is cut by the backward run's first step, and so on back.
        assert!(
            (made[49] - (-3.0 + 6.0 * attack)).abs() < STEP,
            "{}",
            made[49]
        );
        let two = -3.0 + 6.0 * attack + (3.0 - (-3.0 + 6.0 * attack)) * attack;
        assert!((made[48] - two).abs() < STEP, "{}", made[48]);
        assert!((made[20] - 3.0).abs() < STEP);
    }

    #[test]
    fn a_lift_begins_after_a_loud_word_and_comes_in_at_the_release() {
        let asked: Vec<f64> = sections(&[(-3.0, 50), (3.0, 50)]);
        let made = smoothed_corrections(&asked);
        let release = share_of(RELEASE_S);
        // Not before the loud word ends.
        assert!((made[49] + 3.0).abs() < STEP, "{}", made[49]);
        assert!(
            (made[50] - (-3.0 + 6.0 * release)).abs() < STEP,
            "{}",
            made[50]
        );
        // Six blocks (600 ms) on, the release has gone about 63 % of the way.
        let six = 3.0 - 6.0 * (1.0 - release).powi(6);
        assert!((made[55] - six).abs() < STEP, "{}", made[55]);
        assert!(((made[55] + 3.0) / 6.0 - 0.632).abs() < 0.01);
    }

    #[test]
    fn background_reduction_lowers_what_is_not_speech_by_6_db_opening_ahead_of_speech() {
        // Speech at the target for 5 s, a pause of 15 s, speech again for 5 s.
        let loudness = sections(&[(-25.0, 50), (-60.0, 150), (-25.0, 50)]);
        let speech: Vec<bool> = (0..250).map(|at| !(50..200).contains(&at)).collect();
        let reduced = DialogueLeveler {
            background_reduction: true,
            ..DialogueLeveler::default()
        };
        let gains = envelope(&loudness, &speech, &reduced);
        let (attack, release) = (share_of(ATTACK_S), share_of(RELEASE_S));
        assert!(gain(&gains, 25).abs() < SETTLED);
        assert!(
            (gain(&gains, 150) - BACKGROUND_DB).abs() < SETTLED,
            "{}",
            gains[150]
        );
        // Closing over the release after the speech, opening within the attack before it.
        let closing = BACKGROUND_DB * release;
        assert!((gain(&gains, 50) - closing).abs() < STEP, "{}", gains[50]);
        let opening = BACKGROUND_DB * attack;
        assert!((gain(&gains, 199) - opening).abs() < STEP, "{}", gains[199]);
        assert!(gain(&gains, 200).abs() < STEP, "{}", gains[200]);
        // Off, what is not speech is as it is.
        let plain = envelope(&loudness, &speech, &DialogueLeveler::default());
        assert!(gain(&plain, 150).abs() < SETTLED);
    }

    #[test]
    fn a_short_pause_keeps_the_correction_of_the_speech_about_it_and_a_long_one_goes_to_0_db() {
        // Soft speech either side of a pause of 300 ms, then of one of 3 s; enough at the target
        // and above it that the target is the mid level.
        let loudness = sections(&[
            (-31.0, 60),
            (-60.0, 3),
            (-31.0, 40),
            (-60.0, 30),
            (-31.0, 40),
            (-25.0, 100),
            (-19.0, 100),
        ]);
        let pauses = [60..63, 103..133];
        let speech: Vec<bool> = (0..loudness.len())
            .map(|at| !pauses.iter().any(|pause| pause.contains(&at)))
            .collect();
        let gains = envelope(&loudness, &speech, &DialogueLeveler::default());
        assert!((gain(&gains, 30) - 3.0).abs() < HELD, "{}", gains[30]);
        assert!((gain(&gains, 61) - 3.0).abs() < HELD, "{}", gains[61]);
        // Beyond half a second from speech, the long pause asks 0 dB.
        assert!(gain(&gains, 118).abs() < HELD, "{}", gains[118]);
        assert_eq!(
            asked(&[
                Some(1.0),
                None,
                None,
                Some(2.0),
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ]),
            [1.0, 1.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 0.0, 0.0]
        );
    }

    #[test]
    fn a_sound_without_speech_is_not_levelled() {
        let loudness = sections(&[(-31.0, 30), (-19.0, 30)]);
        let gains = envelope(&loudness, &[false; 60], &DialogueLeveler::default());
        assert!(gains.iter().all(|&made| made == 0.0));
        let reduced = DialogueLeveler {
            background_reduction: true,
            ..DialogueLeveler::default()
        };
        let gains = envelope(&loudness, &[false; 60], &reduced);
        assert!(gains
            .iter()
            .all(|&made| (f64::from(made) - BACKGROUND_DB).abs() < STEP));
        assert_eq!(envelope(&[], &[], &reduced), [] as [f32; 0]);
    }

    #[test]
    fn the_shares_of_the_presets_are_those_of_the_spec() {
        assert_eq!(
            Shares::of(LevelerPreset::AllowWiderDynamics),
            Shares {
                up: 0.5,
                down: 0.5,
                whisper_db: 0.0
            }
        );
        assert_eq!(Shares::of(LevelerPreset::MoreLift).up, 0.75);
        assert_eq!(Shares::of(LevelerPreset::LiftSoft).whisper_db, 3.0);
        assert_eq!(Shares::of(LevelerPreset::OptimizeModerate).down, 0.6);
    }
}
