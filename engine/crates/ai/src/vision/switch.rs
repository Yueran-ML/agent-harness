//! Multicam `SmartSwitch` (spec §13.7, the research §3.8): which angle of a multicam clip each
//! block of 100 ms of it shows, chosen by what each angle hears and sees, by a dynamic
//! programme that keeps every edit at least as long as asked, changes a little after the
//! speaker does, and puts in wide shots at the frequency asked, at the ends and in silences.
//!
//! The server measures each angle block by block ([`Measured`]): what it hears (the VAD of its
//! media, and the level of its sound, from `media_io::Sound`), and, unless the analysis is fast,
//! what it shows at the blocks looked at (the faces that `BlazeFace` finds and the lips of the
//! largest by the face mesh); and it gives the speakers of the words of its media's transcript
//! where there is one. Everything here is pure, so that the choices are tested without media.
//!
//! - [`voice`]: how much an angle hears someone speak at each block: its VAD times its level
//!   above the median level of its speech, so that the angle whose microphone a speaker is
//!   nearest hears them most.
//! - [`mouths`], [`closeness`] and [`is_wide`]: how much the largest face of an angle moves its
//!   lips, how large it is, and whether the angle shows a wide shot.
//! - [`scores`]: what showing each angle at each block is worth, delayed by the Edit Change
//!   Delay.
//! - [`wanted_wide`]: the blocks where a wide shot is wanted: at the ends, in silences, and at
//!   the Wide Angle Frequency.
//! - [`choose`]: the dynamic programme; [`segments`] and [`plan`]: what it comes to.
//!
//! Resolve's own `SmartSwitch` is a model trained on multicam footage (the research §3.8); this
//! is a combination of rules over what the models that the round has measure.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "blocks are counted in floats of seconds and back, within a timeline's length"
)]

use serde::{Deserialize, Serialize};

/// The length of a block, in seconds.
pub const BLOCK_S: f64 = 0.1;

/// The least VAD of a block for it to count as speech.
pub const SURE: f64 = 0.5;

/// The scale of the level above an angle's median that its voice is read on: a level that much
/// above the median makes the voice about three quarters of the VAD, as much below about a
/// quarter (the logistic of the difference over this).
pub const LEVEL_DB: f64 = 6.0;

/// The lowest level of a block, of silence, in dB.
pub const FLOOR_DB: f64 = -120.0;

/// The blocks either way of a block over which its lips' movement is measured: 0.5 s in all.
pub const REACH: usize = 2;

/// The deviation of the gap of the lips (over the face's height) that counts as a mouth that
/// moves fully.
pub const MOUTH_SPAN: f64 = 0.02;

/// How much a mouth that moves fully adds to the worth of its angle: it is multiplied by one
/// and this.
pub const MOUTH: f64 = 1.0;

/// The height of the largest face, as a share of the picture's, from which an angle counts as
/// fully close.
pub const CLOSE: f64 = 0.35;

/// The height of the largest face below which an angle shows a wide shot (§13.7).
pub const WIDE_FACE: f64 = 0.15;

/// What a speaker of a transcript adds to the worth of the angle that hears them best.
pub const SPEAKER: f64 = 0.5;

/// What a change of angle costs, in the worth of a block.
pub const SWITCH: f64 = 1.0;

/// What a wide angle is worth at a block where a wide shot is wanted: more than any other angle
/// is worth anywhere.
pub const WIDE_WORTH: f64 = 4.0;

/// The least length of a silence that a wide shot is put in, in seconds.
pub const SILENCE_S: f64 = 2.0;

/// The length of the wide shots at the ends, and the least of those put in at the frequency,
/// in seconds.
pub const WIDE_LEAST_S: f64 = 3.0;

/// The most length of the wide shots put in at the frequency, in seconds.
pub const WIDE_MOST_S: f64 = 6.0;

/// How often wide shots are put in (Wide Angle Frequency).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    /// Every 30 s.
    Low,
    /// Every 20 s.
    #[default]
    Medium,
    /// Every 10 s.
    High,
}

impl Frequency {
    /// The seconds from one wide shot to the next.
    #[must_use]
    pub fn every_s(self) -> f64 {
        match self {
            Frequency::Low => 30.0,
            Frequency::Medium => 20.0,
            Frequency::High => 10.0,
        }
    }
}

/// Which clips of the multicam clip change angle (Switch): its picture alone, or its picture
/// and its sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    /// Video Only.
    #[default]
    Video,
    /// Video and Audio.
    Both,
}

