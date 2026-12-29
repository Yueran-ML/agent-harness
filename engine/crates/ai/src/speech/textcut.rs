//! Text-based editing of a timeline (video spec §12.4, Reference Manual 20, pp. 857–861): the
//! words that a timeline plays, at its frames, and the frames that cutting some of them takes
//! out of it. The rules are those of the agent's `textcut.py` and `story.py`, counted as the
//! engine counts where a clip reads its media ([`clavilux_model::span`]).
//!
//! # The words of a clip
//!
//! A clip of media plays the words of its media's transcript whose middle it shows: the middle
//! lies from the lowest place of its media that a frame of the clip shows to where the highest
//! one ends ([`clavilux_model::span::shown`]). So a word that a blade cuts through is a word of
//! the clip that plays its middle only, and a word that a trim leaves only its head or its tail
//! of is a word of no clip. Its frames are those of the clip whose place in the media
//! ([`clavilux_model::span::Reading::tick`]) lies within the word, from its start to its end:
//! at the speed of the clip and in its direction, or along its speed points the first time that
//! their path comes by the word, with the frames of a freeze that holds a picture of it. A word
//! that the place of no frame lies within, as one shorter than a frame at a high speed, is told
//! at the frame where its frames would begin, and lasts no frame.
//!
//! Read the audible tracks unless particular tracks were named. Nested audio follows the
//! mixer's source selection. A clip whose source has no transcript is pending. Simultaneous
//! dialogue is kept in clip order, with each clip's words in time order.
//!
//! # Where a cut falls
//!
//! The words chosen of a clip are cut in runs of words that follow each other among the words of
//! the clip, in the order of their frames; words struck out of the transcript (`deleted`) that
//! lie between two words chosen are cut with them. A run is cut from the end of the word that
//! stays before it, and [`LEAD_US`] more, to the start of the word that stays after it, less as
//! much: a little of the pause is left beside each word that stays. Where the words follow each
//! other more closely, the cut keeps the words that stay whole and takes the run's own words. A
//! silence of the transcript is a pause: one chosen between two words that stay is cut but for
//! [`LEAD_US`] beside each of them, and one that stays is left whole. A run at the start of a
//! clip's words is cut from its first word, and one at their end to the end of its last.
//!
//! The ranges of all the clips are put in order, those that meet or overlap made one, and two
//! between which there is a pause shorter than [`JOIN_US`] with no word that stays in it are
//! joined over it, so that two cuts leave no breath of a few frames between them. The lead and
//! the pause are counted in frames of the timeline, the lead rounded to the nearest frame.

use std::collections::BTreeMap;
use std::sync::Arc;

use clavilux_model::project::{Clip, Id, Media, Project, Timeline, Track, TrackKind};
use clavilux_model::resolve;
use clavilux_model::retime::SignedSpeed;
use clavilux_model::span::{self, Reading};
use clavilux_model::time::Rate;
use clavilux_model::transcript::Transcript;
use serde::Serialize;

/// The pause kept beside a word that stays where the words beside it are cut: `LEAD_US` of the
/// agent's `transcript.py`.
pub const LEAD_US: i64 = 120_000;

/// The pause between two cuts, with no word that stays in it, below which they are joined into
/// one: `PAUSE_LEAST_US` of the agent's `transcript.py`.
pub const JOIN_US: i64 = 300_000;

/// Microseconds in a second.
const US: i128 = 1_000_000;

/// A word as a timeline plays it (video spec §12.4): written by `timeline.transcript` with its
/// flags only where they are set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TimedWord {
    /// The clip that plays it.
    pub clip: Id,
    /// The track of the clip.
    pub track: Id,
    /// The media of the clip.
    pub media: Id,
    /// Its place among the words of the transcript of the media.
    pub word: u32,
    /// The first frame of the timeline that shows it.
    pub from: i64,
    /// The frame after the last that shows it; `from` where no frame does.
    pub to: i64,
    /// As shown, punctuation attached; empty for a silence.
    pub text: String,
    /// Written joined to the word before it, with no space.
    #[serde(skip_serializing_if = "is_false")]
    pub joined: bool,
    /// A pause, shown as "(...)".
    #[serde(skip_serializing_if = "is_false")]
    pub silence: bool,
    /// Struck out of the transcript.
    #[serde(skip_serializing_if = "is_false")]
    pub deleted: bool,
    /// Its speaker: an id of the project's speakers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<Id>,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

