//! What a timeline shows at a frame, found without looking through the whole of its tracks.
//!
//! [`super::video_at`] asks a timeline one question, and looks through every transition and
//! every clip of each track to answer it. A player and a renderer ask a question for every
//! frame of the same timeline: an index is what the timeline says of where its things lie,
//! worked out once and asked as often as the timeline is. What it gives is what the timeline
//! gives without it, layer for layer.
//!
//! An index is made of one timeline and can be asked of that one alone, as it was when the
//! index was made: [`Indexed`] borrows its timeline, and [`Snapshot`] holds the project of its
//! timeline shared, which nothing changes while it is held. Neither is changed once made, and
//! neither is written with a project: a timeline that has changed has another index, made of
//! it.
//!
//! What a clip shows is not looked at: only where the clips of a track lie, which transitions
//! are at them, and their ids.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use super::{across, layer, lies_over, Layer};
use crate::project::{Clip, Cue, Project, Timeline, Track, TrackKind};
use crate::shared::Shared;

/// A timeline with its index: what it shows at a frame is found by its places, not by looking
/// through its tracks. It gives what [`super::video_at`], [`super::video_of_track_at`] and
/// [`super::cues_at`] give of the timeline.
///
/// It borrows the timeline, so that the timeline is as it was indexed for as long as the index
/// is asked. What is worked out of a track is worked out when the track is first asked of.
pub struct Indexed<'a> {
    timeline: &'a Timeline,
    lookup: Lookup,
}

impl<'a> Indexed<'a> {
    /// The index of `timeline`.
    #[must_use]
    pub fn of(timeline: &'a Timeline) -> Self {
        Self {
            timeline,
            lookup: Lookup::of(timeline),
        }
    }

    /// The timeline that it is of.
    #[must_use]
    pub fn timeline(&self) -> &'a Timeline {
        self.timeline
    }

    /// What is seen at frame `frame` of the timeline, a timeline of `project`: as
    /// [`super::video_at`] gives it.
    #[must_use]
    pub fn video_at(&self, project: &Project, frame: i64) -> Vec<Layer> {
        self.lookup.video_at(self.timeline, project, frame)
    }

    /// What the track at place `track` among those of the timeline shows at a frame: as
    /// [`super::video_of_track_at`] gives it of that track, and nothing where there is no such
    /// track.
    #[must_use]
    pub fn video_of_track_at(&self, project: &Project, track: usize, frame: i64) -> Vec<Layer> {
        self.lookup
            .video_of_track_at(self.timeline, project, track, frame)
    }

    /// The subtitles shown at a frame of the timeline: as [`super::cues_at`] gives them.
    #[must_use]
    pub fn cues_at(&self, frame: i64) -> Vec<&'a Cue> {
        self.lookup.cues_at(self.timeline, frame)
    }

    /// The clip of the timeline with id `id`: the first of its tracks in their order that has
    /// one, and the first such on it.
    #[must_use]
    pub fn clip(&self, id: &str) -> Option<&'a Clip> {
        self.lookup.clip(self.timeline, id)
    }

    /// The clips of the track at place `track` that begin on a frame from `from` to `to`, in
    /// their order, and it may be others of the track with them: whoever asks looks at each.
    /// Where the clips of the track are in order they are those that begin there alone.
    /// Nothing where there is no such track.
    #[must_use]
    pub fn clips_starting(&self, track: usize, from: i64, to: i64) -> &'a [Shared<Clip>] {
        self.lookup.clips_starting(self.timeline, track, from, to)
    }

    /// The clips of the track at place `track` whose end, the frame after their last, is from
    /// `from` to `to`, as [`Indexed::clips_starting`] gives those that begin there.
    #[must_use]
    pub fn clips_ending(&self, track: usize, from: i64, to: i64) -> &'a [Shared<Clip>] {
        self.lookup.clips_ending(self.timeline, track, from, to)
    }

    /// The clip that the transition at place `transition` among those of the track at place
    /// `track` starts at: the first clip of the track with the id that the transition names as
    /// its right one. None where there is no such track, transition or clip.
    #[must_use]
    pub fn right_of(&self, track: usize, transition: usize) -> Option<&'a Clip> {
        self.lookup.right_of(self.timeline, track, transition)
    }
}