/// The settings of the dialog (§13.7), each as Resolve's of the same name; any left out is its
/// default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the check boxes of the dialog, as Resolve has them"
)]
pub struct Settings {
    /// Minimum Edit Duration, in seconds: no edit is shorter (2).
    pub min_edit_s: f64,
    /// Edit Change Delay, in seconds: how long after a change of speaker the angle changes
    /// (0.5).
    pub delay_s: f64,
    /// Whether wide angles are told by what they show (true), besides those of `wide`.
    pub auto_wide: bool,
    /// The angles that are wide, by their place in the table of angles.
    pub wide: Vec<usize>,
    /// Wide Angle Frequency (medium).
    pub wide_frequency: Frequency,
    /// Whether the multicam clip begins and ends on a wide angle (true).
    pub wide_at_ends: bool,
    /// Whether a silence of more than 2 s shows a wide angle (true).
    pub wide_in_silence: bool,
    /// Switch: Video Only, or Video and Audio (video).
    pub switch: Which,
    /// Use Audio Only Fast Analysis: nothing is looked at (false).
    pub fast: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            min_edit_s: 2.0,
            delay_s: 0.5,
            auto_wide: true,
            wide: Vec::new(),
            wide_frequency: Frequency::Medium,
            wide_at_ends: true,
            wide_in_silence: true,
            switch: Which::Video,
            fast: false,
        }
    }
}

impl Settings {
    /// The least edit that is taken: a tenth of a second.
    pub const LEAST_EDIT_S: f64 = 0.1;
    /// The most edit that is taken: a minute.
    pub const MOST_EDIT_S: f64 = 60.0;
    /// The most delay: ten seconds.
    pub const MOST_DELAY_S: f64 = 10.0;

    /// Whether they are within their bounds for a multicam clip of `angles` angles.
    ///
    /// # Errors
    /// What is out of bounds: the least edit outside 0.1 to 60 s, the delay outside 0 to 10 s,
    /// or a wide angle that is not there.
    pub fn check(&self, angles: usize) -> Result<(), String> {
        if !(Self::LEAST_EDIT_S..=Self::MOST_EDIT_S).contains(&self.min_edit_s) {
            return Err(format!(
                "min_edit_s is {}, not within 0.1 and 60",
                self.min_edit_s
            ));
        }
        if !(0.0..=Self::MOST_DELAY_S).contains(&self.delay_s) {
            return Err(format!("delay_s is {}, not within 0 and 10", self.delay_s));
        }
        if let Some(angle) = self.wide.iter().find(|angle| **angle >= angles) {
            return Err(format!("wide names angle {angle} of {angles}"));
        }
        Ok(())
    }
}

/// What an angle hears in a block: how sure the VAD of its media is that someone speaks, 0 to
/// 1, and the level of its sound (the RMS, in dB, no lower than [`FLOOR_DB`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub speech: f64,
    pub level_db: f64,
}

impl Default for Heard {
    fn default() -> Self {
        Heard {
            speech: 0.0,
            level_db: FLOOR_DB,
        }
    }
}

/// What an angle shows at a block where it was looked at: how many faces were found, the
/// height of the largest as a share of the picture's (0 where none was), and the gap of its
/// lips (points 13 and 14 of the face mesh) over its height, where its mesh was found.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub faces: u32,
    pub largest: f64,
    pub gap: Option<f64>,
}

/// What is measured of an angle, block by block: what it hears at every block, and what it
/// shows at the blocks looked at (none at the others, and at every block of a fast analysis).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measured {
    pub heard: Vec<Heard>,
    pub seen: Vec<Option<Seen>>,
}

/// A run of blocks shown from one angle: from block `from` to before block `to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub from: usize,
    pub to: usize,
    pub angle: usize,
}

/// How many whole blocks `seconds` last, rounded.
#[must_use]
pub fn blocks_of(seconds: f64) -> usize {
    if seconds.is_finite() && seconds > 0.0 {
        (seconds / BLOCK_S).round() as usize
    } else {
        0
    }
}

/// The logistic function.
fn logistic(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

/// The median of `values`; none of none.
fn median(values: &[f64]) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let count = sorted.len();
    match count {
        0 => None,
        _ if count % 2 == 1 => Some(sorted[count / 2]),
        _ => Some(f64::midpoint(sorted[count / 2 - 1], sorted[count / 2])),
    }
}