/// The words that `timeline` plays, of the clips of `tracks` (of every track of sound that is
/// on, where none are named), within the frames `range` (`[from, to)`) where one is given, in
/// the order of the timeline; and the clips whose media has no transcript (`transcript_of`
/// gives none), in the order of their tracks and of their starts. See the module.
#[must_use]
pub fn timeline_words(
    project: &Project,
    timeline: &Timeline,
    tracks: Option<&[Id]>,
    range: Option<(i64, i64)>,
    transcript_of: &dyn Fn(&Media) -> Option<Arc<Transcript>>,
) -> (Vec<TimedWord>, Vec<Id>) {
    let mut found: Vec<(usize, TimedWord)> = Vec::new();
    let mut pending = Vec::new();
    let mut nested = BTreeMap::<String, Vec<resolve::AudioPiece>>::new();
    if timeline
        .tracks
        .iter()
        .any(|track| track.clips.iter().any(|c| c.nested().is_some()))
    {
        let sample = |frame| resolve::samples_at(frame, timeline.rate, timeline.sample_rate);
        let (from, to) = range.unwrap_or((0, resolve::duration(timeline)));
        for piece in resolve::sources_between(timeline, project, sample(from), sample(to)) {
            if let Some(outer) = &piece.outer {
                nested.entry(outer.clip.clone()).or_default().push(piece);
            }
        }
    }
    for (place, track) in timeline.tracks.iter().enumerate() {
        if !read(timeline, track, tracks) {
            continue;
        }
        for clip in &track.clips {
            if !clip.enabled || !meets(clip.start, clip.end(), range) {
                continue;
            }
            if let Some(pieces) = nested.get(&clip.id) {
                for piece in pieces {
                    let Some(media) = project.media.iter().find(|m| m.id == piece.media) else {
                        continue;
                    };
                    let Some(transcript) = transcript_of(media) else {
                        if !pending.contains(&clip.id) {
                            pending.push(clip.id.clone());
                        }
                        continue;
                    };
                    for word in nested_words(project, timeline, piece, &transcript) {
                        found.push((place, word));
                    }
                }
                continue;
            }
            let Some(media) = media_of(project, clip) else {
                continue;
            };
            let Some(transcript) = transcript_of(media) else {
                pending.push(clip.id.clone());
                continue;
            };
            for word in clip_words(clip, &track.id, &transcript, timeline.rate) {
                if meets(word.from, word.to.max(word.from.saturating_add(1)), range) {
                    found.push((place, word));
                }
            }
        }
    }
    found.sort_by_key(|(place, word)| (word.from, *place, word.to, word.word));
    if tracks.is_none() {
        // Two mono tracks of the same recording have the same source words and timing.
        // Keep the first occurrence. Explicit track selection retains their edit identities.
        let mut seen = std::collections::BTreeSet::new();
        found.retain(|(_, w)| seen.insert((w.media.clone(), w.word, w.from, w.to)));
        let mut starts = BTreeMap::new();
        for (_, word) in &found {
            starts.entry(word.clip.clone()).or_insert(word.from);
        }
        found.sort_by_key(|(place, word)| (starts[&word.clip], *place));
    }
    (found.into_iter().map(|(_, word)| word).collect(), pending)
}

/// Project the words of a nested recording back onto the containing clip. The mixer
/// already resolved the selected angle and accumulated sample offsets through every nest.
fn nested_words(
    project: &Project,
    timeline: &Timeline,
    piece: &resolve::AudioPiece,
    transcript: &Transcript,
) -> Vec<TimedWord> {
    let Some(outer) = &piece.outer else {
        return Vec::new();
    };
    let Some(inner) = project.timelines.iter().find(|t| t.id == outer.timeline) else {
        return Vec::new();
    };
    let Some(source) = inner
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .find(|c| c.id == piece.clip)
    else {
        return Vec::new();
    };
    let sample =
        |at| resolve::samples_at(at, inner.rate, inner.sample_rate).saturating_add(outer.shift);
    let frame = |at: i64| {
        let units = i128::from(timeline.rate.den) * i128::from(timeline.sample_rate);
        i64::try_from(
            (i128::from(at) * i128::from(timeline.rate.num) + units / 2).div_euclid(units),
        )
        .unwrap_or(i64::MAX)
    };
    clip_words(source, &piece.track, transcript, inner.rate)
        .into_iter()
        .filter_map(|mut word| {
            let start = sample(word.from);
            let end = sample(word.to);
            if start >= piece.to || end.max(start.saturating_add(1)) <= piece.from {
                return None;
            }
            word.clip.clone_from(&outer.clip);
            word.from = frame(start.max(piece.from));
            word.to = frame(end.min(piece.to)).max(word.from);
            Some(word)
        })
        .collect()
}

/// Whether the clips of `track` are read: a track named, or, where none are, a track of sound
/// that is on. A track of subtitles has no clips.
fn read(timeline: &Timeline, track: &Track, tracks: Option<&[Id]>) -> bool {
    match tracks {
        Some(named) => track.kind != TrackKind::Subtitle && named.contains(&track.id),
        None => resolve::heard(timeline, track),
    }
}

/// Whether the frames `start..end` meet `range`, or there is no range.
fn meets(start: i64, end: i64, range: Option<(i64, i64)>) -> bool {
    range.is_none_or(|(from, to)| start < to && end > from)
}

/// The media that `clip` is cut from, where it is cut from media of `project`.
fn media_of<'a>(project: &'a Project, clip: &Clip) -> Option<&'a Media> {
    let id = clip.media()?;
    project
        .media
        .iter()
        .find(|media| media.id == *id)
        .map(AsRef::as_ref)
}