/// A project held shared, with the index of one of its timelines: what [`Indexed`] is of a
/// timeline that is borrowed, for whoever holds the project for longer than a borrow lasts (a
/// monitor, the readers of its tracks).
///
/// The project is held with the index, and a project that is shared is not changed: whoever
/// changes the project has another, and makes a snapshot of that one ([`Snapshot::is_of`] tells
/// which a snapshot is of). So the index cannot be asked of a timeline other than the one it
/// was made of.
pub struct Snapshot {
    project: Arc<Project>,
    timeline: usize,
    lookup: Lookup,
}

impl Snapshot {
    /// The snapshot of the timeline at place `timeline` among those of `project`; none where
    /// the project has no such timeline.
    #[must_use]
    pub fn of(project: Arc<Project>, timeline: usize) -> Option<Self> {
        let lookup = Lookup::of(project.timelines.get(timeline)?);
        Some(Self {
            project,
            timeline,
            lookup,
        })
    }

    /// Whether it is of this very project, the one allocation, and of its timeline at place
    /// `timeline`. A project that is equal and is not the same one is another.
    #[must_use]
    pub fn is_of(&self, project: &Arc<Project>, timeline: usize) -> bool {
        self.timeline == timeline && Arc::ptr_eq(&self.project, project)
    }

    /// The project.
    #[must_use]
    pub fn project(&self) -> &Arc<Project> {
        &self.project
    }

    /// The place of its timeline among those of the project.
    #[must_use]
    pub fn place(&self) -> usize {
        self.timeline
    }

    /// The timeline that it is of.
    #[must_use]
    pub fn timeline(&self) -> &Timeline {
        // There is such a timeline: `of` found it, and the project has not changed since.
        &self.project.timelines[self.timeline]
    }

    /// What is seen at frame `frame` of the timeline: as [`super::video_at`] gives it.
    #[must_use]
    pub fn video_at(&self, frame: i64) -> Vec<Layer> {
        self.lookup.video_at(self.timeline(), &self.project, frame)
    }

    /// What the track at place `track` among those of the timeline shows at a frame: as
    /// [`super::video_of_track_at`] gives it of that track, and nothing where there is no such
    /// track.
    #[must_use]
    pub fn video_of_track_at(&self, track: usize, frame: i64) -> Vec<Layer> {
        self.lookup
            .video_of_track_at(self.timeline(), &self.project, track, frame)
    }

    /// The subtitles shown at a frame of the timeline: as [`super::cues_at`] gives them.
    #[must_use]
    pub fn cues_at(&self, frame: i64) -> Vec<&Cue> {
        self.lookup.cues_at(self.timeline(), frame)
    }

    /// The clip of the timeline with id `id`: the first of its tracks in their order that has
    /// one, and the first such on it.
    #[must_use]
    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.lookup.clip(self.timeline(), id)
    }

    /// The clips of a track that begin on a frame from `from` to `to`, and it may be others
    /// with them: see [`Indexed::clips_starting`].
    #[must_use]
    pub fn clips_starting(&self, track: usize, from: i64, to: i64) -> &[Shared<Clip>] {
        self.lookup.clips_starting(self.timeline(), track, from, to)
    }

    /// The clips of a track whose end is from `from` to `to`, and it may be others with them:
    /// see [`Indexed::clips_ending`].
    #[must_use]
    pub fn clips_ending(&self, track: usize, from: i64, to: i64) -> &[Shared<Clip>] {
        self.lookup.clips_ending(self.timeline(), track, from, to)
    }

    /// The clip that a transition of a track starts at: see [`Indexed::right_of`].
    #[must_use]
    pub fn right_of(&self, track: usize, transition: usize) -> Option<&Clip> {
        self.lookup.right_of(self.timeline(), track, transition)
    }
}