/// How much an angle hears someone speak at each block: its VAD times the logistic of its level
/// above the median level of its speech blocks (those of a VAD of [`SURE`] or more) over
/// [`LEVEL_DB`]; its VAD alone where it has no speech block. So of two angles that hear one
/// speaker, the one whose microphone is nearest them, whose level then stands above its own
/// median, hears them most.
#[must_use]
pub fn voice(heard: &[Heard]) -> Vec<f64> {
    let speaking: Vec<f64> = heard
        .iter()
        .filter(|block| block.speech >= SURE && block.level_db.is_finite())
        .map(|block| block.level_db)
        .collect();
    let Some(middle) = median(&speaking) else {
        return heard.iter().map(|block| block.speech).collect();
    };
    heard
        .iter()
        .map(|block| {
            if block.level_db.is_finite() {
                block.speech * logistic((block.level_db - middle) / LEVEL_DB)
            } else {
                0.0
            }
        })
        .collect()
}

/// What each of `blocks` blocks shows of an angle: what it showed where it was looked at, else
/// what the nearest block before it that was looked at showed, else the nearest after; none
/// where no block was looked at.
#[must_use]
pub fn carried(seen: &[Option<Seen>], blocks: usize) -> Vec<Option<Seen>> {
    let mut carried = Vec::with_capacity(blocks);
    let mut last = None;
    for block in 0..blocks {
        if let Some(Some(here)) = seen.get(block) {
            last = Some(*here);
        }
        carried.push(last);
    }
    // The blocks before the first that was looked at take what it showed.
    let first = seen.iter().take(blocks).flatten().next().copied();
    for block in &mut carried {
        if block.is_some() {
            break;
        }
        *block = first;
    }
    carried
}

/// How much the largest face of an angle moves its lips at each of `blocks` blocks: the
/// deviation of its lips' gap over the blocks within [`REACH`] of it that were looked at and
/// found a mesh (two at least), over [`MOUTH_SPAN`], at most 1; 0 where there are fewer.
#[must_use]
pub fn mouths(seen: &[Option<Seen>], blocks: usize) -> Vec<f64> {
    (0..blocks)
        .map(|block| {
            let from = block.saturating_sub(REACH);
            let to = (block + REACH + 1).min(seen.len());
            let gaps: Vec<f64> = seen
                .get(from..to)
                .unwrap_or_default()
                .iter()
                .filter_map(|looked| looked.and_then(|shown| shown.gap))
                .filter(|gap| gap.is_finite())
                .collect();
            if gaps.len() < 2 {
                return 0.0;
            }
            let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
            let spread =
                gaps.iter().map(|gap| (gap - mean).powi(2)).sum::<f64>() / gaps.len() as f64;
            (spread.sqrt() / MOUTH_SPAN).min(1.0)
        })
        .collect()
}

/// How close an angle is at each of `blocks` blocks: the height of its largest face over
/// [`CLOSE`], at most 1, as [`carried`] gives what it showed; 0 where nothing was looked at.
#[must_use]
pub fn closeness(seen: &[Option<Seen>], blocks: usize) -> Vec<f64> {
    carried(seen, blocks)
        .into_iter()
        .map(|shown| shown.map_or(0.0, |seen| (seen.largest / CLOSE).clamp(0.0, 1.0)))
        .collect()
}

/// Whether what an angle showed is a wide shot (§13.7): two faces or more, or a largest face
/// below [`WIDE_FACE`] of the picture's height, no face at all among them, since `BlazeFace`
/// finds no face further than about 5 m and a wide angle is told by the lack of a large face
/// as much as by small faces found.
#[must_use]
pub fn is_wide(seen: &Seen) -> bool {
    seen.faces >= 2 || seen.largest < WIDE_FACE
}

/// Which angles are wide: those that `wide` names; and with `auto_wide`, unless the analysis is
/// fast, those that show a wide shot at more than half of the blocks that they were looked at.
/// None where that would be every angle, for then none is a close one to cut away from.
#[must_use]
pub fn wide_angles(measured: &[Measured], settings: &Settings) -> Vec<bool> {
    let mut wide: Vec<bool> = (0..measured.len())
        .map(|angle| settings.wide.contains(&angle))
        .collect();
    if settings.auto_wide && !settings.fast {
        for (angle, one) in measured.iter().enumerate() {
            let looked: Vec<&Seen> = one.seen.iter().flatten().collect();
            let shown_wide = looked.iter().filter(|seen| is_wide(seen)).count();
            if !looked.is_empty() && shown_wide * 2 > looked.len() {
                wide[angle] = true;
            }
        }
    }
    if wide.iter().all(|is| *is) {
        let manual: Vec<bool> = (0..measured.len())
            .map(|i| settings.wide.contains(&i))
            .collect();
        if manual.contains(&false) {
            return manual;
        }
        return vec![false; measured.len()];
    }
    wide
}