/// The words of `transcript` that `clip`, on `track`, plays, at the frames of a timeline of
/// `rate`, in the order of the transcript.
fn clip_words(clip: &Clip, track: &str, transcript: &Transcript, rate: Rate) -> Vec<TimedWord> {
    let (Some(places), Some(media)) = (Places::of(clip, rate), clip.media()) else {
        return Vec::new();
    };
    let words = &transcript.words;
    // The words are in the order said, none over another: so are their middles.
    let first = words.partition_point(|word| {
        places.middle_of(word.start_us, word.end_us) == std::cmp::Ordering::Less
    });
    let last = words.partition_point(|word| {
        places.middle_of(word.start_us, word.end_us) != std::cmp::Ordering::Greater
    });
    let scale = places.scale();
    let mut found = Vec::with_capacity(last.saturating_sub(first));
    for (index, word) in words
        .iter()
        .enumerate()
        .skip(first)
        .take(last.saturating_sub(first))
    {
        let low = ticks_up(word.start_us, scale);
        let high = ticks_up(word.end_us.max(word.start_us), scale);
        let (start, after) = places.first_run(low, high);
        found.push(TimedWord {
            clip: clip.id.clone(),
            track: track.to_owned(),
            media: media.clone(),
            word: u32::try_from(index).unwrap_or(u32::MAX),
            from: clip.start.saturating_add(start),
            to: clip.start.saturating_add(after),
            text: word.text.clone(),
            joined: word.joined,
            silence: word.silence,
            deleted: word.deleted,
            speaker: word.speaker.clone(),
        });
    }
    found
}

/// The ticks of `scale` that `us` microseconds are, rounded up: the first place that is at the
/// time or after it, which is the first place whose frame shows the time or a later one.
#[must_use]
pub fn ticks_up(us: i64, scale: u32) -> i64 {
    let whole = i128::from(us) * i128::from(scale);
    let ticks = -(-whole).div_euclid(US);
    i64::try_from(ticks).unwrap_or(if ticks < 0 { i64::MIN } else { i64::MAX })
}

/// The microseconds that `ticks` of `scale` are, rounded down; 0 of a scale of 0.
#[must_use]
pub fn us_down(ticks: i64, scale: u32) -> i64 {
    if scale == 0 {
        return 0;
    }
    let us = (i128::from(ticks) * US).div_euclid(i128::from(scale));
    i64::try_from(us).unwrap_or(if us < 0 { i64::MIN } else { i64::MAX })
}

/// Which way the places of the frames of a stretch of a clip go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Going {
    /// Up the media: a segment, or a clip, that plays forward.
    Up,
    /// Down the media: one that plays backward.
    Down,
    /// Nowhere: a freeze, all of whose frames show one place.
    Still,
}

/// The frames `from..to` of a clip, counted from its first, which go one way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Way {
    from: i64,
    to: i64,
    going: Going,
}

/// How a clip of media shows the places of its media at its frames, as the engine counts them
/// ([`Reading`]): what the words of a clip, and the silences of Remove Silence, are put on its
/// frames by.
#[derive(Clone, Debug)]
pub struct Places {
    reading: Reading,
    /// Its frames in stretches that each go one way: one for a clip of one speed, one for each
    /// segment of its speed points.
    ways: Vec<Way>,
    rate: Rate,
    scale: u32,
    /// The lowest place that a frame shows, in ticks of `scale`.
    lowest: i64,
    /// Where what the frames show ends: the highest place that a frame lasts to.
    end: i64,
}

impl Places {
    /// How `clip` shows its media on a timeline of `rate`. None of a clip that is cut from
    /// nothing, a title or a colour, and of one whose speed points are those of no clip.
    #[must_use]
    pub fn of(clip: &Clip, rate: Rate) -> Option<Places> {
        let begins = clip.source_in()?;
        let shown = span::shown(clip, 0, 0, rate, begins.scale)?;
        let reading = Reading::of(clip);
        let ways = match reading.course() {
            Some(course) => course
                .segments()
                .iter()
                .map(|segment| Way {
                    from: segment.from,
                    to: segment.to,
                    going: going(segment.speed),
                })
                .collect(),
            None => vec![Way {
                from: 0,
                to: clip.length,
                going: if reading.reverse {
                    Going::Down
                } else {
                    Going::Up
                },
            }],
        };
        Some(Places {
            lowest: begins.ticks.saturating_add(shown.first),
            end: begins.ticks.saturating_add(shown.end),
            ways,
            reading,
            rate,
            scale: begins.scale,
        })
    }

    /// The scale that the places are counted in: that of where the clip begins in its media.
    #[must_use]
    pub fn scale(&self) -> u32 {
        self.scale
    }

    /// The lowest place of the media that a frame of the clip shows, and where the highest one
    /// ends, in ticks of [`Places::scale`].
    #[must_use]
    pub fn span(&self) -> (i64, i64) {
        (self.lowest, self.end)
    }

