//! Remove Silence and AI Checkerboard to New Tracks (video spec §12.7, Reference Manual 20,
//! pp. 3791–3793): which frames of a clip of sound are silent and are cut out of it, what is
//! left of it and how its pieces fade, and which part of a clip each of its speakers says.
//!
//! # Silence
//!
//! What sounds in media is a list of stretches of media time: by level, the blocks of 10 ms of
//! its sound whose RMS is at the threshold or above ([`levels_db`], [`loud`]); by speech, the
//! segments of speech that Silero finds in its VAD series ([`speech_of`]), or the words of its
//! transcript that are said, its silences left out ([`spoken`]). The rest of what a clip shows
//! of its media is silent. A frame of a clip is silent where its place in its media is
//! ([`crate::speech::textcut::Places`]: along the clip's speed and direction, or its speed
//! points). A run of silent frames that lasts at least `minimum_ms` (Minimum to Strip) is cut
//! out, less `post_tail_ms` after the sound before it (Post Tail) and `pre_head_ms` before the
//! sound after it (Pre Head), each made whole frames, rounded up, so that at least as much is
//! kept; a run at the clip's start has no sound before it to keep a tail of, and one at its end
//! none after it to keep a head for ([`silent_ranges`]).
//!
//! Where clips are cut together (clips linked to each other, or all the clips of a ripple), a
//! frame is cut where every one of them that has it is silent there ([`common`]): what one of
//! them says is never cut for the silence of another.
//!
//! # What is left
//!
//! What the cuts leave of a clip are its pieces ([`pieces`]), each of which knows whether its
//! start and its end are ones that a cut made. With Fade Head and Tail, a piece fades in over
//! the frames of Pre Head where a cut made its start, and out over those of Post Tail where one
//! made its end, so that each fade lies over the silence kept beside the sound and never over
//! the sound; an end of the clip itself keeps its own fade, and no fade is longer than the
//! piece allows ([`fades`]). Where the cuts ripple, every frame after a cut moves back by it
//! ([`rippled`]), and the pieces with it.
//!
//! # Speakers
//!
//! A clip is said in turns: the words of one speaker that follow each other, its silences and
//! the words that have no speaker left out. Each speaker's part of a clip runs from where the
//! clip begins, or the turn before it ends, to where the clip ends, or the next turn begins: two
//! turns part in the middle of the pause between the last word of the one and the first of the
//! other ([`parts`]). Parts of one speaker that meet are one.

use std::ops::Range;

use clavilux_model::project::{Clip, Id};
use clavilux_model::time::Rate;
use clavilux_model::transcript::Transcript;

use crate::speech::textcut::{merged, ticks_up, us_down, Places, TimedWord};

/// The length of a block whose level is measured: 10 ms.
pub const BLOCK_US: i64 = 10_000;

/// The length of a block of the VAD series: 512 samples at 16 kHz (video spec §6.3).
pub const VAD_BLOCK_US: i64 = 32_000;

/// The level of a block of nothing, in dBFS: below every threshold.
pub const QUIET_DB: f32 = -200.0;

/// Microseconds in a second.
const US: i128 = 1_000_000;

/// What Remove Silence leaves of a silence: Pre Head and Post Tail, and the least silence that
/// is stripped (Minimum to Strip), in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_field_names,
    reason = "named as the fields of the job remove_silence are, each in milliseconds"
)]
pub struct Trim {
    /// What is kept of a silence before the sound that follows it.
    pub pre_head_ms: i64,
    /// What is kept of a silence after the sound before it.
    pub post_tail_ms: i64,
    /// The least that a silence lasts to be cut.
    pub minimum_ms: i64,
}

/// The level of each block of `block` samples of `samples`, one channel, as the RMS of the
/// block in dBFS ([`QUIET_DB`] at the least); a last block that is shorter is a block too.
#[must_use]
pub fn levels_db(samples: &[f32], block: usize) -> Vec<f32> {
    if block == 0 {
        return Vec::new();
    }
    samples
        .chunks(block)
        .map(|chunk| {
            let power = chunk
                .iter()
                .map(|sample| f64::from(*sample) * f64::from(*sample))
                .sum::<f64>()
                / chunk.len() as f64;
            if power > 0.0 {
                (10.0 * power.log10()).max(f64::from(QUIET_DB)) as f32
            } else {
                QUIET_DB
            }
        })
        .collect()
}