/// The angle that hears each speaker best: of each speaker of `speakers` (the speaker of the
/// words at each block, by their number, below `count`), the angle whose voice over the blocks
/// that they speak at is the most; none for a speaker heard by none.
#[must_use]
pub fn speaker_angles(
    voices: &[Vec<f64>],
    speakers: &[Option<usize>],
    count: usize,
) -> Vec<Option<usize>> {
    let mut heard = vec![vec![0.0_f64; voices.len()]; count];
    for (block, speaker) in speakers.iter().enumerate() {
        let Some(speaker) = *speaker else {
            continue;
        };
        let Some(sums) = heard.get_mut(speaker) else {
            continue;
        };
        for (sum, voice) in sums.iter_mut().zip(voices) {
            *sum += voice.get(block).copied().unwrap_or(0.0);
        }
    }
    heard
        .iter()
        .map(|sums| {
            let mut best: Option<(usize, f64)> = None;
            for (angle, &sum) in sums.iter().enumerate() {
                if sum > 0.0 && best.is_none_or(|(_, most)| sum > most) {
                    best = Some((angle, sum));
                }
            }
            best.map(|(angle, _)| angle)
        })
        .collect()
}

/// What showing each angle at each block is worth (§13.7): its [`voice`], with [`SPEAKER`] more
/// where the speaker of the transcripts at the block is one that it hears best; unless the
/// analysis is fast, times one half and half its [`closeness`], times one and [`MOUTH`] times
/// its [`mouths`]; each angle's worth then moved later by the Edit Change Delay, so that the
/// angle changes that long after the speaker does. As many blocks as the angle that hears the
/// most of them.
#[must_use]
pub fn scores(
    measured: &[Measured],
    speakers: &[Option<usize>],
    settings: &Settings,
) -> Vec<Vec<f64>> {
    let blocks = measured
        .iter()
        .map(|one| one.heard.len())
        .max()
        .unwrap_or(0);
    let voices: Vec<Vec<f64>> = measured
        .iter()
        .map(|one| {
            let mut heard = voice(&one.heard);
            heard.resize(blocks, 0.0);
            heard
        })
        .collect();
    let count = speakers.iter().flatten().max().map_or(0, |most| most + 1);
    let heard_by = speaker_angles(&voices, speakers, count);
    let delay = blocks_of(settings.delay_s);
    measured
        .iter()
        .zip(&voices)
        .enumerate()
        .map(|(angle, (one, heard))| {
            let close = closeness(&one.seen, blocks);
            let moving = mouths(&one.seen, blocks);
            let values: Vec<f64> = (0..blocks)
                .map(|block| {
                    let mut value = heard[block];
                    let speaker = speakers.get(block).copied().flatten();
                    if speaker.is_some_and(|speaker| heard_by.get(speaker) == Some(&Some(angle))) {
                        value += SPEAKER;
                    }
                    if !settings.fast {
                        value *= (0.5 + 0.5 * close[block]) * (1.0 + MOUTH * moving[block]);
                    }
                    value
                })
                .collect();
            delayed(&values, delay)
        })
        .collect()
}

/// `values` moved `by` blocks later: each block takes the value of the block `by` before it, the
/// first blocks that of the first.
#[must_use]
pub fn delayed(values: &[f64], by: usize) -> Vec<f64> {
    (0..values.len())
        .map(|block| values[block.saturating_sub(by)])
        .collect()
}

/// The blocks where a wide shot is wanted, of `blocks` blocks: with `wide_at_ends` the first and
/// the last [`WIDE_LEAST_S`]; with `wide_in_silence` each run of more than [`SILENCE_S`] where no
/// angle's VAD is [`SURE`]; and in each stretch of the Wide Angle Frequency that has none yet,
/// the quietest [`WIDE_LEAST_S`] of it, made as long as [`WIDE_MOST_S`] while it stays quiet.
#[must_use]
pub fn wanted_wide(measured: &[Measured], blocks: usize, settings: &Settings) -> Vec<bool> {
    let mut wanted = vec![false; blocks];
    let speech: Vec<f64> = (0..blocks)
        .map(|block| {
            measured
                .iter()
                .map(|one| one.heard.get(block).map_or(0.0, |heard| heard.speech))
                .fold(0.0, f64::max)
        })
        .collect();
    let least = blocks_of(WIDE_LEAST_S).min(blocks);
    if settings.wide_at_ends {
        wanted[..least].fill(true);
        wanted[blocks - least..].fill(true);
    }
    if settings.wide_in_silence {
        let longest = blocks_of(SILENCE_S);
        let mut start = 0;
        while start < blocks {
            let quiet = speech[start..]
                .iter()
                .take_while(|level| **level < SURE)
                .count();
            if quiet > longest {
                wanted[start..start + quiet].fill(true);
            }
            start += quiet.max(1);
        }
    }
    let every = blocks_of(settings.wide_frequency.every_s()).max(1);
    let most = blocks_of(WIDE_MOST_S);
    let mut start = 0;
    while start < blocks {
        let end = (start + every).min(blocks);
        if least > 0 && end - start >= least && !wanted[start..end].contains(&true) {
            let at = start + quietest(&speech[start..end], least);
            let mut stop = at + least;
            while stop < end && stop - at < most && speech[stop] < SURE {
                stop += 1;
            }
            wanted[at..stop].fill(true);
        }
        start = end;
    }
    wanted
}