/// What is worked out of a timeline, with no borrow of it: [`Indexed`] and [`Snapshot`] each
/// keep one beside the timeline that it was made of, and ask it of that timeline alone.
struct Lookup {
    /// What is worked out of each track, in the order of the tracks, when it is first asked of.
    tracks: Vec<OnceLock<TrackLookup>>,
    /// Every clip of the timeline, as the place of its track and its place on it, in the order
    /// of the ids; of two of one id, the first in the order of the tracks comes first. Worked
    /// out when a clip is first asked for by its id.
    clips: OnceLock<Vec<(usize, usize)>>,
}

impl Lookup {
    fn of(timeline: &Timeline) -> Self {
        Self {
            tracks: timeline.tracks.iter().map(|_| OnceLock::new()).collect(),
            clips: OnceLock::new(),
        }
    }

    /// The track at place `at` with what is worked out of it.
    fn track<'t>(&self, timeline: &'t Timeline, at: usize) -> Option<(&'t Track, &TrackLookup)> {
        let track: &Track = timeline.tracks.get(at)?;
        let known = self.tracks.get(at)?.get_or_init(|| TrackLookup::of(track));
        Some((track, known))
    }

    fn video_at(&self, timeline: &Timeline, project: &Project, frame: i64) -> Vec<Layer> {
        let mut layers = vec![];
        for (at, track) in timeline.tracks.iter().enumerate() {
            if track.kind == TrackKind::Video && track.enabled {
                if let Some((track, known)) = self.track(timeline, at) {
                    known.layers_at(timeline, project, track, frame, &mut layers);
                }
            }
        }
        layers
    }

    fn video_of_track_at(
        &self,
        timeline: &Timeline,
        project: &Project,
        at: usize,
        frame: i64,
    ) -> Vec<Layer> {
        let mut layers = vec![];
        if let Some((track, known)) = self.track(timeline, at) {
            if track.kind == TrackKind::Video && track.enabled {
                known.layers_at(timeline, project, track, frame, &mut layers);
            }
        }
        layers
    }

    fn cues_at<'t>(&self, timeline: &'t Timeline, frame: i64) -> Vec<&'t Cue> {
        let mut cues = vec![];
        for (at, track) in timeline.tracks.iter().enumerate() {
            if track.kind == TrackKind::Subtitle && track.enabled {
                if let Some((track, known)) = self.track(timeline, at) {
                    known.cues_at(track, frame, &mut cues);
                }
            }
        }
        cues
    }

    fn clip<'t>(&self, timeline: &'t Timeline, id: &str) -> Option<&'t Clip> {
        let id_of = |(track, clip): (usize, usize)| timeline.tracks[track].clips[clip].id.as_str();
        let places = self.clips.get_or_init(|| {
            let mut places: Vec<(usize, usize)> = timeline
                .tracks
                .iter()
                .enumerate()
                .flat_map(|(track, row)| (0..row.clips.len()).map(move |clip| (track, clip)))
                .collect();
            // In the order of the ids, and of one id in the order that they were listed in: the
            // sort keeps it.
            places.sort_by_key(|&place| id_of(place));
            places
        });
        let at = places.partition_point(|&place| {
            looked();
            id_of(place) < id
        });
        let &(track, clip) = places.get(at)?;
        let found: &Clip = &timeline.tracks[track].clips[clip];
        (found.id == id).then_some(found)
    }

    fn clips_starting<'t>(
        &self,
        timeline: &'t Timeline,
        at: usize,
        from: i64,
        to: i64,
    ) -> &'t [Shared<Clip>] {
        let Some((track, known)) = self.track(timeline, at) else {
            return &[];
        };
        if !known.ordered {
            return &track.clips;
        }
        let first = track.clips.partition_point(|clip| {
            looked();
            clip.start < from
        });
        let after = track.clips.partition_point(|clip| {
            looked();
            clip.start <= to
        });
        track.clips.get(first..after).unwrap_or(&[])
    }

    fn clips_ending<'t>(
        &self,
        timeline: &'t Timeline,
        at: usize,
        from: i64,
        to: i64,
    ) -> &'t [Shared<Clip>] {
        let Some((track, known)) = self.track(timeline, at) else {
            return &[];
        };
        if !known.ordered {
            return &track.clips;
        }
        let first = track.clips.partition_point(|clip| {
            looked();
            clip.end() < from
        });
        let after = track.clips.partition_point(|clip| {
            looked();
            clip.end() <= to
        });
        track.clips.get(first..after).unwrap_or(&[])
    }

    fn right_of<'t>(
        &self,
        timeline: &'t Timeline,
        at: usize,
        transition: usize,
    ) -> Option<&'t Clip> {
        let (track, known) = self.track(timeline, at)?;
        let (_, right) = *known.ends.get(transition)?;
        track.clips.get(right?).map(|clip| &**clip)
    }
}

