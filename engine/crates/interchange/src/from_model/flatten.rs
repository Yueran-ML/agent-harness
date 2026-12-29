//! A clip of a track of another timeline ([`Source::Nested`]) laid flat for an export: it is
//! written as what it shows, since no format here has a clip of a timeline of the project
//! (the author's answer Q20 of phase 6: flatten when exporting).
//!
//! Such a clip shows, at each of its frames, what the named track of the other timeline shows
//! at the place that the frame reads ([`Reading`]). The frames of it in a row that show one
//! clip of that track are written as one clip of the timeline that is exported: a clip of
//! what that clip is cut from, cut to those frames, playing it at the speed of the one
//! composed with the speed of the other, seen where both are, with the properties of the clip
//! of the track as an ordinary clip has them, and the markers of both. Frames that show
//! nothing of the track are a gap. A clip of the track that is cut from a track of a timeline
//! in its turn is laid flat the same way, down to [`DEEPEST`] timelines.
//!
//! A transition of the other timeline between two clips that are written one after the other
//! is carried where the clip plays the other timeline frame for frame: at its own speed,
//! forward, at the rate of that timeline. What is not carried is said in notes of the clip:
//! that it is laid flat, where its own picture is put, how it is cut and laid over what is
//! below it, the level and the pan of its sound, speed points (each clip that it is written
//! as plays at the mean speed of what it shows), and the transitions of the other timeline.

use clavilux_model::footage::DEEPEST;
use clavilux_model::project::{Crop, Transform};
use clavilux_model::retime::{Retime, SignedSpeed};
use clavilux_model::span::Reading;
use clavilux_model::Shared;
use clavilux_model::{
    AudioParam, Clip, Composite, Marker, Project, Rate, Source, Speed, Time, Track, Transition,
};

use crate::ir::{NoteKind, Timing};

/// What a clip of another timeline is written as, in order on the track of the clip.
#[derive(Debug)]
pub(super) enum Piece {
    /// A clip of the timeline that is exported, of media, a title or a colour, at its own
    /// frames of that timeline.
    Clip(Box<Clip>),
    /// A transition of the other timeline, between the clip before it and the clip after it.
    Transition(Transition),
}

/// What is not carried of a clip that is laid flat: the kind and the reason of a note of it.
pub(super) type Said = (NoteKind, String);

/// What `clip`, a clip of a track of another timeline on a timeline of `rate`, of picture
/// where `of_picture` and of sound otherwise, is written as: its pieces in order, and what of
/// it and of them is not carried.
pub(super) fn pieces(
    project: &Project,
    rate: Rate,
    clip: &Clip,
    of_picture: bool,
) -> (Vec<Piece>, Vec<Said>) {
    let mut flat = Flat {
        project,
        of_picture,
        notes: vec![],
        mean_noted: false,
    };
    let pieces = flat.of(rate, clip, 0);
    let clips = pieces
        .iter()
        .filter(|piece| matches!(piece, Piece::Clip(_)))
        .count();
    let (timeline, track) = clip
        .nested()
        .map_or((String::new(), String::new()), |(t, r)| {
            (named(project, t), r.clone())
        });
    let laid = (
        NoteKind::Nested,
        format!(
            "it is cut from track {track} of timeline {timeline}, which no format carries: it \
             is written as {}",
            count_clips(clips)
        ),
    );
    flat.notes.insert(0, laid);
    (pieces, flat.notes)
}

/// The name of timeline `id` in quotes, or its id where the project has no such timeline.
fn named(project: &Project, id: &str) -> String {
    project
        .timelines
        .iter()
        .find(|timeline| timeline.id == id)
        .map_or_else(
            || id.to_owned(),
            |timeline| format!("\"{}\"", timeline.name),
        )
}

/// What a clip that is laid flat is written as, with `count` clips: "the 1 clip that it shows
/// there", "the 3 clips that it shows there", or a gap.
fn count_clips(count: usize) -> String {
    match count {
        0 => "a gap, since it shows nothing there".to_owned(),
        1 => "the 1 clip that it shows there".to_owned(),
        more => format!("the {more} clips that it shows there"),
    }
}

/// The laying flat of one clip of the timeline that is exported, with what it notes.
struct Flat<'a> {
    project: &'a Project,
    /// Whether the clip is of picture; of sound otherwise.
    of_picture: bool,
    notes: Vec<Said>,
    /// Whether it is said already that speed points are played at their mean speed.
    mean_noted: bool,
}

/// Frames of a clip in a row that show one clip of the track that it is cut from, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    /// The clip of the track, by its place among the clips of the track; none for frames that
    /// show nothing.
    clip: Option<usize>,
    /// The first of the frames, counted from the first of the clip.
    from: i64,
    /// The frame after the last of them.
    to: i64,
    /// The frame of the other timeline that the first of them shows.
    first: i64,
    /// The frame of the other timeline that the last of them shows.
    last: i64,
}