    /// Where the middle of the stretch `start_us..end_us` of the media lies against what the
    /// clip shows: before it (`Less`), in it (`Equal`), or at its end or after it (`Greater`).
    #[must_use]
    pub fn middle_of(&self, start_us: i64, end_us: i64) -> std::cmp::Ordering {
        // Twice the middle, in ticks times microseconds a second: exact.
        let middle = (i128::from(start_us) + i128::from(end_us)) * i128::from(self.scale);
        if middle < i128::from(self.lowest) * 2 * US {
            std::cmp::Ordering::Less
        } else if middle < i128::from(self.end) * 2 * US {
            std::cmp::Ordering::Equal
        } else {
            std::cmp::Ordering::Greater
        }
    }

    /// The place of frame `k` of the clip, counted from its first: [`Reading::tick`].
    fn tick(&self, k: i64) -> i64 {
        self.reading.tick(k, self.rate, self.scale)
    }

    /// The frames of `way` whose place lies from `low` to before `high`, from the first to the
    /// one after the last; the two are the frame where they would begin where there are none.
    fn run(&self, way: Way, low: i64, high: i64) -> (i64, i64) {
        match way.going {
            Going::Up => {
                let first = first_where(way.from, way.to, |k| self.tick(k) >= low);
                let after = first_where(first, way.to, |k| self.tick(k) >= high);
                (first, after)
            }
            Going::Down => {
                let first = first_where(way.from, way.to, |k| self.tick(k) < high);
                let after = first_where(first, way.to, |k| self.tick(k) < low);
                (first, after)
            }
            Going::Still => {
                if way.from < way.to && (low..high).contains(&self.tick(way.from)) {
                    (way.from, way.to)
                } else {
                    (way.to, way.to)
                }
            }
        }
    }

    /// Every run of frames of the clip, counted from its first, whose place lies from `low` to
    /// before `high` (ticks of [`Places::scale`]), in the order of the frames: one for a clip
    /// of one speed, or none, and one for each time that the path of its speed points comes by
    /// the stretch.
    #[must_use]
    pub fn runs(&self, low: i64, high: i64) -> Vec<(i64, i64)> {
        self.ways
            .iter()
            .map(|way| self.run(*way, low, high))
            .filter(|(first, after)| first < after)
            .collect()
    }

    /// The first run of [`Places::runs`]; where there is none, the frame where it would begin,
    /// twice: of a clip with speed points, the first frame in which the place `low` is on show
    /// ([`clavilux_model::retime::Course::frame_of`]).
    #[must_use]
    pub fn first_run(&self, low: i64, high: i64) -> (i64, i64) {
        let mut nowhere = None;
        for way in &self.ways {
            let (first, after) = self.run(*way, low, high);
            if first < after {
                return (first, after);
            }
            nowhere = nowhere.or(Some(first));
        }
        let at = match self.reading.course() {
            Some(course) => course
                .frame_of(
                    low.saturating_sub(self.reading.begins),
                    self.rate,
                    self.scale,
                )
                .unwrap_or(0),
            None => nowhere.unwrap_or(0),
        };
        (at, at)
    }
}

/// Which way a segment of `speed` goes.
fn going(speed: SignedSpeed) -> Going {
    if speed.is_freeze() {
        Going::Still
    } else if speed.is_backward() {
        Going::Down
    } else {
        Going::Up
    }
}