/// Where the things of one track lie, worked out once from the track: asked of that track
/// alone, as it was then.
#[allow(
    clippy::struct_excessive_bools,
    reason = "what holds of the clips, the transitions and the subtitles of a track, each apart"
)]
pub(super) struct TrackLookup {
    /// Whether the transitions that name a clip are those found at its place
    /// ([`TrackLookup::touching`]): where no two clips of the track share an id, so that a
    /// clip is known by its place; and where the track has no transition, of every clip.
    by_place: bool,
    /// Whether the clips of the track are in order: none shorter than nothing, and each ending
    /// at or before the start of the next. They are then in the order of their starts and of
    /// their ends, and a frame is covered by one of them at most.
    ordered: bool,
    /// The clips of each transition, in the order of the transitions: the places of the first
    /// clips of the track with the ids that it names as its left one and its right one.
    ends: Vec<(Option<usize>, Option<usize>)>,
    /// The frames that each transition with both its clips lies over, in the order of the
    /// transitions.
    spans: Vec<Span>,
    /// Whether the spans are in order: none ending before it starts, and each ending at or
    /// before the start of the next. A frame then lies in one of them at most.
    spans_ordered: bool,
    /// The place of each clip that a transition names, with the place of that transition:
    /// in the order of the clips, and of one clip in the order of the transitions.
    touching: Vec<(usize, usize)>,
    /// Whether the subtitles of the track are in order, as its clips may be.
    cues_ordered: bool,
}

/// The frames that a transition lies over, from `start` to the one before `end`, with the
/// places of the transition and of its two clips on their track.
struct Span {
    start: i64,
    end: i64,
    transition: usize,
    left: usize,
    right: usize,
}

impl TrackLookup {
    /// What is worked out of `track`: in as many steps as it has clips, transitions and
    /// subtitles together.
    pub(super) fn of(track: &Track) -> Self {
        // The first place of each id, as a search of the clips from the first finds it: the
        // transitions find their clips by it, and a track with no transition needs none.
        let mut places: HashMap<&str, usize> = HashMap::new();
        if !track.transitions.is_empty() {
            places.reserve(track.clips.len());
            for (at, clip) in track.clips.iter().enumerate() {
                places.entry(clip.id.as_str()).or_insert(at);
            }
        }
        let mut ends = Vec::with_capacity(track.transitions.len());
        let mut spans = Vec::new();
        let mut touching = Vec::new();
        for (at, transition) in track.transitions.iter().enumerate() {
            let left = places.get(transition.left.as_str()).copied();
            let right = places.get(transition.right.as_str()).copied();
            ends.push((left, right));
            touching.extend(left.map(|clip| (clip, at)));
            if right != left {
                touching.extend(right.map(|clip| (clip, at)));
            }
            if let (Some(left), Some(right)) = (left, right) {
                let (start, end) = lies_over(transition, track.clips[right].start);
                spans.push(Span {
                    start,
                    end,
                    transition: at,
                    left,
                    right,
                });
            }
        }
        touching.sort_unstable();
        Self {
            by_place: track.transitions.is_empty() || places.len() == track.clips.len(),
            ordered: in_order(track.clips.iter().map(|clip| (clip.start, clip.length))),
            ends,
            spans_ordered: spans.iter().all(|span| span.start <= span.end)
                && spans.windows(2).all(|pair| pair[0].end <= pair[1].start),
            spans,
            touching,
            cues_ordered: in_order(track.cues.iter().map(|cue| (cue.start, cue.length))),
        }
    }

    /// Whether the transitions at a clip are those found at its place
    /// ([`TrackLookup::touching`]): they are unless two clips of the track share an id.
    pub(super) fn by_place(&self) -> bool {
        self.by_place
    }