/// How a clip plays its source, as far as its speed goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pace {
    /// At one speed: below 0, backward.
    Constant(SignedSpeed),
    /// Held on one picture.
    Freeze,
    /// Along speed points.
    Points,
}

fn pace(clip: &Clip) -> Pace {
    let Some(retime) = &clip.retime else {
        return Pace::Constant(SignedSpeed::of(clip.speed, clip.reverse));
    };
    if let Some((speed, reverse)) = retime.as_constant() {
        return Pace::Constant(SignedSpeed::of(speed, reverse));
    }
    match retime.points.as_slice() {
        [only] if only.speed.is_freeze() => Pace::Freeze,
        _ => Pace::Points,
    }
}

/// The greatest number that divides both.
fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `outer` played at `inner`, in lowest terms; none where it is more than a speed holds.
fn composed(outer: SignedSpeed, inner: SignedSpeed) -> Option<SignedSpeed> {
    let num = i128::from(outer.num) * i128::from(inner.num);
    let den = i128::from(outer.den) * i128::from(inner.den);
    let shared = i128::try_from(gcd(num.unsigned_abs(), den.unsigned_abs()).max(1)).ok()?;
    Some(SignedSpeed {
        num: i64::try_from(num / shared).ok()?,
        den: u32::try_from(den / shared).ok()?,
    })
}

/// The frame of `rate` that tick `tick` of `scale` is in, as the studio reads pictures; none
/// before the first.
fn frame_at(tick: i64, rate: Rate, scale: u32) -> Option<i64> {
    if tick < 0 {
        return None;
    }
    let over = (i128::from(tick) + 1) * i128::from(rate.num);
    let under = i128::from(scale) * i128::from(rate.den);
    if under == 0 {
        return None;
    }
    i64::try_from((over - 1) / under).ok()
}

/// The frames of `clip`, on a timeline of `rate`, in runs that show one clip of `clips`, the
/// clips of the track of a timeline of `inner` that it is cut from, or none, frame by frame:
/// the place that each frame reads, in ticks of `scale`, is in a frame of that timeline, and
/// the clip there is the one that it shows.
fn runs(clip: &Clip, rate: Rate, inner: Rate, scale: u32, clips: &[Shared<Clip>]) -> Vec<Run> {
    let reading = Reading::of(clip);
    let mut runs: Vec<Run> = vec![];
    for k in 0..clip.length.max(0) {
        let shown = frame_at(reading.tick(k, rate, scale), inner, scale);
        let at = shown.and_then(|frame| {
            let after = clips.partition_point(|c| c.start <= frame);
            after.checked_sub(1).filter(|&i| clips[i].end() > frame)
        });
        if let Some(run) = runs.last_mut().filter(|run| run.clip == at) {
            run.to = k + 1;
            if let Some(frame) = shown {
                run.last = frame;
            }
        } else {
            let frame = shown.unwrap_or(0);
            runs.push(Run {
                clip: at,
                from: k,
                to: k + 1,
                first: frame,
                last: frame,
            });
        }
    }
    runs
}

/// Whether `clip`, on a timeline of `rate`, plays the timeline of `inner` that it is cut from
/// frame for frame: at its own speed, forward.
fn frame_for_frame(clip: &Clip, rate: Rate, inner: Rate) -> bool {
    rate == inner && pace(clip) == Pace::Constant(SignedSpeed::ONE)
}