/// The first of the numbers `from..to` that `holds` for, where it holds for every number after
/// one that it holds for; `to` where it holds for none.
fn first_where(from: i64, to: i64, holds: impl Fn(i64) -> bool) -> i64 {
    let (mut low, mut high) = (from, to);
    while low < high {
        let middle = low + (high - low) / 2;
        if holds(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

/// The ranges of frames of the timeline, `[from, to)`, in order, that cutting the words
/// `chosen` takes out: each `(clip, first, last)` names the words `first` to `last`, both in,
/// of the transcript of the media of a clip; `words` are the words of the timeline, as
/// [`timeline_words`] gives them, of a timeline of `rate`. See the module.
#[must_use]
pub fn cut_ranges(words: &[TimedWord], chosen: &[(Id, u32, u32)], rate: Rate) -> Vec<(i64, i64)> {
    let picked = |word: &TimedWord| {
        chosen.iter().any(|(clip, first, last)| {
            let (low, high) = (first.min(last), first.max(last));
            *clip == word.clip && (*low..=*high).contains(&word.word)
        })
    };
    let lead = frames_near(LEAD_US, rate);
    let mut of_clip: BTreeMap<&str, Vec<&TimedWord>> = BTreeMap::new();
    for word in words {
        of_clip.entry(word.clip.as_str()).or_default().push(word);
    }
    let mut ranges = Vec::new();
    for said in of_clip.values_mut() {
        said.sort_by_key(|word| (word.from, word.to, word.word));
        let marks: Vec<bool> = said.iter().map(|word| picked(word)).collect();
        ranges.extend(runs_of(said, &marks, lead));
    }
    let kept: Vec<(i64, i64)> = words
        .iter()
        .filter(|word| !picked(word) && !word.silence && !word.deleted)
        .map(|word| (word.from, word.to.max(word.from.saturating_add(1))))
        .collect();
    joined(&merged(ranges), &kept, rate)
}

/// The ranges that the runs of words chosen of one clip take, `said` its words in the order of
/// their frames and `marks` whether each is chosen.
fn runs_of(said: &[&TimedWord], marks: &[bool], lead: i64) -> Vec<(i64, i64)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < said.len() {
        if !marks[at] {
            at += 1;
            continue;
        }
        // A run goes on over the words struck out that lie between two that are chosen.
        let mut end = at + 1;
        while end < said.len() && (marks[end] || said[end].deleted) {
            end += 1;
        }
        while end > at + 1 && !marks[end - 1] {
            end -= 1;
        }
        let before = said[..at].iter().rev().find(|word| !word.deleted).copied();
        let after = said[end..].iter().find(|word| !word.deleted).copied();
        if let Some(range) = run_range(&said[at..end], before, after, lead) {
            found.push(range);
        }
        at = end;
    }
    found
}

/// The range that a run of words takes, between the word that stays before it and the one
/// after it: `lead` frames of the pause are left beside each.
fn run_range(
    run: &[&TimedWord],
    before: Option<&TimedWord>,
    after: Option<&TimedWord>,
    lead: i64,
) -> Option<(i64, i64)> {
    let from = run.iter().map(|word| word.from).min()?;
    let to = run.iter().map(|word| word.to).max()?;
    let spoken = || run.iter().filter(|word| !word.silence && !word.deleted);
    // Where what is said of the run begins and ends: a run of silences alone is all pause.
    let head = spoken().map(|word| word.from).min().unwrap_or(to);
    let tail = spoken().map(|word| word.to).max().unwrap_or(from);
    let start = before.map_or(from, |word| {
        word.to.max(word.to.saturating_add(lead).min(head))
    });
    let end = after.map_or(to, |word| {
        word.from.min(word.from.saturating_sub(lead).max(tail))
    });
    (start < end).then_some((start, end))
}

/// The ranges in order, those that meet or overlap made one.
#[must_use]
pub fn merged(mut ranges: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    ranges.retain(|(from, to)| from < to);
    ranges.sort_unstable();
    let mut joined: Vec<(i64, i64)> = Vec::with_capacity(ranges.len());
    for (from, to) in ranges {
        match joined.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => joined.push((from, to)),
        }
    }
    joined
}

/// `ranges`, in order and apart, with each two made one where the pause between them is shorter
/// than [`JOIN_US`] at `rate` and no word of `kept` lies in it.
fn joined(ranges: &[(i64, i64)], kept: &[(i64, i64)], rate: Rate) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(ranges.len());
    for &(from, to) in ranges {
        if let Some(last) = out.last_mut() {
            let pause = from.saturating_sub(last.1);
            let held = kept
                .iter()
                .any(|&(start, end)| start < from && end > last.1);
            if shorter(pause, JOIN_US, rate) && !held {
                last.1 = to;
                continue;
            }
        }
        out.push((from, to));
    }
    out
}

/// The frames of `rate` nearest to `us` microseconds.
#[must_use]
pub fn frames_near(us: i64, rate: Rate) -> i64 {
    let num = i128::from(us) * i128::from(rate.num) * 2 + i128::from(rate.den) * US;
    let den = i128::from(rate.den) * US * 2;
    if den == 0 {
        return 0;
    }
    i64::try_from(num.div_euclid(den)).unwrap_or(i64::MAX)
}

/// Whether `frames` frames of `rate` last less than `us` microseconds.
#[must_use]
pub fn shorter(frames: i64, us: i64, rate: Rate) -> bool {
    i128::from(frames) * i128::from(rate.den) * US < i128::from(us) * i128::from(rate.num)
}

#[cfg(test)]
mod tests {
    //! Bounds: none here is a guess; every frame is counted by hand in the comments.

    use super::*;
    use clavilux_model::shared::Shared;
    use clavilux_model::time::{Speed, Time};
    use serde_json::json;

    const PAL: Rate = Rate { num: 25, den: 1 };
    /// The scale of the media of the tests: 512 ticks a frame at 25 frames a second.
    const SCALE: u32 = 12_800;

    fn media(id: &str) -> Media {
        serde_json::from_value(json!({
            "id": id,
            "path": format!("C:/media/{id}.wav"),
            "identity": {"size": 1000, "modified_us": 0, "digest": "d".repeat(64)},
            "facts": {
                "duration": {"ticks": 60 * i64::from(SCALE), "scale": SCALE},
                "video": null,
                "audio": {"rate": 48000, "channels": 1, "codec": "pcm_s16le"},
            },
            "name": format!("{id}.wav"),
            "bin": null,
            "mark_in": null,
            "mark_out": null,
        }))
        .expect("media of the tests")
    }