/// The stretches of media time, in order and apart, that the blocks of `levels` sound in at
/// `threshold_db` or above: block `i` lasts `block_us` from `from_us + i × block_us`.
#[must_use]
pub fn loud(levels: &[f32], from_us: i64, block_us: i64, threshold_db: f64) -> Vec<(i64, i64)> {
    let mut found: Vec<(i64, i64)> = Vec::new();
    for (index, level) in levels.iter().enumerate() {
        if f64::from(*level) < threshold_db {
            continue;
        }
        let blocks = i64::try_from(index).unwrap_or(i64::MAX);
        let start = from_us.saturating_add(blocks.saturating_mul(block_us));
        let end = start.saturating_add(block_us);
        match found.last_mut() {
            Some(last) if last.1 == start => last.1 = end,
            _ => found.push((start, end)),
        }
    }
    found
}

/// The stretches of media time, in order, that `segments` of speech last: samples of a sound of
/// `rate` samples a second counted from the media's origin, the ends left out, as Silero's
/// segments are. Each runs from the time that its first sample begins at, rounded down, to the
/// time that the sample after its last begins at, rounded up.
#[must_use]
pub fn speech_of(segments: &[Range<usize>], rate: u32) -> Vec<(i64, i64)> {
    if rate == 0 {
        return Vec::new();
    }
    let time = |sample: usize, up: bool| {
        let whole = i128::try_from(sample)
            .unwrap_or(i128::MAX)
            .saturating_mul(US);
        let rate = i128::from(rate);
        let us = if up {
            -(-whole).div_euclid(rate)
        } else {
            whole.div_euclid(rate)
        };
        i64::try_from(us).unwrap_or(i64::MAX)
    };
    merged(
        segments
            .iter()
            .map(|segment| (time(segment.start, false), time(segment.end, true)))
            .collect(),
    )
}

/// The stretches of media time, in order and apart, that the words of `transcript` are said
/// in: its silences left out, and its words struck out kept, as their sound is there.
#[must_use]
pub fn spoken(transcript: &Transcript) -> Vec<(i64, i64)> {
    merged(
        transcript
            .words
            .iter()
            .filter(|word| !word.silence)
            .map(|word| (word.start_us, word.end_us.max(word.start_us)))
            .collect(),
    )
}

/// The stretches of `from..to` that none of `sound`, in order and apart, lies in.
fn quiet(sound: &[(i64, i64)], from: i64, to: i64) -> Vec<(i64, i64)> {
    without(&[(from, to)], sound)
}

/// The microseconds that `ticks` of `scale` are, rounded up; 0 of a scale of 0.
#[must_use]
pub fn us_up(ticks: i64, scale: u32) -> i64 {
    if scale == 0 {
        return 0;
    }
    let whole = i128::from(ticks) * US;
    let us = -(-whole).div_euclid(i128::from(scale));
    i64::try_from(us).unwrap_or(if us < 0 { i64::MIN } else { i64::MAX })
}

/// The frames of `rate` that `ms` milliseconds are, rounded up.
#[must_use]
pub fn frames_up(ms: i64, rate: Rate) -> i64 {
    let whole = i128::from(ms.max(0)) * i128::from(rate.num);
    let per = i128::from(rate.den) * 1000;
    if per == 0 {
        return 0;
    }
    i64::try_from(-(-whole).div_euclid(per)).unwrap_or(i64::MAX)
}

/// Whether `frames` frames of `rate` last at least `ms` milliseconds.
fn lasts(frames: i64, ms: i64, rate: Rate) -> bool {
    i128::from(frames) * i128::from(rate.den) * 1000 >= i128::from(ms) * i128::from(rate.num)
}

/// A place among the frames of a clip, as a frame.
fn frame_of(index: usize) -> i64 {
    i64::try_from(index).unwrap_or(i64::MAX)
}

/// A frame of a clip as a place among them; 0 for a frame before its first.
fn index_of(frame: i64) -> usize {
    usize::try_from(frame).unwrap_or(0)
}