impl Flat<'_> {
    fn note(&mut self, kind: NoteKind, reason: String) {
        self.notes.push((kind, reason));
    }

    /// The pieces of `clip`, a clip of a track of another timeline on a timeline of `rate`,
    /// `depth` timelines below the clip that is laid flat.
    fn of(&mut self, rate: Rate, clip: &Clip, depth: u8) -> Vec<Piece> {
        let Source::Nested {
            timeline,
            track,
            source_in,
        } = &clip.source
        else {
            return vec![];
        };
        if depth >= DEEPEST {
            self.note(
                NoteKind::Nested,
                format!(
                    "{} lies more than {DEEPEST} timelines deep, where nothing is shown: it is \
                     a gap",
                    clip.id
                ),
            );
            return vec![];
        }
        self.own(clip);
        let project = self.project;
        let found = project
            .timelines
            .iter()
            .find(|t| t.id == *timeline)
            .and_then(|other| Some((other, other.tracks.iter().find(|r| r.id == *track)?)));
        let Some((other, inner)) = found else {
            self.note(
                NoteKind::Nested,
                format!(
                    "{} is cut from track {track} of timeline {timeline}, which the project has \
                     not: it is a gap",
                    clip.id
                ),
            );
            return vec![];
        };
        if !inner.enabled {
            self.note(
                NoteKind::Disabled,
                format!("disabled nested track {track} is flattened as disabled clips"),
            );
        }
        let runs = runs(clip, rate, other.rate, source_in.scale, &inner.clips);
        let mut out = vec![];
        // For each clip of the track, the places in `out` of its first piece and its last.
        let mut placed: Vec<Option<(usize, usize)>> = vec![None; inner.clips.len()];
        for run in &runs {
            let Some(index) = run.clip else {
                continue;
            };
            let first = out.len();
            let mut made = self.cut(rate, clip, other.rate, &inner.clips[index], run);
            made.enabled &= inner.enabled;
            if made.nested().is_some() {
                let deeper = self.of(rate, &made, depth + 1);
                out.extend(deeper);
            } else {
                out.push(Piece::Clip(Box::new(made)));
            }
            if out.len() > first {
                let last = out.len() - 1;
                let was = placed[index].map_or(first, |(was, _)| was);
                placed[index] = Some((was, last));
            }
        }
        let plain = frame_for_frame(clip, rate, other.rate);
        self.transitions(clip, inner, &placed, plain, &mut out);
        out
    }

    /// What `clip` has of its own that is not composed with what it shows, noted.
    fn own(&mut self, clip: &Clip) {
        let id = &clip.id;
        if self.of_picture {
            if clip.transform != Transform::NONE {
                self.note(
                    NoteKind::Transform,
                    format!(
                        "where the picture of {id} is put is not carried: each clip that it is \
                         written as is put as it is on its own timeline"
                    ),
                );
            }
            if clip.crop != Crop::NONE {
                self.note(
                    NoteKind::Crop,
                    format!("what is cut away of the picture of {id} is not carried"),
                );
            }
            if clip.composite != Composite::Normal {
                self.note(
                    NoteKind::Composite,
                    format!("the composite mode of {id} is not carried"),
                );
            }
        } else if clip.gain_db != AudioParam::Fixed(0.0) || clip.pan != AudioParam::Fixed(0.0) {
            self.note(
                NoteKind::ClipSound,
                format!(
                    "the level and the pan of the sound of {id} are not carried: each clip that \
                     it is written as has its own"
                ),
            );
        }
    }

    /// The clip of the timeline of `clip`, of `rate`, that `run` of it shows of `from`, a clip
    /// of the track of a timeline of `inner` that it is cut from: `from` cut to those frames,
    /// at the speed of the one composed with that of the other, seen where both are, with the
    /// markers of both.
    fn cut(&mut self, rate: Rate, clip: &Clip, inner: Rate, from: &Clip, run: &Run) -> Clip {
        let length = run.to - run.from;
        // The frames of `from`, counted from its first, that the first and the last show.
        let (first, last) = (run.first - from.start, run.last - from.start);
        let mut made = from.clone();
        made.id = format!("{}.{}", clip.id, from.id);
        made.start = clip.start.saturating_add(run.from);
        made.length = length;
        made.enabled = clip.enabled && from.enabled;
        made.link.clone_from(&clip.link);
        if first != 0 {
            made.fade_in = 0;
            made.audio_fade_in = None;
        }
        if last != from.length - 1 {
            made.fade_out = 0;
            made.audio_fade_out = None;
        }
        let local = |frame: i64| {
            let distance = i128::from(frame) - i128::from(first);
            let span = i128::from(last) - i128::from(first);
            if span == 0 {
                return frame.saturating_sub(first);
            }
            let value = (distance * i128::from(length - 1) + span / 2) / span;
            i64::try_from(value).unwrap_or(if value < 0 { i64::MIN } else { i64::MAX })
        };
        if !clavilux_model::keyframes::KeyClock::of(from, self.project, inner).counts_source() {
            made.map_key_frames(local);
        }
        if let Some(begins) = from.source_in() {
            let reading = Reading::of(from);
            let scale = begins.scale;
            let ends = (
                reading.tick(first, inner, scale),
                reading.tick(last, inner, scale),
            );
            let earliest = self.pace_of(&mut made, rate, clip, from, ends, scale);
            if let Some(place) = made.source_in_mut() {
                *place = Time {
                    ticks: earliest,
                    scale,
                };
            }
        } else {
            // A title or a colour counts its own frames: its markers, from the first shown.
            made.markers = from
                .markers
                .iter()
                .filter(|marker| (first.min(last)..=first.max(last)).contains(&marker.at))
                .map(|marker| Marker {
                    at: local(marker.at),
                    length: (local(marker.at.saturating_add(marker.length)) - local(marker.at))
                        .abs(),
                    ..marker.clone()
                })
                .collect();
        }
        let outer = outer_markers(rate, clip, &made, run);
        made.markers.extend(outer);
        made
    }

    /// Gives `made`, which shows the places `ends` of its source (in ticks of `scale`) at its
    /// first frame and its last, the speed of `clip` composed with that of `from`, on a
    /// timeline of `rate`; and answers the earliest place of its source that it shows, where
    /// it begins in it.
    fn pace_of(
        &mut self,
        made: &mut Clip,
        rate: Rate,
        clip: &Clip,
        from: &Clip,
        ends: (i64, i64),
        scale: u32,
    ) -> i64 {
        let (at_first, at_last) = ends;
        let earliest = at_first.min(at_last);
        made.retime = None;
        (made.speed, made.reverse) = (Speed::ONE, false);
        match (pace(clip), pace(from)) {
            (Pace::Freeze, _) | (_, Pace::Freeze) => {
                made.retime = Some(Retime::still());
                return at_first;
            }
            (Pace::Constant(outer), Pace::Constant(inner)) => {
                let fits = composed(outer, inner)
                    .and_then(|speed| Some((speed.magnitude()?, speed.is_backward())));
                if let Some((speed, reverse)) = fits {
                    (made.speed, made.reverse) = (speed, reverse);
                    return earliest;
                }
            }
            _ => {}
        }
        if !self.mean_noted {
            self.mean_noted = true;
            self.note(
                NoteKind::SpeedPoints,
                "speed points are not carried through a clip of another timeline: each clip \
                 that it is written as plays at the mean speed of what it shows"
                    .into(),
            );
        }
        match mean(at_last - at_first, made.length, rate, scale) {
            Timing::Constant(speed) => {
                if let Some(magnitude) = speed.magnitude() {
                    (made.speed, made.reverse) = (magnitude, speed.is_backward());
                }
                earliest
            }
            Timing::Freeze | Timing::Variable(_) => {
                made.retime = Some(Retime::still());
                at_first
            }
        }
    }

    /// The transitions of `inner`, the track that `clip` is cut from, between two of its
    /// clips that are written one after the other in `out` (`placed` says where each clip of
    /// the track is written), put between them where `plain`, where the clip plays the track
    /// frame for frame, and noted otherwise.
    fn transitions(
        &mut self,
        clip: &Clip,
        inner: &Track,
        placed: &[Option<(usize, usize)>],
        plain: bool,
        out: &mut Vec<Piece>,
    ) {
        let index_of = |id: &str| inner.clips.iter().position(|c| c.id == id);
        let mut carried: Vec<(usize, Transition)> = vec![];
        for transition in &inner.transitions {
            let left = index_of(&transition.left).and_then(|i| placed[i]);
            let right = index_of(&transition.right).and_then(|i| placed[i]);
            if left.is_none() && right.is_none() {
                continue;
            }
            let meet = left.zip(right).and_then(|((_, last), (first, _))| {
                let (Piece::Clip(before), Piece::Clip(after)) = (&out[last], out.get(first)?)
                else {
                    return None;
                };
                (first == last + 1 && before.end() == after.start)
                    .then(|| (first, before.id.clone(), after.id.clone()))
            });
            if let Some((at, before, after)) = meet.filter(|_| plain) {
                let made = Transition {
                    id: format!("{}.{}", clip.id, transition.id),
                    left: before,
                    right: after,
                    ..transition.clone()
                };
                carried.push((at, made));
            } else {
                self.note(
                    NoteKind::Transition,
                    format!(
                        "transition {} of the timeline that {} is cut from is not carried: the \
                         clips that it is between are written cut",
                        transition.id, clip.id
                    ),
                );
            }
        }
        // From the last place back, so that the places before it stay where they are.
        carried.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        for (at, made) in carried {
            out.insert(at, Piece::Transition(made));
        }
    }
}