/// Where in `speech` the `length` blocks of least speech in all begin (the first of such).
fn quietest(speech: &[f64], length: usize) -> usize {
    if length == 0 || speech.len() < length {
        return 0;
    }
    let mut sum: f64 = speech[..length].iter().sum();
    let (mut best, mut least) = (0, sum);
    for start in 1..=speech.len() - length {
        sum += speech[start + length - 1] - speech[start - 1];
        if sum < least - 1e-12 {
            (best, least) = (start, sum);
        }
    }
    best
}

/// What showing `angle` at `block` is worth to the dynamic programme: a wide angle
/// [`WIDE_WORTH`] where a wide shot is wanted and nothing elsewhere; any other its score.
fn worth(scores: &[Vec<f64>], wide: &[bool], wanted: &[bool], angle: usize, block: usize) -> f64 {
    if wide.get(angle).copied().unwrap_or(false) {
        if wanted.get(block).copied().unwrap_or(false) {
            WIDE_WORTH
        } else {
            0.0
        }
    } else {
        scores
            .get(angle)
            .and_then(|row| row.get(block))
            .copied()
            .unwrap_or(0.0)
    }
}

/// The angle of each block that is worth the most in all (`scores` of the close angles, wide
/// angles [`WIDE_WORTH`] where `wanted` and nothing elsewhere), less [`SWITCH`] for each change,
/// where every run of one angle, the first and the last among them, lasts at least `least`
/// blocks (the whole where there are fewer). A dynamic programme over each angle and how long
/// it has been shown (counted up to `least`); of two ways worth as much, the one of the lower
/// angle.
#[must_use]
pub fn choose(scores: &[Vec<f64>], wide: &[bool], wanted: &[bool], least: usize) -> Vec<usize> {
    let angles = scores.len();
    let blocks = scores.iter().map(Vec::len).max().unwrap_or(0);
    if angles == 0 || blocks == 0 {
        return Vec::new();
    }
    let long = least.max(1);
    // The worth of the best way to each angle having been shown for r blocks (r - 1 at its
    // place: r from 1 to `long`, the last for `long` or more).
    let mut value = vec![vec![f64::NEG_INFINITY; long]; angles];
    for (angle, row) in value.iter_mut().enumerate() {
        row[0] = worth(scores, wide, wanted, angle, 0);
    }
    // For each block, the angle that a run beginning there came from, and whether the angle
    // shown `long` blocks or more was shown so long already at the block before.
    let mut from = vec![vec![0_usize; angles]; blocks];
    let mut kept = vec![vec![false; angles]; blocks];
    for block in 1..blocks {
        let mut next = vec![vec![f64::NEG_INFINITY; long]; angles];
        for angle in 0..angles {
            let here = worth(scores, wide, wanted, angle, block);
            // A run begins: from the end of a run of another (or, with runs of one block, of
            // this one).
            let mut best = (f64::NEG_INFINITY, 0);
            for (other, row) in value.iter().enumerate() {
                if long > 1 && other == angle {
                    continue;
                }
                let cost = if other == angle { 0.0 } else { SWITCH };
                let way = row[long - 1] - cost;
                if way > best.0 {
                    best = (way, other);
                }
            }
            next[angle][0] = best.0 + here;
            from[block][angle] = best.1;
            if long > 1 {
                for run in 1..long - 1 {
                    next[angle][run] = value[angle][run - 1] + here;
                }
                let (going, longer) = (value[angle][long - 2], value[angle][long - 1]);
                kept[block][angle] = longer >= going;
                next[angle][long - 1] = going.max(longer) + here;
            }
        }
        value = next;
    }
    // The last run lasts `long` blocks at least, or is the whole.
    let end = long.min(blocks) - 1;
    let mut angle = 0;
    for (other, row) in value.iter().enumerate() {
        if row[end] > value[angle][end] {
            angle = other;
        }
    }
    let mut run = end;
    let mut choice = vec![0; blocks];
    for block in (0..blocks).rev() {
        choice[block] = angle;
        if block == 0 {
            break;
        }
        if run == 0 {
            angle = from[block][angle];
            run = long - 1;
        } else if run == long - 1 {
            if !kept[block][angle] {
                run -= 1;
            }
        } else {
            run -= 1;
        }
    }
    choice
}