    /// The places of the transitions that name the first clip of the id of the clip at place
    /// `clip` as their left one or their right one, in their order, where that clip is the
    /// first of its id. They are the transitions at the clip where the track finds them by
    /// place ([`TrackLookup::by_place`]).
    pub(super) fn touching(&self, clip: usize) -> impl Iterator<Item = usize> + '_ {
        let first = self.touching.partition_point(|&(at, _)| {
            looked();
            at < clip
        });
        self.touching[first..]
            .iter()
            .take_while(move |&&(at, _)| at == clip)
            .map(|&(_, transition)| transition)
    }

    /// The places of the two clips of the transition at place `transition`, the left and the
    /// right; none where the track has not both, or has no such transition.
    pub(super) fn ends(&self, transition: usize) -> Option<(usize, usize)> {
        let (left, right) = *self.ends.get(transition)?;
        left.zip(right)
    }

    /// The layers of `track`, the track that this was worked out of, at a frame: what
    /// [`super::track_at`] gives.
    fn layers_at(
        &self,
        t: &Timeline,
        project: &Project,
        track: &Track,
        frame: i64,
        layers: &mut Vec<Layer>,
    ) {
        if let Some(span) = self.span_at(frame) {
            let transition = &track.transitions[span.transition];
            let (left, right) = (&track.clips[span.left], &track.clips[span.right]);
            across(
                t,
                project,
                track,
                (transition, left, right),
                (frame, span.start, 0),
                layers,
            );
            return;
        }
        if let Some(clip) = self.clip_at(track, frame) {
            layers.extend(layer(t, project, track, clip, frame, (1.0, 0)));
        }
    }

    /// The first transition, in the order of the transitions, that has both its clips and lies
    /// over a frame.
    fn span_at(&self, frame: i64) -> Option<&Span> {
        if self.spans_ordered {
            // The last that starts at or before the frame: no other can lie over it.
            let after = self.spans.partition_point(|span| {
                looked();
                span.start <= frame
            });
            let span = self.spans.get(after.checked_sub(1)?)?;
            (frame < span.end).then_some(span)
        } else {
            self.spans.iter().find(|span| {
                looked();
                span.start <= frame && frame < span.end
            })
        }
    }

    /// The first clip of `track`, the track that this was worked out of, that covers a frame.
    fn clip_at<'t>(&self, track: &'t Track, frame: i64) -> Option<&'t Clip> {
        if self.ordered {
            // The last that starts at or before the frame: no other can cover it.
            let after = track.clips.partition_point(|clip| {
                looked();
                clip.start <= frame
            });
            let clip = track.clips.get(after.checked_sub(1)?)?;
            (frame < clip.end()).then_some(clip)
        } else {
            track
                .clips
                .iter()
                .find(|clip| {
                    looked();
                    clip.start <= frame && frame < clip.end()
                })
                .map(|clip| &**clip)
        }
    }

    /// The subtitles of `track`, the track that this was worked out of, that cover a frame, in
    /// their order, into `cues`.
    fn cues_at<'t>(&self, track: &'t Track, frame: i64, cues: &mut Vec<&'t Cue>) {
        let covers = |cue: &Cue| cue.start <= frame && frame < cue.start.saturating_add(cue.length);
        if self.cues_ordered {
            let after = track.cues.partition_point(|cue| {
                looked();
                cue.start <= frame
            });
            let last = after.checked_sub(1).and_then(|at| track.cues.get(at));
            cues.extend(last.filter(|cue| covers(cue)));
        } else {
            cues.extend(track.cues.iter().filter(|cue| covers(cue)));
        }
    }
}

/// Whether things that each start at a frame and last a number of frames, given as those two,
/// are in order: none lasts less than nothing, and each ends at or before the start of the
/// next. They are then in the order of their starts, and of their ends; and a frame that one
/// of them covers is covered by the last of them that starts at or before it, and by no other.
fn in_order(things: impl Iterator<Item = (i64, i64)>) -> bool {
    // The end of the one before, which an `i64` may not hold.
    let mut reached: Option<i128> = None;
    for (start, length) in things {
        if length < 0 || reached.is_some_and(|end| end > i128::from(start)) {
            return false;
        }
        reached = Some(i128::from(start) + i128::from(length));
    }
    true
}