    /// A transcript of `words`, each its start and its end in seconds and its text; an empty
    /// text is a silence.
    fn transcript(words: &[(f64, f64, &str)]) -> Transcript {
        let said: Vec<serde_json::Value> = words
            .iter()
            .map(|&(start, end, text)| {
                let mut word = json!({
                    "start_us": seconds(start),
                    "end_us": seconds(end),
                    "text": text,
                });
                if text.is_empty() {
                    word["silence"] = json!(true);
                }
                word
            })
            .collect();
        serde_json::from_value(json!({
            "version": 1,
            "kind": "transcript",
            "media": "d".repeat(64),
            "language": "en",
            "engine": "test",
            "words": said,
            "sentences": [[0, words.len()]],
        }))
        .expect("a transcript of the tests")
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "seconds of the tests, whole microseconds"
    )]
    fn seconds(value: f64) -> i64 {
        (value * 1e6).round() as i64
    }

    /// The talk of the agent's tests, with the silence that the engine's transcripts hold
    /// between "cut." and "This".
    fn talk() -> Transcript {
        transcript(&[
            (0.2, 0.5, "Hello,"),
            (0.6, 0.8, "uh"),
            (0.9, 1.3, "today"),
            (1.35, 1.6, "we"),
            (1.65, 2.0, "cut."),
            (2.0, 3.2, ""),
            (3.2, 3.5, "This"),
            (3.55, 3.8, "tool"),
            (3.85, 4.6, "works."),
        ])
    }

    fn at(seconds: i64) -> Time {
        Time {
            ticks: seconds,
            scale: SCALE,
        }
    }

    fn clip(id: &str, media: &str, begins: i64, start: i64, length: i64) -> Clip {
        Clip::of_media(id, media, at(begins), start, length)
    }

    fn timeline(tracks: Vec<Track>) -> Timeline {
        let mut timeline = Timeline::new("t1", "Talk", PAL);
        timeline.tracks = clavilux_model::shared::shared(tracks);
        timeline
    }

    fn project() -> Project {
        let mut project = Project::new();
        project.media.push(Shared::new(media("m1")));
        project.media.push(Shared::new(media("m2")));
        project
    }

    /// The words of `timeline`, the talk being the transcript of `m1` and `m2` having none.
    fn words_of(
        timeline: &Timeline,
        tracks: Option<&[Id]>,
        range: Option<(i64, i64)>,
    ) -> (Vec<TimedWord>, Vec<Id>) {
        let said = Arc::new(talk());
        let of = move |media: &Media| (media.id == "m1").then(|| Arc::clone(&said));
        timeline_words(&project(), timeline, tracks, range, &of)
    }

    /// Each word's text and frames.
    fn frames(words: &[TimedWord]) -> Vec<(&str, i64, i64)> {
        words
            .iter()
            .map(|word| (word.text.as_str(), word.from, word.to))
            .collect()
    }

    fn sound(id: &str, clips: Vec<Clip>) -> Track {
        Track::new(id, TrackKind::Audio).with_clips(clips)
    }

    #[test]
    fn a_clip_plays_its_words_at_the_frames_whose_place_lies_within_them() {
        let timeline = timeline(vec![sound("A1", vec![clip("c1", "m1", 0, 0, 125)])]);
        let (words, pending) = words_of(&timeline, None, None);
        // 0.04 s a frame: "cut." from 1.65 s (frame 41.25, so 42) to 2.0 s (50).
        assert_eq!(
            frames(&words),
            [
                ("Hello,", 5, 13),
                ("uh", 15, 20),
                ("today", 23, 33),
                ("we", 34, 40),
                ("cut.", 42, 50),
                ("", 50, 80),
                ("This", 80, 88),
                ("tool", 89, 95),
                ("works.", 97, 115),
            ]
        );
        assert_eq!(pending, [] as [Id; 0]);
        assert_eq!(
            (words[5].silence, words[5].word, words[0].clip.as_str()),
            (true, 5, "c1")
        );
        assert_eq!(
            (words[0].track.as_str(), words[0].media.as_str()),
            ("A1", "m1")
        );
    }

    #[test]
    fn a_trimmed_clip_plays_the_words_whose_middle_it_shows_from_where_it_begins() {
        // From 1 s of the media, for 2 s, at frame 10.
        let trimmed = clip("c1", "m1", i64::from(SCALE), 10, 50);
        let timeline = timeline(vec![sound("A1", vec![trimmed])]);
        let (words, _) = words_of(&timeline, None, None);
        // "today" (its middle at 1.1 s) is cut at its head: frames 0 to 8 of the clip.
        assert_eq!(
            frames(&words),
            [
                ("today", 10, 18),
                ("we", 19, 25),
                ("cut.", 27, 35),
                ("", 35, 60)
            ]
        );
        assert_eq!(words[0].word, 2);
    }

    #[test]
    fn a_clip_twice_as_fast_plays_its_words_in_half_as_many_frames() {
        let mut fast = clip("c1", "m1", 0, 0, 63);
        fast.speed = Speed { num: 2, den: 1 };
        let timeline = timeline(vec![sound("A1", vec![fast])]);
        let (words, _) = words_of(&timeline, None, None);
        // 1024 ticks a frame: "uh" from 7680 ticks (frame 7.5, so 8) to 10240 (10).
        assert_eq!(
            frames(&words[..4]),
            [
                ("Hello,", 3, 7),
                ("uh", 8, 10),
                ("today", 12, 17),
                ("we", 17, 20)
            ]
        );
    }

    #[test]
    fn a_clip_that_plays_backward_says_its_last_words_first() {
        // From 0.2 s for 2 s, backward: frame k shows 2560 + 512 (49 - k) ticks.
        let mut backward = clip("c1", "m1", 2560, 0, 50);
        backward.reverse = true;
        let timeline = timeline(vec![sound("A1", vec![backward])]);
        let (words, _) = words_of(&timeline, None, None);
        // Forward, "cut." would be frames 37 to 45 of the clip: backward, 50 - 45 to 50 - 37.
        assert_eq!(
            frames(&words),
            [
                ("cut.", 5, 13),
                ("we", 15, 21),
                ("today", 22, 32),
                ("uh", 35, 40),
                ("Hello,", 42, 50),
            ]
        );
    }

    #[test]
    fn a_clip_whose_media_has_no_transcript_is_pending_and_a_clip_of_nothing_is_not_read() {
        let colour = Clip::new(
            "c9",
            clavilux_model::project::Source::Color {
                color: clavilux_model::project::Rgba([0, 0, 0, 255]),
            },
            200,
            10,
        );
        let tracks = vec![
            sound(
                "A1",
                vec![clip("c1", "m1", 0, 0, 125), clip("c2", "m2", 0, 125, 50)],
            ),
            Track::new("V1", TrackKind::Video).with_clips(vec![colour]),
        ];
        let (words, pending) = words_of(&timeline(tracks), None, None);
        assert_eq!(pending, ["c2".to_owned()]);
        assert_eq!(words.len(), 9);
    }

    #[test]
    fn a_track_or_a_clip_that_is_off_is_not_read_unless_the_track_is_named() {
        let mut off = sound("A1", vec![clip("c1", "m1", 0, 0, 125)]);
        off.enabled = false;
        let mut quiet = clip("c2", "m1", 0, 0, 125);
        quiet.enabled = false;
        let timeline = timeline(vec![off, sound("A2", vec![quiet])]);
        assert_eq!(words_of(&timeline, None, None).0.len(), 0);
        let named = ["A1".to_owned()];
        assert_eq!(words_of(&timeline, Some(&named), None).0.len(), 9);
        // A clip that is off is not read on a track named either.
        let both = ["A1".to_owned(), "A2".to_owned()];
        assert_eq!(words_of(&timeline, Some(&both), None).0.len(), 9);
    }

    #[test]
    fn the_words_of_a_range_are_those_whose_frames_meet_it_in_the_order_of_the_tracks() {
        let tracks = vec![
            sound("A1", vec![clip("c1", "m1", 0, 0, 125)]),
            sound("A2", vec![clip("c2", "m1", 0, 0, 125)]),
        ];
        let timeline = timeline(tracks);
        let (deduplicated, _) = words_of(&timeline, None, Some((14, 21)));
        assert_eq!(frames(&deduplicated), [("uh", 15, 20)]);
        // Explicitly selected tracks still expose both distinct clip identities for editing.
        let named = ["A1".to_owned(), "A2".to_owned()];
        let (words, _) = words_of(&timeline, Some(&named), Some((14, 21)));
        let told: Vec<(&str, &str)> = words
            .iter()
            .map(|word| (word.text.as_str(), word.track.as_str()))
            .collect();
        assert_eq!(told, [("uh", "A1"), ("uh", "A2")]);
    }

    #[test]
    fn only_heard_tracks_contribute_words_or_pending_recordings() {
        let mut timeline = timeline(vec![
            sound("A1", vec![clip("c1", "m1", 0, 0, 125)]),
            sound("A2", vec![clip("c2", "m2", 0, 0, 125)]),
        ]);
        timeline.tracks[0].audio.mute = true;
        let (words, pending) = words_of(&timeline, None, None);
        assert_eq!(words, [] as [TimedWord; 0]);
        assert_eq!(pending, ["c2"]);
        timeline.tracks[0].audio.mute = false;
        timeline.tracks[0].audio.solo = true;
        let (words, pending) = words_of(&timeline, None, None);
        assert_eq!(words.len(), 9);
        assert_eq!(pending, [] as [Id; 0]);
    }

    #[test]
    fn nested_audio_follows_the_named_angle_and_the_offset_of_the_parent_clip() {
        let mut project = project();
        let mut child = timeline(vec![
            sound("A1", vec![clip("c1", "m2", 0, 0, 125)]),
            sound("A2", vec![clip("c2", "m1", 0, 0, 125)]),
        ]);
        child.id = "nested".into();
        project.timelines.push(Shared::new(child));
        let mut outer = clip("parent", "m1", 0, 50, 100);
        outer.source = clavilux_model::project::Source::Nested {
            timeline: "nested".into(),
            track: "A2".into(),
            source_in: at(10 * 512),
        };
        let timeline = timeline(vec![sound("A1", vec![outer])]);
        let (words, pending) = timeline_words(&project, &timeline, None, None, &|_| None);
        assert_eq!(words, [] as [TimedWord; 0]);
        assert_eq!(pending, ["parent"]);
        let load = |media: &Media| (media.id == "m1").then(|| Arc::new(talk()));
        let (words, pending) = timeline_words(&project, &timeline, None, None, &load);
        assert_eq!(pending, [] as [Id; 0]);
        assert!(words.iter().all(|w| w.clip == "parent" && w.track == "A1"));
        assert!(frames(&words).contains(&("today", 63, 73)));
    }

    /// The talk on one clip of 125 frames, and its words.
    fn whole() -> Vec<TimedWord> {
        let timeline = timeline(vec![sound("A1", vec![clip("c1", "m1", 0, 0, 125)])]);
        words_of(&timeline, None, None).0
    }

    fn chosen(clip: &str, first: u32, last: u32) -> (Id, u32, u32) {
        (clip.to_owned(), first, last)
    }

    #[test]
    fn words_cut_in_the_middle_of_a_sentence_keep_a_lead_beside_the_words_that_stay() {
        // "uh today": from frame 15, as "Hello," ends at 13 and 3 frames more are 16, to 33,
        // as "we" begins at 34 and "today" ends at 33.
        assert_eq!(cut_ranges(&whole(), &[chosen("c1", 1, 2)], PAL), [(15, 33)]);
        // Named the other way round, the same.
        assert_eq!(cut_ranges(&whole(), &[chosen("c1", 2, 1)], PAL), [(15, 33)]);
    }

    #[test]
    fn a_word_beside_a_silence_that_stays_is_cut_to_it_and_the_silence_stays_whole() {
        // "This tool": the silence before ends at 80, and "works." begins at 97.
        assert_eq!(cut_ranges(&whole(), &[chosen("c1", 6, 7)], PAL), [(80, 95)]);
    }

    #[test]
    fn a_silence_cut_between_two_words_that_stay_keeps_a_lead_beside_each() {
        assert_eq!(cut_ranges(&whole(), &[chosen("c1", 5, 5)], PAL), [(53, 77)]);
        // With the word after it, to the end of "This", as "tool" begins a frame later.
        assert_eq!(cut_ranges(&whole(), &[chosen("c1", 5, 6)], PAL), [(53, 88)]);
    }

    #[test]
    fn cuts_that_meet_are_one_and_words_of_no_frame_cut_nothing() {
        let cut = cut_ranges(
            &whole(),
            &[chosen("c1", 0, 0), chosen("c1", 1, 1), chosen("c9", 0, 8)],
            PAL,
        );
        // "Hello," from its start, the first word of the clip, to 3 before "today" (23).
        assert_eq!(cut, [(5, 20)]);
        assert_eq!(cut_ranges(&whole(), &[], PAL), [] as [(i64, i64); 0]);
    }

    /// The talk cut in two: `c1` at frame 0 with the first 1.6 s, and `c2` at `second` with
    /// the media from "This" on.
    fn two(second: i64) -> Vec<Track> {
        vec![sound(
            "A1",
            vec![
                clip("c1", "m1", 0, 0, 40),
                clip("c2", "m1", 40_960, second, 40),
            ],
        )]
    }

    #[test]
    fn two_cuts_with_a_short_pause_and_no_word_between_them_are_joined() {
        let picks = [chosen("c1", 3, 3), chosen("c2", 6, 6)];
        // "we" to the end of c1 (34 to 40), and "This" (44 to 52): 4 frames apart, 160 ms.
        let (near, _) = words_of(&timeline(two(44)), None, None);
        assert_eq!(cut_ranges(&near, &picks, PAL), [(34, 52)]);
        // 10 frames apart, 400 ms: two cuts.
        let (far, _) = words_of(&timeline(two(50)), None, None);
        assert_eq!(cut_ranges(&far, &picks, PAL), [(34, 40), (50, 58)]);
    }

    #[test]
    fn a_word_that_stays_in_the_pause_keeps_two_cuts_apart() {
        let mut tracks = two(44);
        // "uh" of another clip at frames 41 to 46 of A2.
        tracks.push(sound("A2", vec![clip("c3", "m1", 7680, 41, 5)]));
        let (words, _) = words_of(&timeline(tracks), None, None);
        let picks = [chosen("c1", 3, 3), chosen("c2", 6, 6)];
        assert_eq!(cut_ranges(&words, &picks, PAL), [(34, 40), (44, 52)]);
    }

    #[test]
    fn the_lead_is_the_nearest_frame_and_a_pause_is_counted_exactly() {
        assert_eq!(frames_near(LEAD_US, PAL), 3);
        assert_eq!(frames_near(LEAD_US, Rate { num: 30, den: 1 }), 4);
        assert_eq!(
            frames_near(
                LEAD_US,
                Rate {
                    num: 24000,
                    den: 1001
                }
            ),
            3
        );
        // 7 frames are 280 ms, 8 are 320.
        assert!(shorter(7, JOIN_US, PAL));
        assert!(!shorter(8, JOIN_US, PAL));
        assert_eq!(ticks_up(1_650_000, SCALE), 21_120);
        assert_eq!(ticks_up(1, SCALE), 1);
        assert_eq!(us_down(21_121, SCALE), 1_650_078);
        assert_eq!(
            merged(vec![(5, 9), (1, 3), (3, 4), (8, 12), (7, 7)]),
            [(1, 4), (5, 12)]
        );
    }
}