/// The one speed of a clip of `length` frames of `rate` whose last frame shows a place
/// `moved` ticks of `scale` after the place that its first shows: so far over the frames
/// between them. A freeze where it does not move, or lasts one frame.
#[allow(
    clippy::cast_precision_loss,
    reason = "a mean speed, written in thousandths"
)]
fn mean(moved: i64, length: i64, rate: Rate, scale: u32) -> Timing {
    let frames = length.saturating_sub(1);
    if frames <= 0 || moved == 0 || rate.num == 0 {
        return Timing::Freeze;
    }
    let per_frame = f64::from(scale) * f64::from(rate.den) / f64::from(rate.num);
    Timing::of_scalar(moved as f64 / (frames as f64 * per_frame))
}

/// The markers of `clip`, at places of the other timeline, that `run` of it shows, as markers
/// of `made`, the clip that the run is written as: at the places of its source that show
/// them, or at its own frames for a title or a colour.
fn outer_markers(rate: Rate, clip: &Clip, made: &Clip, run: &Run) -> Vec<Marker> {
    let reading = Reading::of(made);
    let scale = made.source_in().map(|time| time.scale);
    let place = |frame: i64| scale.map_or(frame, |scale| reading.tick(frame, rate, scale));
    clip.markers
        .iter()
        .filter_map(|marker| {
            let at = clip.frame_showing(marker.at, rate)?;
            if !(run.from..run.to).contains(&at) {
                return None;
            }
            let mut begins = place(at - run.from);
            let length = if marker.length == 0 {
                0
            } else {
                let end = clip
                    .frame_showing(marker.at.saturating_add(marker.length), rate)
                    .unwrap_or(if clip.reverse { 0 } else { clip.length })
                    .clamp(run.from, run.to);
                let end = place(end - run.from);
                let length = end.saturating_sub(begins).abs().max(1);
                begins = begins.min(end);
                length
            };
            Some(Marker {
                at: begins,
                length,
                ..marker.clone()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use clavilux_model::shared::shared;
    use clavilux_model::{
        Alignment, Angle, Multicam, SyncBy, Timecode, Timeline as ModelTimeline, TrackKind,
        TransitionKind,
    };
    use serde_json::json;

    use super::*;
    use crate::from_model::{self, timeline};
    use crate::ir::{self, Content, Item, Place};

    const SCALE: u32 = 15360;
    /// The ticks of a second of a timeline that a clip is cut from: 1024 to each of its frames.
    const NESTED: u32 = 25 * 1024;
    const PAL: Rate = Rate { num: 25, den: 1 };

    /// Frame `frames` of the media of the sample, of 25 a second, in ticks of 15360.
    fn media_at(frames: i64) -> Time {
        Time {
            ticks: PAL.ticks_of(frames, SCALE),
            scale: SCALE,
        }
    }

    /// The timeline `t2`, "Angles", of 25 frames a second: on its `V1` the media of the
    /// sample, `m1`, for its first 50 frames, and `wide.mov`, `m2`, from its frame 100 for the
    /// next 50, with a cut at frame 50; on its `A1` the media of the sample for 100 frames.
    fn angles() -> ModelTimeline {
        let mut angles = ModelTimeline::new("t2", "Angles", PAL);
        angles.tracks = shared(vec![
            Track::new("V1", TrackKind::Video).with_clips(vec![
                Clip::of_media("a1", "m1", media_at(0), 0, 50),
                Clip::of_media("a2", "m2", media_at(100), 50, 50),
            ]),
            Track::new("A1", TrackKind::Audio).with_clips(vec![Clip::of_media(
                "s1",
                "m1",
                media_at(0),
                0,
                100,
            )]),
        ]);
        // A multicam clip of one angle, its picture `V1` and its sound `A1`: a clip is cut from
        // no other timeline.
        angles.multicam = Some(Multicam {
            angles: vec![Angle {
                name: "Wide".into(),
                video: Some("V1".into()),
                audio: Some("A1".into()),
            }],
            sync: SyncBy::Timecode,
            bin: None,
        });
        angles
    }

    /// The sample project with `wide.mov` beside its media, with a timecode and a reel of its
    /// own, and [`angles`]; on `t1`, from its frame 10, `n1` shows `V1` of the angles from
    /// their frame `first` for `length` frames, and `n2`, linked to it, their `A1` the same.
    fn nested(first: i64, length: i64) -> Project {
        let mut project = Project::sample();
        let mut wide = project.media[0].clone();
        wide.id = "m2".into();
        wide.name = "wide.mov".into();
        wide.path = "C:/media/wide.mov".into();
        wide.facts.timecode = Some(Timecode {
            frame: 90000,
            drop_frame: false,
        });
        wide.facts.reel = Some("B002".into());
        project.media.push(wide);
        project.timelines.push(Shared::new(angles()));
        let from = Time {
            ticks: first * 1024,
            scale: NESTED,
        };
        let mut picture = Clip::of_nested("n1", "t2", "V1", from, 10, length);
        picture.link = Some("l1".into());
        let mut sound = Clip::of_nested("n2", "t2", "A1", from, 10, length);
        sound.link = Some("l1".into());
        project.timelines[0].tracks = shared(vec![
            Track::new("V1", TrackKind::Video).with_clips(vec![picture]),
            Track::new("A1", TrackKind::Audio).with_clips(vec![sound]),
        ]);
        project.next_id = 100;
        project
    }

    fn exported(project: &Project) -> ir::Timeline {
        timeline(project, "t1").unwrap()
    }

    /// The first track of `kind` of `timeline`.
    fn track(timeline: &ir::Timeline, kind: ir::TrackKind) -> &ir::Track {
        timeline
            .tracks
            .iter()
            .find(|track| track.kind == kind)
            .unwrap()
    }

    /// The items of a track in short: `gap 10`, `clip talk.mp4 30 20..50` with the frames of
    /// its media that a clip shows, `transition 5+5`.
    fn row(track: &ir::Track) -> Vec<String> {
        track
            .items
            .iter()
            .map(|item| match item {
                Item::Gap(gap) => format!("gap {}", gap.length),
                Item::Transition(t) => format!("transition {}+{}", t.before, t.after),
                Item::Clip(clip) => match &clip.content {
                    Content::Media { range, .. } => format!(
                        "clip {} {} {}..{}",
                        clip.name,
                        clip.length,
                        range.first_frame(PAL),
                        range.end_frame(PAL)
                    ),
                    other => format!("clip {} {} {other:?}", clip.name, clip.length),
                },
            })
            .collect()
    }

    /// The clips of a track.
    fn clips(track: &ir::Track) -> Vec<&ir::Clip> {
        track
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Clip(clip) => Some(&**clip),
                _ => None,
            })
            .collect()
    }

    /// The notes of a timeline in short: the name of the kind and the clip that it is of.
    fn noted(timeline: &ir::Timeline) -> Vec<(&'static str, String)> {
        timeline
            .notes
            .iter()
            .map(|note| {
                let place = match &note.place {
                    Place::Item { track, item } => format!("{track}/{item}"),
                    other => format!("{other:?}"),
                };
                (note.kind.name(), place)
            })
            .collect()
    }

    #[test]
    fn the_project_of_the_tests_is_one_that_the_model_takes() {
        let mut project = nested(20, 60);
        project.validate().unwrap();
    }

    #[test]
    fn a_clip_of_another_timeline_is_written_as_the_clip_that_it_shows_there() {
        let made = exported(&nested(5, 30));
        let video = track(&made, ir::TrackKind::Video);
        assert_eq!(row(video), ["gap 10", "clip talk.mp4 30 5..35"]);
        assert_eq!(
            row(track(&made, ir::TrackKind::Audio)),
            ["gap 10", "clip talk.mp4 30 5..35"]
        );
        let found = clips(video);
        let [clip] = found.as_slice() else {
            panic!("one clip");
        };
        assert_eq!(
            (clip.id.as_str(), clip.link.as_deref(), clip.enabled),
            ("n1.a1", Some("l1"), true)
        );
        assert_eq!(clip.timing, Timing::AS_SOURCE);
        // As the project keeps it: a clip of the media, which the studio reads back as one.
        let kept: Clip = serde_json::from_value(clip.native.clone().unwrap()).unwrap();
        assert_eq!(kept.media().map(String::as_str), Some("m1"));
        assert_eq!((kept.start, kept.length), (10, 30));
        // Only the media that it shows is listed.
        let media: Vec<&str> = made.media.iter().map(|media| media.id.as_str()).collect();
        assert_eq!(media, ["m1"]);
        assert_eq!(
            noted(&made),
            [
                ("nested", "V1/n1".to_owned()),
                ("nested", "A1/n2".to_owned())
            ]
        );
        assert!(made.notes[0]
            .reason
            .contains("track V1 of timeline \"Angles\""));
    }

    #[test]
    fn a_cut_of_the_other_timeline_within_the_clip_makes_two_clips_of_their_own_media() {
        let made = exported(&nested(20, 60));
        let video = track(&made, ir::TrackKind::Video);
        assert_eq!(
            row(video),
            [
                "gap 10",
                "clip talk.mp4 30 20..50",
                "clip wide.mov 30 100..130"
            ]
        );
        let ids: Vec<&str> = clips(video)
            .into_iter()
            .map(|clip| clip.id.as_str())
            .collect();
        assert_eq!(ids, ["n1.a1", "n1.a2"]);
        assert_eq!(
            row(track(&made, ir::TrackKind::Audio)),
            ["gap 10", "clip talk.mp4 60 20..80"]
        );
        // Each with the name, the timecode and the reel of its own media.
        let media: Vec<_> = made
            .media
            .iter()
            .map(|media| {
                (
                    media.id.as_str(),
                    media.name.as_str(),
                    media.start,
                    media.reel.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            media,
            [
                ("m1", "talk.mp4", None, None),
                ("m2", "wide.mov", Some(90000), Some("B002"))
            ]
        );
        assert!(made.notes[0].reason.contains("the 2 clips"));
    }

    #[test]
    fn the_speed_of_the_clip_is_composed_with_the_speed_of_what_it_shows() {
        let mut project = nested(20, 30);
        project.timelines[0].tracks[0].clips[0].speed = Speed { num: 2, den: 1 };
        // The second clip of the angles plays its media at half its speed.
        project.timelines[1].tracks[0].clips[1].speed = Speed { num: 1, den: 2 };
        let made = exported(&project);
        let video = track(&made, ir::TrackKind::Video);
        // Twice as fast, it shows frames 20 to 78 of the angles in 30 frames: 15 of the first
        // clip, and 15 of the second, which then plays its media as it is.
        assert_eq!(
            row(video),
            [
                "gap 10",
                "clip talk.mp4 15 20..50",
                "clip wide.mov 15 100..115"
            ]
        );
        let timings: Vec<&Timing> = clips(video).into_iter().map(|clip| &clip.timing).collect();
        assert_eq!(
            timings,
            [
                &Timing::Constant(SignedSpeed { num: 2, den: 1 }),
                &Timing::AS_SOURCE
            ]
        );
    }

    #[test]
    fn a_clip_that_plays_backward_shows_the_last_clip_first_each_backward() {
        let mut project = nested(20, 60);
        project.timelines[0].tracks[0].clips[0].reverse = true;
        let made = exported(&project);
        let video = track(&made, ir::TrackKind::Video);
        // From frame 79 of the angles down to frame 20: the second clip, then the first, each
        // from the earliest place that it shows.
        assert_eq!(
            row(video),
            [
                "gap 10",
                "clip wide.mov 30 100..130",
                "clip talk.mp4 30 20..50"
            ]
        );
        let backward = Timing::Constant(SignedSpeed { num: -1, den: 1 });
        let timings: Vec<&Timing> = clips(video).into_iter().map(|clip| &clip.timing).collect();
        assert_eq!(timings, [&backward, &backward]);
    }

    #[test]
    fn a_clip_that_is_held_on_one_picture_holds_the_picture_that_it_shows() {
        let mut project = nested(20, 10);
        project.timelines[0].tracks[0].clips[0].retime = Some(Retime::still());
        let made = exported(&project);
        let video = track(&made, ir::TrackKind::Video);
        assert_eq!(row(video), ["gap 10", "clip talk.mp4 10 20..21"]);
        assert_eq!(clips(video)[0].timing, Timing::Freeze);
    }

    #[test]
    fn a_transition_beside_a_clip_that_ends_in_a_gap_is_left_out_and_said() {
        // Frames 20 to 110 of the angles, the last 10 of which show nothing, and then a clip of
        // media that a dissolve leads into.
        let mut project = nested(20, 90);
        let video = &mut project.timelines[0].tracks[0];
        video.clips.push(Shared::new(Clip::of_media(
            "c5",
            "m1",
            media_at(0),
            100,
            40,
        )));
        video.transitions = vec![serde_json::from_value(json!({
            "id": "x5", "kind": TransitionKind::Dissolve, "left": "n1", "right": "c5",
            "length": 10, "align": Alignment::Center,
        }))
        .unwrap()];
        let made = exported(&project);
        assert_eq!(
            row(track(&made, ir::TrackKind::Video)),
            [
                "gap 10",
                "clip talk.mp4 30 20..50",
                "clip wide.mov 50 100..150",
                "gap 10",
                "clip talk.mp4 40 0..40"
            ]
        );
        assert!(noted(&made).contains(&("transition", "V1/x5".to_owned())));
    }

    #[test]
    fn what_a_clip_that_is_not_seen_shows_is_not_seen() {
        let mut project = nested(20, 60);
        project.timelines[1].tracks[0].clips[1].enabled = false;
        let seen = |project: &Project| -> Vec<bool> {
            let made = exported(project);
            clips(track(&made, ir::TrackKind::Video))
                .iter()
                .map(|clip| clip.enabled)
                .collect()
        };
        assert_eq!(seen(&project), [true, false]);
        project.timelines[0].tracks[0].clips[0].enabled = false;
        assert_eq!(seen(&project), [false, false]);
    }

    #[test]
    fn a_transition_of_the_other_timeline_is_carried_where_it_is_played_frame_for_frame() {
        let mut project = nested(20, 60);
        let dissolve: Transition = serde_json::from_value(json!({
            "id": "x1", "kind": TransitionKind::Dissolve, "left": "a1", "right": "a2",
            "length": 10, "align": Alignment::Center,
        }))
        .unwrap();
        project.timelines[1].tracks[0].transitions = vec![dissolve];
        let made = exported(&project);
        assert_eq!(
            row(track(&made, ir::TrackKind::Video)),
            [
                "gap 10",
                "clip talk.mp4 30 20..50",
                "transition 5+5",
                "clip wide.mov 30 100..130"
            ]
        );
        // Twice as fast, it is not carried, and it is said; past the end of what the track
        // holds, the clip shows nothing.
        project.timelines[0].tracks[0].clips[0].speed = Speed { num: 2, den: 1 };
        let made = exported(&project);
        assert_eq!(
            row(track(&made, ir::TrackKind::Video)),
            [
                "gap 10",
                "clip talk.mp4 15 20..50",
                "clip wide.mov 25 100..150",
                "gap 20"
            ]
        );
        assert!(noted(&made).contains(&("transition", "V1/n1".to_owned())));
    }

    #[test]
    fn a_clip_of_a_timeline_of_clips_of_another_is_followed_down_to_its_media() {
        let mut project = nested(20, 60);
        // `t3` shows the picture of the angles from their first frame for 100 frames, and `n1`
        // is cut from it instead.
        let mut through = ModelTimeline::new("t3", "Through", PAL);
        let all = Time {
            ticks: 0,
            scale: NESTED,
        };
        through.tracks = shared(vec![Track::new("V1", TrackKind::Video)
            .with_clips(vec![Clip::of_nested("b1", "t2", "V1", all, 0, 100)])]);
        project.timelines.push(Shared::new(through));
        let outer = &mut project.timelines[0].tracks[0].clips[0];
        if let Source::Nested { timeline, .. } = &mut outer.source {
            *timeline = "t3".into();
        }
        let made = exported(&project);
        let video = track(&made, ir::TrackKind::Video);
        assert_eq!(
            row(video),
            [
                "gap 10",
                "clip talk.mp4 30 20..50",
                "clip wide.mov 30 100..130"
            ]
        );
        let ids: Vec<&str> = clips(video)
            .into_iter()
            .map(|clip| clip.id.as_str())
            .collect();
        assert_eq!(ids, ["n1.b1.a1", "n1.b1.a2"]);
    }

    #[test]
    fn a_marker_of_the_clip_is_carried_on_the_clip_that_shows_its_place() {
        let mut project = nested(20, 60);
        // Frame 65 of the angles is frame 15 of their second clip, shown at frame 45 of `n1`.
        project.timelines[0].tracks[0].clips[0].markers = vec![Marker {
            name: "Look".into(),
            ..Marker::at("", 65 * 1024)
        }];
        let made = exported(&project);
        let marked: Vec<(&str, i64, &str)> = clips(track(&made, ir::TrackKind::Video))
            .into_iter()
            .flat_map(|clip| {
                clip.markers
                    .iter()
                    .map(move |marker| (clip.id.as_str(), marker.at, marker.name.as_str()))
            })
            .collect();
        assert_eq!(marked, [("n1.a2", 15, "Look")]);
    }

    #[test]
    fn otio_writes_the_clips_that_a_clip_of_another_timeline_shows() {
        let made = exported(&nested(20, 60));
        let read = crate::otio::import(&crate::otio::export(&made).text).unwrap();
        for kind in [ir::TrackKind::Video, ir::TrackKind::Audio] {
            assert_eq!(row(track(&read, kind)), row(track(&made, kind)), "{kind:?}");
        }
        assert_eq!(
            row(track(&read, ir::TrackKind::Video))[2],
            "clip wide.mov 30 100..130"
        );
    }

    #[test]
    fn fcpxml_writes_the_clips_that_a_clip_of_another_timeline_shows() {
        let made = exported(&nested(20, 60));
        let text = crate::fcpxml::export(&made).text;
        let read = crate::fcpxml::import(&text).unwrap();
        assert_eq!(
            row(track(&read, ir::TrackKind::Video)),
            [
                "gap 10",
                "clip talk.mp4 30 20..50",
                "clip wide.mov 30 100..130"
            ]
        );
        assert!(text.contains("name=\"wide.mov\""));
    }

    #[test]
    fn an_edl_writes_the_clips_that_a_clip_of_another_timeline_shows_with_their_reels() {
        let made = exported(&nested(20, 60));
        let text = crate::edl::export(&made, "V1").unwrap().text;
        let events: Vec<Vec<&str>> = text
            .lines()
            .filter(|line| line.starts_with("00"))
            .map(|line| line.split_whitespace().collect())
            .collect();
        // The media of the sample has no timecode, and is counted from 00:00:00:00; the other
        // starts at an hour and has a reel of its own.
        let first = [
            "001",
            "talk",
            "V",
            "C",
            "00:00:00:20",
            "00:00:02:00",
            "00:00:00:10",
            "00:00:01:15",
        ];
        let second = [
            "002",
            "B002",
            "V",
            "C",
            "01:00:04:00",
            "01:00:05:05",
            "00:00:01:15",
            "00:00:02:20",
        ];
        assert_eq!(events, [first, second]);
        assert!(text.contains("* FROM CLIP NAME:  wide.mov"));
    }

    #[test]
    fn a_timeline_without_clips_of_other_timelines_is_exchanged_as_before() {
        let plain = from_model::tests::cut();
        // Another timeline, cut from a track of the first, changes nothing of the first.
        let mut beside = plain.clone();
        let mut other = ModelTimeline::new("t2", "Other", PAL);
        let all = Time {
            ticks: 0,
            scale: NESTED,
        };
        other.tracks = shared(vec![Track::new("V1", TrackKind::Video)
            .with_clips(vec![Clip::of_nested("n9", "t1", "V1", all, 0, 100)])]);
        beside.timelines.push(Shared::new(other));
        let (before, after) = (exported(&plain), exported(&beside));
        assert_eq!(before, after);
        assert_eq!(
            crate::otio::export(&before).text,
            crate::otio::export(&after).text
        );
        assert_eq!(
            crate::fcpxml::export(&before).text,
            crate::fcpxml::export(&after).text
        );
        assert!(!noted(&after).iter().any(|(kind, _)| *kind == "nested"));
        // And its EDL is the one written by hand before there were such clips.
        let at_one_hour = from_model::tests::starting(&beside, 90000, false);
        assert_eq!(
            crate::edl::export(&at_one_hour, "V1").unwrap().text,
            crate::edl::tests::CUT
        );
    }
}