/// The runs of one angle of `choice`, in order.
#[must_use]
pub fn segments(choice: &[usize]) -> Vec<Segment> {
    let mut runs: Vec<Segment> = Vec::new();
    for (block, &angle) in choice.iter().enumerate() {
        if let Some(run) = runs.last_mut().filter(|run| run.angle == angle) {
            run.to = block + 1;
        } else {
            runs.push(Segment {
                from: block,
                to: block + 1,
                angle,
            });
        }
    }
    runs
}

/// What `SmartSwitch` makes of the angles measured (each as its place in the table of angles),
/// the speakers of the transcripts at each block (by their number; none where none speaks or
/// there is no transcript) and the settings: the runs of each angle, covering every block that
/// an angle was heard at.
#[must_use]
pub fn plan(
    measured: &[Measured],
    speakers: &[Option<usize>],
    settings: &Settings,
) -> Vec<Segment> {
    plan_available(measured, speakers, settings, &[])
}

/// Restrict automatic cuts to the pictures actually present on each angle.
#[must_use]
pub fn plan_available(
    measured: &[Measured],
    speakers: &[Option<usize>],
    settings: &Settings,
    pictures: &[Vec<bool>],
) -> Vec<Segment> {
    let worths = scores(measured, speakers, settings);
    let blocks = worths.iter().map(Vec::len).max().unwrap_or(0);
    let wide = wide_angles(measured, settings);
    let wanted = if wide.contains(&true) {
        wanted_wide(measured, blocks, settings)
    } else {
        vec![false; blocks]
    };
    let least = blocks_of(settings.min_edit_s).max(1);
    let available = |angle: usize, block: usize| {
        pictures
            .get(angle)
            .and_then(|row| row.get(block))
            .copied()
            .unwrap_or(true)
    };
    let values: Vec<Vec<_>> = (0..worths.len())
        .map(|angle| {
            (0..blocks)
                .map(|block| {
                    if available(angle, block) {
                        worth(&worths, &wide, &wanted, angle, block)
                    } else {
                        -1.0e6
                    }
                })
                .collect()
        })
        .collect();
    let mut chosen = choose(&values, &[], &[], least);
    // A physical gap takes precedence over the preferred minimum edit length.
    for (block, active) in chosen.iter_mut().enumerate() {
        if !available(*active, block) {
            if let Some(best) = (0..values.len())
                .filter(|i| available(*i, block))
                .max_by(|a, b| values[*a][block].total_cmp(&values[*b][block]))
            {
                *active = best;
            }
        }
    }
    segments(&chosen)
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "the tests compare values that floats hold exactly"
)]
mod tests {
    //! Bounds worked out by hand, not run yet:
    //!
    //! | test | bound | worked out |
    //! |---|---|---|
    //! | the delay | the cut at block 55 exactly | the worths change at block 50 + 5, a step that a cut at another block loses on |
    //! | wide shots | one in each 10 s, 3 to 6 s long | 60 s of speech, the quietest 3 s of each 10 s |
    //! | a mouth | the angle whose lips move wins | a deviation of 0.03 over 0.02 is fully moving: the worth doubled |

    use super::*;

    /// An angle that hears speech at a level of `level_db` in each block, with a VAD of 1 where
    /// the level is above -60 dB and 0 elsewhere.
    fn hearing(levels: &[f64]) -> Measured {
        Measured {
            heard: levels
                .iter()
                .map(|&level_db| Heard {
                    speech: if level_db > -60.0 { 1.0 } else { 0.0 },
                    level_db,
                })
                .collect(),
            seen: vec![None; levels.len()],
        }
    }

    /// `count` blocks of `level` dB.
    fn steady(level: f64, count: usize) -> Vec<f64> {
        vec![level; count]
    }