/// The ranges of frames of the timeline, `[from, to)`, in order, that are cut out of `clip`,
/// on a timeline of `rate`, as silent: `sound` the stretches of its media's time that sound
/// (in any order). See the module.
#[must_use]
pub fn silent_ranges(clip: &Clip, rate: Rate, sound: &[(i64, i64)], trim: Trim) -> Vec<(i64, i64)> {
    let Some(places) = Places::of(clip, rate) else {
        return Vec::new();
    };
    let length = index_of(clip.length);
    let scale = places.scale();
    let (lowest, end) = places.span();
    let sound = merged(sound.to_vec());
    let mut silent = vec![false; length];
    for (from, to) in quiet(&sound, us_down(lowest, scale), us_up(end, scale)) {
        for (first, after) in places.runs(ticks_up(from, scale), ticks_up(to, scale)) {
            let (first, after) = (index_of(first), index_of(after));
            for frame in silent.iter_mut().take(after).skip(first) {
                *frame = true;
            }
        }
    }
    let head = frames_up(trim.pre_head_ms, rate);
    let tail = frames_up(trim.post_tail_ms, rate);
    let mut found = Vec::new();
    let mut at = 0;
    while at < length {
        if !silent[at] {
            at += 1;
            continue;
        }
        let mut stop = at;
        while stop < length && silent[stop] {
            stop += 1;
        }
        let (first, after) = (frame_of(at), frame_of(stop));
        if lasts(after - first, trim.minimum_ms, rate) {
            let from = if at > 0 {
                first.saturating_add(tail)
            } else {
                first
            };
            let to = if stop < length {
                after.saturating_sub(head)
            } else {
                after
            };
            if from < to {
                found.push((
                    clip.start.saturating_add(from),
                    clip.start.saturating_add(to),
                ));
            }
        }
        at = stop;
    }
    found
}

/// Apply Minimum to Strip once to each run of shared silence. At a boundary
/// outside any member there is no speech to protect with a head or tail.
#[must_use]
pub fn common_trimmed(members: &[Member], rate: Rate, trim: Trim) -> Vec<(i64, i64)> {
    let tail = frames_up(trim.post_tail_ms, rate);
    let head = frames_up(trim.pre_head_ms, rate);
    common(members)
        .into_iter()
        .filter_map(|(a, b)| {
            if !lasts(b - a, trim.minimum_ms, rate) {
                return None;
            }
            let from = if members.iter().any(|m| m.start < a && m.end >= a) {
                a.saturating_add(tail)
            } else {
                a
            };
            let to = if members.iter().any(|m| m.start <= b && m.end > b) {
                b.saturating_sub(head)
            } else {
                b
            };
            (from < to).then_some((from, to))
        })
        .collect()
}

/// A clip that is cut with others: the frames of the timeline that it covers, from `start` to
/// before `end`, and those of them that are silent in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Its first frame.
    pub start: i64,
    /// The frame after its last.
    pub end: i64,
    /// Its silent ranges, as [`silent_ranges`] gives them.
    pub silent: Vec<(i64, i64)>,
}

/// The frames, in ranges in order and apart, that are cut of clips cut together: those that one
/// of `members` is silent in and that every one of them that covers them is silent in.
#[must_use]
pub fn common(members: &[Member]) -> Vec<(i64, i64)> {
    let mut cut = merged(
        members
            .iter()
            .flat_map(|member| member.silent.iter().copied())
            .collect(),
    );
    for member in members {
        let says = without(
            &[(member.start, member.end)],
            &merged(member.silent.clone()),
        );
        cut = without(&cut, &says);
    }
    cut
}

/// `ranges` less `holes`, both in order and apart.
#[must_use]
pub fn without(ranges: &[(i64, i64)], holes: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    for &(from, to) in ranges {
        let mut at = from;
        for &(start, end) in holes {
            if end <= at {
                continue;
            }
            if start >= to {
                break;
            }
            if start > at {
                out.push((at, start));
            }
            at = at.max(end);
            if at >= to {
                break;
            }
        }
        if at < to {
            out.push((at, to));
        }
    }
    out
}

/// What of `ranges` lies within `from..to`.
#[must_use]
pub fn within(ranges: &[(i64, i64)], from: i64, to: i64) -> Vec<(i64, i64)> {
    ranges
        .iter()
        .filter_map(|&(start, end)| {
            let (start, end) = (start.max(from), end.min(to));
            (start < end).then_some((start, end))
        })
        .collect()
}

/// What the cuts leave of a clip: its frames of the timeline, from `from` to before `to`, and
/// whether a cut made its start (`head`) and its end (`tail`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Its first frame.
    pub from: i64,
    /// The frame after its last.
    pub to: i64,
    /// Whether a cut made its start: what was before it in the clip was cut away.
    pub head: bool,
    /// Whether a cut made its end.
    pub tail: bool,
}