#[cfg(test)]
thread_local! {
    /// How many things the questions asked on this thread looked at, to find what they gave.
    static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Count one thing looked at, where the tests count them: a clip, a span of a transition, a
/// subtitle or an id that a question compared with what it was asked for. Nothing otherwise.
#[inline]
fn looked() {
    #[cfg(test)]
    LOOKED.set(LOOKED.get() + 1);
}

#[cfg(test)]
mod tests {
    use super::super::{cues_at, video_at, video_of_track_at};
    use super::*;
    use crate::audio::CrossfadeLevel;
    use crate::project::{Alignment, Transition, TransitionKind};
    use crate::time::Time;

    fn at(ticks: i64) -> Time {
        Time {
            ticks,
            scale: 15360,
        }
    }

    /// The sample with these tracks alone on its timeline: V1, with `count` clips of m1 of 4
    /// frames each, `c0` on [0, 4), `c1` on [4, 8) and so on, and a dissolve of 2 frames about
    /// every cut, `x1` between `c0` and `c1` on [3, 5) and so on; and S1, with subtitles on
    /// [5, 15), [15, 20) and [30, 40).
    fn long(count: i64) -> Project {
        let mut project = Project::sample();
        let clips = (0..count)
            .map(|k| Clip::of_media(format!("c{k}"), "m1", at(0), k * 4, 4))
            .collect();
        let mut v1 = Track::new("V1", TrackKind::Video).with_clips(clips);
        v1.transitions = (1..count)
            .map(|k| Transition {
                id: format!("x{k}"),
                kind: TransitionKind::Dissolve,
                left: format!("c{}", k - 1),
                right: format!("c{k}"),
                length: 2,
                align: Alignment::Center,
                fade_in_level_db: CrossfadeLevel::Zero,
                fade_out_level_db: CrossfadeLevel::Zero,
                smooth: None,
            })
            .collect();
        let mut s1 = Track::new("S1", TrackKind::Subtitle);
        s1.cues = [(5, 10), (15, 5), (30, 10)]
            .into_iter()
            .enumerate()
            .map(|(k, (start, length))| Cue {
                id: format!("q{k}"),
                start,
                length,
                text: "字幕".into(),
                words: Vec::new(),
            })
            .collect();
        project.timelines[0].tracks = crate::shared::shared(vec![v1, s1]);
        project
    }

    /// Check that the index of the first timeline of `project` gives, at each of `frames` and
    /// of each of its clips, what the timeline gives without it.
    fn agree(project: &Project, frames: std::ops::Range<i64>) {
        let timeline = &project.timelines[0];
        let indexed = Indexed::of(timeline);
        for frame in frames {
            assert_eq!(
                indexed.video_at(project, frame),
                video_at(timeline, project, frame),
                "at {frame}"
            );
            for (place, track) in timeline.tracks.iter().enumerate() {
                assert_eq!(
                    indexed.video_of_track_at(project, place, frame),
                    video_of_track_at(timeline, project, track, frame),
                    "{} at {frame}",
                    track.id
                );
            }
            assert_eq!(
                indexed.cues_at(frame),
                cues_at(timeline, frame),
                "at {frame}"
            );
        }
        let every = || timeline.tracks.iter().flat_map(|track| &track.clips);
        for clip in every() {
            let first = every().find(|found| found.id == clip.id);
            assert_eq!(
                indexed.clip(&clip.id).map(std::ptr::from_ref),
                first.map(Shared::as_ptr),
                "{}",
                clip.id
            );
        }
        assert_eq!(indexed.clip("no such clip"), None);
        let beyond = timeline.tracks.len();
        assert_eq!(
            indexed.video_of_track_at(project, beyond, 0),
            [] as [Layer; 0]
        );
    }

    #[test]
    fn a_frame_of_a_long_track_is_found_by_looking_at_few_of_its_clips_and_transitions() {
        let project = long(4096);
        let timeline = &project.timelines[0];
        let indexed = Indexed::of(timeline);
        // The first question works out where the things of the track lie.
        let _ = indexed.video_at(&project, 0);
        for frame in [-1, 0, 2, 3, 4, 5, 8190, 8191, 8192, 16382, 16383, 16384] {
            LOOKED.set(0);
            let layers = indexed.video_at(&project, frame);
            let looked = LOOKED.get();
            assert_eq!(layers, video_at(timeline, &project, frame), "at {frame}");
            // 13 steps find one of 4096 clips, and as many one of 4095 transitions.
            assert!(looked <= 32, "{looked} looked at for frame {frame}");
        }
        // The same clips out of order are looked through, as a timeline without an index is.
        let mut reversed = project.clone();
        reversed.timelines[0].tracks[0].clips.reverse();
        let timeline = &reversed.timelines[0];
        let indexed = Indexed::of(timeline);
        let _ = indexed.video_at(&reversed, 0);
        LOOKED.set(0);
        let layers = indexed.video_at(&reversed, 2);
        assert_eq!(layers, video_at(timeline, &reversed, 2));
        assert!(LOOKED.get() >= 4096, "{} looked at", LOOKED.get());
    }

    #[test]
    fn an_index_gives_what_its_timeline_gives_without_it_whatever_order_its_tracks_are_in() {
        let changes: [fn(&mut Track); 20] = [
            |_| {},
            |track| track.clips.reverse(),
            |track| track.clips.swap(3, 7),
            // Two clips of one id: a transition that names it is at the first.
            |track| track.clips[5].id = track.clips[2].id.clone(),
            // A clip that covers frames of the next, one shorter than nothing, and one of no
            // length.
            |track| track.clips[4].length = 9,
            |track| track.clips[4].length = -3,
            |track| track.clips[4].length = 0,
            // A clip moved away and one taken away, whose transitions are left as they were.
            |track| track.clips[8].start += 100,
            |track| {
                track.clips.remove(5);
            },
            |track| track.clips[6].enabled = false,
            // Transitions out of order, without one of their clips, over one another, twice
            // over one cut, between clips that do not meet, and of the other kinds.
            |track| track.transitions.reverse(),
            |track| track.transitions[3].right = "gone".into(),
            |track| track.transitions[3].left = "gone".into(),
            |track| track.transitions[2].length = 40,
            |track| {
                let mut again = track.transitions[2].clone();
                again.id = "again".into();
                again.kind = TransitionKind::DipBlack;
                track.transitions.push(again);
            },
            |track| {
                track.transitions[1].left = "c7".into();
                track.transitions[1].right = "c2".into();
            },
            |track| {
                track.transitions[4].kind = TransitionKind::DipBlack;
                track.transitions[5].kind = TransitionKind::DipWhite;
                track.transitions[6].align = Alignment::Start;
                track.transitions[7].align = Alignment::End;
            },
            |track| track.transitions[2].length = 0,
            |track| track.transitions.clear(),
            |track| track.enabled = false,
        ];
        for change in changes {
            let mut project = long(12);
            change(&mut project.timelines[0].tracks[0]);
            // The frames of the track, and some before and after them.
            agree(&project, -3..160);
        }
    }

    #[test]
    fn subtitles_out_of_order_or_over_one_another_are_shown_as_they_are_without_an_index() {
        let changes: [fn(&mut Track); 5] = [
            |track| track.cues.reverse(),
            |track| track.cues[0].length = 50,
            |track| track.cues[1].length = -4,
            |track| track.cues[1].start = 5,
            |track| track.enabled = false,
        ];
        for change in changes {
            let mut project = long(3);
            change(&mut project.timelines[0].tracks[1]);
            agree(&project, -3..70);
        }
    }

    #[test]
    fn the_clips_that_begin_or_end_within_some_frames_are_found_among_those_in_order() {
        let project = long(12);
        let timeline = &project.timelines[0];
        let indexed = Indexed::of(timeline);
        let ids = |clips: &[Shared<Clip>]| -> Vec<String> {
            clips.iter().map(|c| c.id.clone()).collect()
        };
        assert_eq!(ids(indexed.clips_starting(0, 8, 16)), ["c2", "c3", "c4"]);
        assert_eq!(ids(indexed.clips_starting(0, 9, 11)), [] as [&str; 0]);
        assert_eq!(ids(indexed.clips_starting(0, 16, 8)), [] as [&str; 0]);
        assert_eq!(ids(indexed.clips_starting(0, -9, 0)), ["c0"]);
        assert_eq!(ids(indexed.clips_ending(0, 8, 16)), ["c1", "c2", "c3"]);
        assert_eq!(ids(indexed.clips_ending(0, 49, i64::MAX)), [] as [&str; 0]);
        assert_eq!(ids(indexed.clips_starting(7, 0, 100)), [] as [&str; 0]);
        assert_eq!(indexed.right_of(0, 0).map(|c| c.id.as_str()), Some("c1"));
        assert_eq!(indexed.right_of(0, 11), None);
        assert_eq!(indexed.right_of(7, 0), None);
        // Out of order, every clip of the track is given: whoever asks looks at each.
        let mut swapped = project.clone();
        swapped.timelines[0].tracks[0].clips.swap(1, 9);
        let indexed = Indexed::of(&swapped.timelines[0]);
        assert_eq!(indexed.clips_starting(0, 8, 16).len(), 12);
        assert_eq!(indexed.clips_ending(0, 8, 16).len(), 12);
        assert_eq!(indexed.right_of(0, 0).map(|c| c.id.as_str()), Some("c1"));
    }

    #[test]
    fn a_snapshot_is_of_the_very_project_that_it_holds_and_gives_what_its_timeline_gives() {
        let project = Arc::new(long(12));
        let snapshot = Snapshot::of(Arc::clone(&project), 0).unwrap();
        assert!(snapshot.is_of(&project, 0));
        assert!(!snapshot.is_of(&project, 1));
        // A project that is equal and is another is not the one that the snapshot is of.
        assert!(!snapshot.is_of(&Arc::new(long(12)), 0));
        assert_eq!(snapshot.place(), 0);
        let timeline = &project.timelines[0];
        for frame in -3..60 {
            assert_eq!(
                snapshot.video_at(frame),
                video_at(timeline, &project, frame)
            );
            assert_eq!(
                snapshot.video_of_track_at(0, frame),
                video_of_track_at(timeline, &project, &timeline.tracks[0], frame)
            );
            assert_eq!(snapshot.cues_at(frame), cues_at(timeline, frame));
        }
        assert_eq!(
            snapshot.clip("c7").map(std::ptr::from_ref),
            Some(Shared::as_ptr(&timeline.tracks[0].clips[7]))
        );
        assert_eq!(snapshot.clips_starting(0, 8, 16).len(), 3);
        assert_eq!(snapshot.clips_ending(0, 8, 16).len(), 3);
        assert_eq!(snapshot.right_of(0, 2).map(|c| c.id.as_str()), Some("c3"));
        // A project that has no such timeline has no snapshot of it.
        assert!(Snapshot::of(Arc::clone(&project), 1).is_none());
        // A project that is held by a snapshot is not changed where it is: whoever changes it
        // changes a copy, which the snapshot is not of.
        let mut changed = Arc::clone(&project);
        Arc::make_mut(&mut changed).timelines[0].tracks[0]
            .clips
            .clear();
        assert!(!snapshot.is_of(&changed, 0));
        assert_eq!(snapshot.timeline().tracks[0].clips.len(), 12);
    }

    #[test]
    fn an_index_gives_the_morphs_of_smooth_cuts_as_its_timeline_gives_them() {
        use crate::motion::{SmoothCut, SmoothMode};
        let mut project = long(12);
        let track = &mut project.timelines[0].tracks[0];
        for (at, transition) in track.transitions.iter_mut().enumerate() {
            transition.kind = TransitionKind::SmoothCut;
            if at % 2 == 1 {
                transition.smooth = Some(SmoothCut {
                    mode: SmoothMode::Faster,
                    speed_warp: false,
                });
            }
        }
        agree(&project, -3..60);
        // A frame of a Smooth Cut has its two layers, each morphed with the other's picture.
        let layers = Indexed::of(&project.timelines[0]).video_at(&project, 3);
        assert_eq!(layers.len(), 2);
        assert!(layers.iter().all(|layer| layer.morph.is_some()));
    }
}