    /// Settings with no wide shots, of `min_edit_s` and `delay_s`, fast.
    fn plain(min_edit_s: f64, delay_s: f64) -> Settings {
        Settings {
            min_edit_s,
            delay_s,
            auto_wide: false,
            wide_at_ends: false,
            wide_in_silence: false,
            fast: true,
            ..Settings::default()
        }
    }

    /// Two angles, each of whose microphones hears its own speaker loud and the other's soft:
    /// the first speaks for `first` blocks, the second for `second`.
    fn two_speakers(first: usize, second: usize) -> [Measured; 2] {
        let loud = |count| steady(-20.0, count);
        let soft = |count| steady(-35.0, count);
        let a: Vec<f64> = loud(first).into_iter().chain(soft(second)).collect();
        let b: Vec<f64> = soft(first).into_iter().chain(loud(second)).collect();
        [hearing(&a), hearing(&b)]
    }

    #[test]
    fn the_settings_are_read_with_their_defaults_and_refused_out_of_bounds() {
        let read: Settings =
            serde_json::from_str(r#"{"min_edit_s": 3.0, "switch": "both"}"#).expect("settings");
        assert_eq!(read.min_edit_s, 3.0);
        assert_eq!(read.switch, Which::Both);
        assert_eq!(read.delay_s, 0.5);
        assert_eq!(read.wide_frequency, Frequency::Medium);
        assert!(serde_json::from_str::<Settings>(r#"{"loud": true}"#).is_err());
        assert_eq!(Settings::default().check(2), Ok(()));
        let short = Settings {
            min_edit_s: 0.0,
            ..Settings::default()
        };
        assert_ne!(short.check(2), Ok(()));
        let far = Settings {
            wide: vec![2],
            ..Settings::default()
        };
        assert_ne!(far.check(2), Ok(()));
    }

    #[test]
    fn the_angle_whose_speaker_is_loudest_above_its_median_is_shown() {
        let angles = two_speakers(50, 50);
        let voices = [voice(&angles[0].heard), voice(&angles[1].heard)];
        assert!(voices[0][10] > voices[1][10] && voices[1][80] > voices[0][80]);
        let made = plan(&angles, &[], &plain(2.0, 0.0));
        assert_eq!(
            made,
            [
                Segment {
                    from: 0,
                    to: 50,
                    angle: 0
                },
                Segment {
                    from: 50,
                    to: 100,
                    angle: 1
                }
            ]
        );
    }

    #[test]
    fn a_change_of_speaker_is_followed_after_the_delay() {
        let angles = two_speakers(50, 50);
        let made = plan(&angles, &[], &plain(2.0, 0.5));
        assert_eq!(made.len(), 2);
        assert_eq!(made[1].from, 55);
    }

    #[test]
    fn no_edit_is_shorter_than_the_least_length() {
        // The speaker changes every half second.
        let mut levels = [Vec::new(), Vec::new()];
        for turn in 0..20 {
            let (loud, soft) = if turn % 2 == 0 { (0, 1) } else { (1, 0) };
            levels[loud].extend(steady(-20.0, 5));
            levels[soft].extend(steady(-35.0, 5));
        }
        let angles = [hearing(&levels[0]), hearing(&levels[1])];
        let made = plan(&angles, &[], &plain(2.0, 0.0));
        assert!(made.iter().all(|run| run.to - run.from >= 20), "{made:?}");
        assert_eq!(made.last().map(|run| run.to), Some(100));
    }

    #[test]
    fn the_ends_and_a_silence_of_more_than_two_seconds_show_the_wide_angle() {
        // 4 s of the first speaker, 3 s of silence, 4 s of the second; the third angle is wide.
        let speaking = |a: f64, b: f64| -> Vec<f64> {
            steady(a, 40)
                .into_iter()
                .chain(steady(-90.0, 30))
                .chain(steady(b, 40))
                .collect()
        };
        let angles = [
            hearing(&speaking(-20.0, -35.0)),
            hearing(&speaking(-35.0, -20.0)),
            hearing(&speaking(-30.0, -30.0)),
        ];
        let settings = Settings {
            wide: vec![2],
            auto_wide: false,
            wide_frequency: Frequency::Low,
            ..plain(1.0, 0.0)
        };
        let made = plan(
            &angles,
            &[],
            &Settings {
                wide_at_ends: true,
                wide_in_silence: true,
                ..settings
            },
        );
        let angle_at = |block: usize| {
            made.iter()
                .find(|run| run.from <= block && block < run.to)
                .map(|run| run.angle)
        };
        assert_eq!(angle_at(0), Some(2));
        assert_eq!(angle_at(109), Some(2));
        assert_eq!(angle_at(55), Some(2));
        assert_eq!(angle_at(35), Some(0));
        assert_eq!(angle_at(75), Some(1));
    }

    #[test]
    fn wide_shots_are_put_in_at_the_frequency_for_three_to_six_seconds() {
        // A minute of the first speaker alone; the second angle is wide.
        let angles = [hearing(&steady(-20.0, 600)), hearing(&steady(-30.0, 600))];
        let settings = Settings {
            wide: vec![1],
            auto_wide: false,
            wide_frequency: Frequency::High,
            ..plain(2.0, 0.0)
        };
        let made = plan(&angles, &[], &settings);
        let wide: Vec<&Segment> = made.iter().filter(|run| run.angle == 1).collect();
        assert_eq!(wide.len(), 6, "{made:?}");
        for (period, run) in wide.iter().enumerate() {
            assert!((30..=60).contains(&(run.to - run.from)), "{run:?}");
            assert!(
                run.from >= period * 100 && run.to <= (period + 1) * 100,
                "{run:?}"
            );
        }
    }

    #[test]
    fn an_angle_that_shows_two_faces_or_a_small_one_is_wide() {
        assert!(is_wide(&Seen {
            faces: 2,
            largest: 0.4,
            gap: None
        }));
        assert!(is_wide(&Seen {
            faces: 1,
            largest: 0.1,
            gap: None
        }));
        assert!(is_wide(&Seen::default()));
        assert!(!is_wide(&Seen {
            faces: 1,
            largest: 0.3,
            gap: None
        }));
        let close = Seen {
            faces: 1,
            largest: 0.4,
            gap: Some(0.0),
        };
        let far = Seen {
            faces: 3,
            largest: 0.05,
            gap: None,
        };
        let measured = [
            Measured {
                heard: Vec::new(),
                seen: vec![Some(close), None, Some(close)],
            },
            Measured {
                heard: Vec::new(),
                seen: vec![Some(far), None, Some(far)],
            },
        ];
        let settings = Settings::default();
        assert_eq!(wide_angles(&measured, &settings), [false, true]);
        // Every angle wide: none is.
        let both = [measured[1].clone(), measured[1].clone()];
        assert_eq!(wide_angles(&both, &settings), [false, false]);
    }

    #[test]
    fn of_angles_that_hear_alike_the_one_whose_lips_move_is_shown() {
        // One microphone heard by both: the second angle's face moves its lips.
        let levels = steady(-20.0, 60);
        let still = Seen {
            faces: 1,
            largest: 0.4,
            gap: Some(0.05),
        };
        let looked = |moving: bool| -> Vec<Option<Seen>> {
            (0..60)
                .map(|block| {
                    let gap = if moving && block % 4 == 0 { 0.11 } else { 0.05 };
                    (block % 2 == 0).then_some(Seen {
                        gap: Some(gap),
                        ..still
                    })
                })
                .collect()
        };
        let angles = [
            Measured {
                seen: looked(false),
                ..hearing(&levels)
            },
            Measured {
                seen: looked(true),
                ..hearing(&levels)
            },
        ];
        let settings = Settings {
            fast: false,
            ..plain(1.0, 0.0)
        };
        let made = plan(&angles, &[], &settings);
        assert_eq!(made.iter().map(|run| run.angle).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn a_speaker_of_the_transcripts_adds_to_the_angle_that_hears_them_best() {
        let voices = [vec![0.9, 0.9, 0.1, 0.1], vec![0.2, 0.2, 0.8, 0.8]];
        let speakers = [Some(0), Some(0), Some(1), None];
        assert_eq!(speaker_angles(&voices, &speakers, 2), [Some(0), Some(1)]);
        assert_eq!(speaker_angles(&voices, &[None; 4], 1), [None]);
    }

    #[test]
    fn the_runs_of_a_choice_cover_it_in_order() {
        assert_eq!(
            segments(&[0, 0, 1, 1, 1, 0]),
            [
                Segment {
                    from: 0,
                    to: 2,
                    angle: 0
                },
                Segment {
                    from: 2,
                    to: 5,
                    angle: 1
                },
                Segment {
                    from: 5,
                    to: 6,
                    angle: 0
                }
            ]
        );
        assert_eq!(segments(&[]), [] as [Segment; 0]);
        assert_eq!(delayed(&[1.0, 2.0, 3.0, 4.0], 2), [1.0, 1.0, 1.0, 2.0]);
        assert_eq!(blocks_of(2.0), 20);
        assert_eq!(blocks_of(-1.0), 0);
    }
}