/// The pieces, in order, that cutting `cut` (ranges in order and apart, of any clips) leaves of
/// a clip that lies from `start` to before `end`.
#[must_use]
pub fn pieces(start: i64, end: i64, cut: &[(i64, i64)]) -> Vec<Piece> {
    let inner = within(cut, start, end);
    without(&[(start, end)], &inner)
        .into_iter()
        .map(|(from, to)| Piece {
            from,
            to,
            head: from > start,
            tail: to < end,
        })
        .collect()
}

/// How many frames `piece` fades in and out over with Fade Head and Tail (see the module):
/// `head` frames in where a cut made its start and `tail` out where one made its end; at an end
/// of the clip itself the frames of `kept`, the fades that the cuts left it. The fade in comes
/// first, and neither lasts more than the piece, nor both together.
#[must_use]
pub fn fades(piece: Piece, kept: (i64, i64), head: i64, tail: i64) -> (i64, i64) {
    let length = (piece.to - piece.from).max(0);
    let wanted_in = if piece.head { head } else { kept.0 };
    let fade_in = wanted_in.clamp(0, length);
    let wanted_out = if piece.tail { tail } else { kept.1 };
    let fade_out = wanted_out.clamp(0, length - fade_in);
    (fade_in, fade_out)
}

/// Where `frame` of a timeline lies once `cut` (ranges in order and apart) is taken out of it
/// and what follows each range moves back by it: a frame within a range lies where the range
/// began, moved back by those before it.
#[must_use]
pub fn rippled(frame: i64, cut: &[(i64, i64)]) -> i64 {
    let gone: i64 = cut
        .iter()
        .map(|&(from, to)| (to.min(frame) - from).max(0))
        .sum();
    frame - gone
}

/// A speaker's part of a clip: frames of the timeline, from `from` to before `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The speaker: an id of the project's speakers.
    pub speaker: Id,
    /// Its first frame.
    pub from: i64,
    /// The frame after its last.
    pub to: i64,
}

/// The parts of a clip that lies from `start` to before `end`, by the speakers of `words`, its
/// words as [`crate::speech::textcut::timeline_words`] gives them, in the order of the frames:
/// none where no word of it has a speaker. See the module.
#[must_use]
pub fn parts(words: &[TimedWord], start: i64, end: i64) -> Vec<Part> {
    if start >= end {
        return Vec::new();
    }
    let mut said: Vec<&TimedWord> = words
        .iter()
        .filter(|word| !word.silence && word.speaker.is_some())
        .collect();
    said.sort_by_key(|word| (word.from, word.to, word.word));
    // Each turn: its speaker, its first frame and the frame after its last.
    let mut turns: Vec<(&str, i64, i64)> = Vec::new();
    for word in said {
        let Some(speaker) = word.speaker.as_deref() else {
            continue;
        };
        match turns.last_mut() {
            Some(turn) if turn.0 == speaker => turn.2 = turn.2.max(word.to),
            _ => turns.push((speaker, word.from, word.to)),
        }
    }
    let mut found: Vec<Part> = Vec::new();
    let mut from = start;
    for (index, turn) in turns.iter().enumerate() {
        let to = turns.get(index + 1).map_or(end, |next| {
            turn.2.saturating_add(next.1).div_euclid(2).clamp(from, end)
        });
        if from < to {
            match found.last_mut() {
                Some(last) if last.speaker == turn.0 => last.to = to,
                _ => found.push(Part {
                    speaker: turn.0.to_owned(),
                    from,
                    to,
                }),
            }
        }
        from = to;
    }
    found
}

#[cfg(test)]
mod tests {
    //! Bounds: the levels are compared within 1e-3 dB, a guess at the rounding of `f32`; every
    //! frame is counted by hand in the comments.

    use super::*;
    use clavilux_model::time::{Speed, Time};
    use serde_json::json;

    const PAL: Rate = Rate { num: 25, den: 1 };
    /// 512 ticks a frame at 25 frames a second.
    const SCALE: u32 = 12_800;
    /// How near a level in decibels is to what it should be: a guess.
    const NEAR_DB: f32 = 1e-3;

    const TRIM: Trim = Trim {
        pre_head_ms: 100,
        post_tail_ms: 100,
        minimum_ms: 500,
    };

    fn clip(start: i64, length: i64) -> Clip {
        let begins = Time {
            ticks: 0,
            scale: SCALE,
        };
        Clip::of_media("c1", "m1", begins, start, length)
    }

    #[test]
    fn the_level_of_a_block_is_its_rms_in_decibels_and_nothing_is_the_quietest() {
        let mut samples = vec![0.01_f32; 160];
        samples.resize(320, 0.0);
        samples.extend([1.0, -1.0, 1.0]);
        let levels = levels_db(&samples, 160);
        assert_eq!(levels.len(), 3);
        assert!((levels[0] + 40.0).abs() < NEAR_DB, "{}", levels[0]);
        assert!((levels[1] - QUIET_DB).abs() < NEAR_DB);
        assert!(levels[2].abs() < NEAR_DB, "{}", levels[2]);
        assert_eq!(levels_db(&samples, 0), [] as [f32; 0]);
    }

    #[test]
    fn blocks_at_the_threshold_sound_and_those_below_it_do_not() {
        let levels = [-50.0, -40.0, -39.0, -60.0, -10.0, -10.0];
        assert_eq!(
            loud(&levels, 1_000_000, BLOCK_US, -40.0),
            [(1_010_000, 1_030_000), (1_040_000, 1_060_000)]
        );
    }

    #[test]
    fn segments_of_speech_last_from_their_first_sample_to_the_one_after_their_last() {
        // 16 kHz: a sample lasts 62.5 µs.
        let segments = [0..8000, 8000..16_001, 32_000..48_000];
        assert_eq!(
            speech_of(&segments, 16_000),
            [(0, 1_000_063), (2_000_000, 3_000_000)]
        );
        assert_eq!(speech_of(&segments, 0), [] as [(i64, i64); 0]);
    }

    #[test]
    fn a_transcript_sounds_where_its_words_are_said_and_not_in_its_silences() {
        let transcript: Transcript = serde_json::from_value(json!({
            "version": 1,
            "kind": "transcript",
            "media": "d".repeat(64),
            "language": "en",
            "engine": "test",
            "words": [
                {"start_us": 100_000, "end_us": 400_000, "text": "Hello"},
                {"start_us": 400_000, "end_us": 600_000, "text": "there", "deleted": true},
                {"start_us": 600_000, "end_us": 1_600_000, "text": "", "silence": true},
                {"start_us": 1_600_000, "end_us": 2_000_000, "text": "again."},
            ],
            "sentences": [[0, 4]],
        }))
        .expect("a transcript of the tests");
        assert_eq!(
            spoken(&transcript),
            [(100_000, 600_000), (1_600_000, 2_000_000)]
        );
    }

    /// What sounds in the talk of the tests: from 0.5 s to 1.5 s and from 3 s to 4 s.
    const SOUND: [(i64, i64); 2] = [(3_000_000, 4_000_000), (500_000, 1_500_000)];

    #[test]
    fn a_silence_is_cut_less_its_tail_after_the_sound_and_its_head_before_it() {
        // Silent places: before 0.5 s (frames 0 to 12), from 1.5 s to 3 s (38 to 74) and from
        // 4 s on (100 to 124). 100 ms are 2.5 frames, so 3 are kept.
        assert_eq!(
            silent_ranges(&clip(0, 125), PAL, &SOUND, TRIM),
            [(0, 10), (41, 72), (103, 125)]
        );
        // At frame 200 of the timeline, the same frames of the clip.
        assert_eq!(
            silent_ranges(&clip(200, 125), PAL, &SOUND, TRIM),
            [(200, 210), (241, 272), (303, 325)]
        );
    }

    #[test]
    fn a_silence_shorter_than_the_minimum_is_left() {
        // The first silence lasts 13 frames, 520 ms.
        let longer = Trim {
            minimum_ms: 600,
            ..TRIM
        };
        assert_eq!(
            silent_ranges(&clip(0, 125), PAL, &SOUND, longer),
            [(41, 72), (103, 125)]
        );
        let none = Trim {
            pre_head_ms: 0,
            post_tail_ms: 0,
            minimum_ms: 0,
        };
        assert_eq!(
            silent_ranges(&clip(0, 125), PAL, &SOUND, none),
            [(0, 13), (38, 75), (100, 125)]
        );
    }

    #[test]
    fn the_silence_of_a_faster_clip_is_in_fewer_frames() {
        let mut fast = clip(0, 63);
        fast.speed = Speed { num: 2, den: 1 };
        // 1024 ticks a frame: before 0.5 s are frames 0 to 6, 1.5 s to 3 s are frames 19 to
        // 37, and 4 s to the end 50 to 62.
        let any = Trim {
            minimum_ms: 0,
            ..TRIM
        };
        assert_eq!(
            silent_ranges(&fast, PAL, &SOUND, any),
            [(0, 4), (22, 35), (53, 63)]
        );
        let mut backward = clip(0, 125);
        backward.reverse = true;
        // Backward, frame k shows the place of frame 124 - k: the last silence comes first.
        assert_eq!(
            silent_ranges(&backward, PAL, &SOUND, TRIM),
            [(0, 22), (53, 84), (115, 125)]
        );
    }

    #[test]
    fn clips_cut_together_are_cut_where_every_one_that_has_a_frame_is_silent() {
        let members = [
            Member {
                start: 0,
                end: 100,
                silent: vec![(10, 50)],
            },
            Member {
                start: 20,
                end: 120,
                silent: vec![(30, 60), (90, 110)],
            },
        ];
        assert_eq!(common(&members), [(10, 20), (30, 50), (100, 110)]);
        assert_eq!(within(&[(10, 20), (30, 50)], 15, 40), [(15, 20), (30, 40)]);
        assert_eq!(without(&[(0, 10)], &[(2, 3), (5, 20)]), [(0, 2), (3, 5)]);
    }

    #[test]
    fn the_pieces_left_know_which_of_their_ends_a_cut_made() {
        let cut = [(0, 10), (41, 72), (103, 140)];
        let piece = |from, to, head, tail| Piece {
            from,
            to,
            head,
            tail,
        };
        assert_eq!(
            pieces(0, 125, &cut),
            [piece(10, 41, true, true), piece(72, 103, true, true)]
        );
        // A clip from 30 is cut at its start by nothing, and keeps its own head.
        assert_eq!(
            pieces(30, 125, &cut),
            [piece(30, 41, false, true), piece(72, 103, true, true)]
        );
        assert_eq!(pieces(200, 300, &cut), [piece(200, 300, false, false)]);
    }

    #[test]
    fn a_piece_fades_over_its_head_and_tail_where_cuts_made_them_and_keeps_its_own_ends() {
        let cut_both = Piece {
            from: 10,
            to: 41,
            head: true,
            tail: true,
        };
        assert_eq!(fades(cut_both, (0, 0), 3, 3), (3, 3));
        // The first piece keeps the clip's own fade in of 5 frames.
        let first = Piece {
            head: false,
            ..cut_both
        };
        assert_eq!(fades(first, (5, 0), 3, 3), (5, 3));
        // A piece of 4 frames fades in over 3 of them and out over the one that is left.
        let short = Piece {
            from: 10,
            to: 14,
            ..cut_both
        };
        assert_eq!(fades(short, (0, 0), 3, 3), (3, 1));
    }

    #[test]
    fn a_ripple_moves_every_frame_after_a_cut_back_by_it() {
        let cut = [(10, 20), (30, 35)];
        assert_eq!(rippled(5, &cut), 5);
        assert_eq!(rippled(10, &cut), 10);
        assert_eq!(rippled(15, &cut), 10);
        assert_eq!(rippled(25, &cut), 15);
        assert_eq!(rippled(40, &cut), 25);
    }

    fn said(word: u32, from: i64, to: i64, speaker: Option<&str>) -> TimedWord {
        TimedWord {
            clip: "c1".into(),
            track: "A1".into(),
            media: "m1".into(),
            word,
            from,
            to,
            text: "word".into(),
            joined: false,
            silence: false,
            deleted: false,
            speaker: speaker.map(str::to_owned),
        }
    }

    fn part(speaker: &str, from: i64, to: i64) -> Part {
        Part {
            speaker: speaker.into(),
            from,
            to,
        }
    }

    #[test]
    fn speakers_part_in_the_middle_of_the_pause_between_their_words() {
        let mut pause = said(3, 40, 60, None);
        pause.silence = true;
        let words = [
            said(0, 5, 13, Some("sp-a")),
            said(1, 15, 20, Some("sp-a")),
            said(2, 30, 40, Some("sp-b")),
            pause,
            said(4, 60, 70, Some("sp-a")),
            said(5, 72, 80, None),
        ];
        assert_eq!(
            parts(&words, 0, 100),
            [
                part("sp-a", 0, 25),
                part("sp-b", 25, 50),
                part("sp-a", 50, 100)
            ]
        );
        // With no speaker, nothing is parted.
        let unsaid = [said(0, 5, 13, None)];
        assert_eq!(parts(&unsaid, 0, 100), [] as [Part; 0]);
    }
}
