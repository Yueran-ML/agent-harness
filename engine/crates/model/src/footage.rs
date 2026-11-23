//! The facts of what a clip is cut from: how long it lasts, and what it has of picture and of
//! sound.
//!
//! A clip of media is cut from a file of the project, and those facts are what was found in
//! the file ([`crate::project::Facts`]). Whoever needs them of a clip asks [`footage`], and
//! does not look the media of the clip up among those of the project: so that a clip that is
//! cut from something else than a file is answered here, once, and not at each place that
//! asks. A clip of a title or of a colour is cut from nothing, and has none.
//!
//! A clip of a track of another timeline ([`crate::project::Source::Nested`]) is cut from
//! that track as from media that lasts as long as that timeline does now, at the rate of that
//! timeline, with a picture of its size or sound of the channels of the track
//! ([`Footage::of_track`]).
//!
//! Where a clip begins in what it is cut from is the clip's own: [`Clip::source_in`], in ticks
//! of the scale of the `duration` here.

use crate::project::{Clip, Media, Project, Source, Timeline, Track, TrackKind};
use crate::time::{Rate, Time};

/// How many timelines deep a clip that is cut from a track of another timeline
/// ([`crate::project::Source::Nested`]) is followed into what that track shows, where the clip
/// that the track holds there is cut from a track of a timeline in its turn. A project that
/// is read has no timeline inside itself (`not_inside_itself` in [`crate::ops`]), so the
/// following ends; this ends it in a project that was not checked, and in one that goes
/// deeper, below which a clip shows nothing and sounds of nothing.
///
/// It is one bound for all who follow: whoever finds what such a clip shows, and the keys
/// that its pictures are kept by, which have nothing in them of what is below it. One who
/// showed something from deeper than the keys follow would be answered with pictures of
/// before.
pub const DEEPEST: u8 = 8;

/// The parts that a frame of a timeline is counted in where a clip is cut from a track of it
/// ([`crate::project::Source::Nested`]). The place where such a clip begins counts ticks of
/// [`nested_scale`] of that timeline, `rate.num * PARTS` a second, so that each of its frames
/// is a whole number of ticks, `rate.den * PARTS`, and a place between two of its frames, at
/// which a clip that plays slower than it begins once it is slipped, is held to a tick.
pub const PARTS: u32 = 1024;

/// The scale that the place where a clip of a track of a timeline of `rate` begins is counted
/// in ([`PARTS`]). None of a rate of more frames than it holds.
#[must_use]
pub fn nested_scale(rate: Rate) -> Option<u32> {
    rate.num.checked_mul(PARTS)
}

/// The place `ticks`, in the scale of a timeline of `from` ([`nested_scale`]), as a place in
/// that of the same timeline at `to`: at the same frame of it, and as far into that frame. The
/// clips of a timeline keep their frames when its rate is changed, so what such a place shows
/// stays. A place on a frame goes across exactly, both ways; one between two frames is rounded
/// down to a tick of `to`.
#[must_use]
pub fn nested_place(ticks: i64, from: Rate, to: Rate) -> i64 {
    let old = i128::from(from.den) * i128::from(PARTS);
    let new = i128::from(to.den) * i128::from(PARTS);
    let place = i128::from(ticks);
    let (whole, part) = (place.div_euclid(old), place.rem_euclid(old));
    let moved = whole * new + part * i128::from(to.den) / i128::from(from.den);
    let most = if ticks < 0 { i64::MIN } else { i64::MAX };
    i64::try_from(moved).unwrap_or(most)
}

/// What a clip is cut from, as far as its length, its picture and its sound go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Footage {
    /// How long it lasts. A clip begins in it at a place in ticks of this scale.
    pub duration: Time,
    /// Its picture, if it has one.
    pub picture: Option<FootagePicture>,
    /// Its sound, if it has any.
    pub sound: Option<FootageSound>,
}

/// The picture of what a clip is cut from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FootagePicture {
    /// Its rate of frames.
    pub rate: Rate,
    /// Its width and its height in pixels as it is shown upright: one that is turned a
    /// quarter has its stored width for its height.
    pub size: (u32, u32),
    /// Whether it is a single still image, which shows one picture however it is played.
    pub still: bool,
}

/// The sound of what a clip is cut from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FootageSound {
    /// Its samples a second.
    pub rate: u32,
    /// How many channels it has.
    pub channels: u16,
}

impl Footage {
    /// The facts of `media`, as those of what a clip of it is cut from.
    #[must_use]
    pub fn of_media(media: &Media) -> Self {
        let facts = &media.facts;
        Self {
            duration: facts.duration,
            picture: facts.video.as_ref().map(|video| FootagePicture {
                rate: video.rate,
                size: if video.rotation.rem_euclid(180) == 90 {
                    (video.height, video.width)
                } else {
                    (video.width, video.height)
                },
                still: video.still,
            }),
            sound: facts.audio.as_ref().map(|audio| FootageSound {
                rate: audio.rate,
                channels: audio.channels,
            }),
        }
    }

    /// The facts of `track` of `timeline`, as those of what a clip of that track is cut from
    /// ([`crate::project::Source::Nested`]), its length in ticks of `scale`.
    ///
    /// It lasts as the timeline does now, to the end of the last clip or subtitle of any of
    /// its tracks ([`crate::resolve::duration`]) and not of `track` alone: the tracks of a
    /// timeline are side by side in one time, so a clip that is given another track of it
    /// keeps its place and its length, and shows nothing where that track has nothing. A
    /// track of picture has the size and the rate of the timeline, and no sound; a track of
    /// sound has the rate of samples of the timeline and its own channels, and no picture.
    ///
    /// The scale is that of the place where the clip begins ([`Clip::source_in`]). A project
    /// holds it to the frames of the timeline in [`PARTS`] parts ([`nested_scale`]; checked in
    /// `check_nested` of [`crate::ops`], and kept when the rate of the timeline is changed),
    /// which makes each frame a whole number of ticks; in any other, as in a project that was
    /// not checked, the length is rounded down to a tick, as the place of a frame is
    /// ([`Rate::ticks_of`]).
    ///
    /// None for a track of subtitles, of which no clip is cut, and for a timeline without a
    /// rate or a scale of 0, in which nothing is counted.
    #[must_use]
    pub fn of_track(timeline: &Timeline, track: &Track, scale: u32) -> Option<Self> {
        if timeline.rate.num == 0 || timeline.rate.den == 0 || scale == 0 {
            return None;
        }
        let frames = crate::resolve::duration(timeline);
        let duration = Time {
            ticks: timeline.rate.ticks_of(frames, scale),
            scale,
        };
        match track.kind {
            TrackKind::Video => Some(Self {
                duration,
                picture: Some(FootagePicture {
                    rate: timeline.rate,
                    size: (timeline.width, timeline.height),
                    still: false,
                }),
                sound: None,
            }),
            TrackKind::Audio => Some(Self {
                duration,
                picture: None,
                sound: Some(FootageSound {
                    rate: timeline.sample_rate,
                    channels: u16::from(track.audio.channels),
                }),
            }),
            TrackKind::Subtitle => None,
        }
    }

    /// Whether it lasts: it is not a still, which shows one picture however it is played.
    /// Only a clip of what lasts has speed points, and only what lasts has an end that a clip
    /// must stay before.
    #[must_use]
    pub fn lasts(&self) -> bool {
        !self.picture.is_some_and(|picture| picture.still)
    }
}

/// The facts of what `clip` is cut from, in `project`. None for a clip that is cut from
/// nothing, a title or a colour, and for one whose media, or whose timeline or its track, the
/// project has not.
///
/// A clip that is cut from something has a place where it begins in it ([`Clip::source_in`]):
/// so `clip.source_in().is_some()` and none here says that what it is cut from is missing.
///
/// A clip that is cut from a track of another timeline ([`Source::Nested`]) has the facts of
/// that track as the timeline is now ([`Footage::of_track`]), in the scale of the place where
/// the clip begins. So it is trimmed, slipped and given speed points as far as that timeline
/// lasts now, as a clip of media is as far as its media lasts. A project is not held to that
/// when it is read (`check_nested` in [`crate::ops`]): the other timeline may have been made
/// shorter since, and past its end the clip shows nothing.
#[must_use]
pub fn footage(project: &Project, clip: &Clip) -> Option<Footage> {
    match &clip.source {
        Source::Media { media, .. } => {
            let found = project.media.iter().find(|m| m.id == *media)?;
            Some(Footage::of_media(found))
        }
        Source::Nested {
            timeline,
            track,
            source_in,
        } => {
            let other = project.timelines.iter().find(|t| t.id == *timeline)?;
            let named = other.tracks.iter().find(|r| r.id == *track)?;
            Footage::of_track(other, named, source_in.scale)
        }
        Source::Title { .. } | Source::Color { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{apply, in_source, Op, OpError};
    use crate::project::Rgba;
    use crate::time::Speed;

    /// The sample with another timeline, `t2`, of 25 frames a second, 1280 by 720 and 44100
    /// samples a second, whose track of picture `V2` holds 100 frames of the media of the
    /// sample, and whose track of sound `A2` nothing; and a clip `c9` of `track` of it from
    /// its frame `first` for `length` frames, in ticks of 25600 a second, 1024 a frame.
    fn nested(track: &str, first: i64, length: i64) -> (Project, Clip) {
        let mut project = Project::sample();
        let mut other = Timeline::new("t2", "Angles", Rate { num: 25, den: 1 });
        other.width = 1280;
        other.height = 720;
        other.sample_rate = 44100;
        let begins = Time {
            ticks: 0,
            scale: 15360,
        };
        let inner = Clip::of_media("c8", "m1", begins, 0, 100);
        other.tracks = crate::shared::shared(vec![
            Track::new("V2", TrackKind::Video).with_clips(vec![inner]),
            Track::new("A2", TrackKind::Audio),
        ]);
        // A multicam clip, whose angles are its tracks: a clip is cut from no other timeline.
        other.multicam = Some(crate::Multicam {
            angles: other
                .tracks
                .iter()
                .enumerate()
                .map(|(at, track)| crate::Angle {
                    name: format!("Angle {}", at + 1),
                    video: (track.kind == TrackKind::Video).then(|| track.id.clone()),
                    audio: (track.kind == TrackKind::Audio).then(|| track.id.clone()),
                })
                .collect(),
            sync: crate::SyncBy::Timecode,
            bin: None,
        });
        project.timelines.push(crate::Shared::new(other));
        project.next_id = 20;
        let begins = Time {
            ticks: first * 1024,
            scale: 25600,
        };
        let clip = Clip::of_nested("c9", "t2", track, begins, 500, length);
        (project, clip)
    }

    #[test]
    fn a_clip_of_a_track_of_picture_of_a_timeline_has_the_length_the_size_and_the_rate_of_it() {
        let (project, clip) = nested("V2", 0, 50);
        let found = footage(&project, &clip).unwrap();
        // 100 frames of 1024 ticks, in the scale of where the clip begins.
        let whole = Time {
            ticks: 102_400,
            scale: 25600,
        };
        assert_eq!(found.duration, whole);
        let picture = found.picture.unwrap();
        assert_eq!(picture.rate, Rate { num: 25, den: 1 });
        assert_eq!(picture.size, (1280, 720));
        assert_eq!(
            (picture.still, found.sound, found.lasts()),
            (false, None, true)
        );
    }

    #[test]
    fn a_clip_of_a_track_of_sound_of_a_timeline_has_its_samples_and_the_channels_of_the_track() {
        let (project, clip) = nested("A2", 0, 50);
        let found = footage(&project, &clip).unwrap();
        let channels = u16::from(project.timelines[1].tracks[1].audio.channels);
        assert_eq!(found.picture, None);
        assert_eq!(
            found.sound.map(|sound| (sound.rate, sound.channels)),
            Some((44100, channels))
        );
        // It lasts as the timeline does, though its own track holds nothing.
        assert_eq!(found.duration.ticks, 102_400);
    }

    #[test]
    fn the_length_of_a_timeline_is_in_the_scale_of_where_the_clip_begins_rounded_down() {
        let (mut project, mut clip) = nested("V2", 0, 50);
        project.timelines[1].tracks[0].clips[0].length = 99;
        *clip.source_in_mut().unwrap() = Time {
            ticks: 0,
            scale: 15360,
        };
        // 15360 ticks a second are 614.4 a frame: 99 frames are 60825.6 ticks.
        let whole = Time {
            ticks: 60825,
            scale: 15360,
        };
        assert_eq!(
            footage(&project, &clip).map(|found| found.duration),
            Some(whole)
        );
    }

    #[test]
    fn a_clip_whose_timeline_or_whose_track_is_gone_has_no_footage_and_begins_somewhere() {
        let (mut project, clip) = nested("V2", 0, 50);
        project.timelines[1].tracks.remove(0);
        assert_eq!(footage(&project, &clip), None);
        project.timelines.remove(1);
        assert_eq!(footage(&project, &clip), None);
        assert_ne!(clip.source_in(), None);
    }

    #[test]
    fn a_clip_of_a_timeline_lies_inside_it_as_far_as_it_lasts_now_and_no_further() {
        let rate = Rate { num: 25, den: 1 };
        // Frames 50 to 99 of the 100 that the timeline lasts: its last 50.
        let (project, clip) = nested("V2", 50, 50);
        let found = footage(&project, &clip).unwrap();
        assert_eq!(in_source(&found, rate, &clip, 0, 0), Ok(()));
        // It has 50 frames before it for handles, and none after.
        assert_eq!(in_source(&found, rate, &clip, 50, 0), Ok(()));
        assert_eq!(in_source(&found, rate, &clip, 51, 0), Err("before_start"));
        assert_eq!(in_source(&found, rate, &clip, 0, 1), Err("past_end"));
        // A frame longer, it would show a frame past the end.
        let (project, longer) = nested("V2", 50, 51);
        let found = footage(&project, &longer).unwrap();
        assert_eq!(in_source(&found, rate, &longer, 0, 0), Err("past_end"));
        // At twice the speed it shows twice as much: 25 frames show the last 50.
        let (project, mut fast) = nested("V2", 50, 25);
        fast.speed = Speed { num: 2, den: 1 };
        let found = footage(&project, &fast).unwrap();
        assert_eq!(in_source(&found, rate, &fast, 0, 0), Ok(()));
        fast.length = 26;
        assert_eq!(in_source(&found, rate, &fast, 0, 0), Err("past_end"));
    }

    #[test]
    fn a_clip_of_a_timeline_that_was_made_shorter_since_is_still_a_clip_of_the_project() {
        let (mut project, clip) = nested("V2", 50, 50);
        let put = Op::InsertClip {
            timeline: "t1".into(),
            track: "V1".into(),
            clip,
        };
        apply(&mut project, put).unwrap();
        // The other timeline now ends before the place where the clip begins in it.
        project.timelines[1].tracks[0].clips[0].length = 10;
        assert_eq!(project.validate(), Ok(()));
        let rate = project.timelines[0].rate;
        let clip = project.timelines[0].tracks[0].clips.last().unwrap();
        let found = footage(&project, clip).unwrap();
        assert_eq!(found.duration.ticks, 10 * 1024);
        assert_eq!(in_source(&found, rate, clip, 0, 0), Err("past_end"));
    }

    /// A trim of clip `c1` of the sample that makes it begin a second into its source.
    fn trim() -> Op {
        Op::TrimClip {
            timeline: "t1".into(),
            id: "c1".into(),
            source_in: Some(Time {
                ticks: 15360,
                scale: 15360,
            }),
            start: 0,
            length: 50,
        }
    }

    /// The first clip of picture of the sample, and the sample.
    fn sample() -> (Project, Clip) {
        let project = Project::sample();
        let clip = Clip::clone(&project.timelines[0].tracks[0].clips[0]);
        (project, clip)
    }

    #[test]
    fn the_footage_of_a_clip_of_media_is_what_was_found_in_its_file() {
        let (project, clip) = sample();
        let facts = &project.media[0].facts;
        let found = footage(&project, &clip).unwrap();
        assert_eq!(found, Footage::of_media(&project.media[0]));
        assert_eq!(found.duration, facts.duration);
        let picture = found.picture.unwrap();
        assert_eq!(picture.rate, facts.video.as_ref().unwrap().rate);
        assert_eq!(picture.size, (1920, 1080));
        assert_eq!(
            found.sound.map(|sound| (sound.rate, sound.channels)),
            Some((48000, 2))
        );
        assert_eq!((picture.still, found.lasts()), (false, true));
    }

    #[test]
    fn a_picture_turned_a_quarter_has_its_stored_width_for_its_height() {
        let (mut project, clip) = sample();
        for (rotation, size) in [(0, (1920, 1080)), (90, (1080, 1920)), (180, (1920, 1080))] {
            project.media[0].facts.video.as_mut().unwrap().rotation = rotation;
            let picture = footage(&project, &clip).unwrap().picture.unwrap();
            assert_eq!(picture.size, size, "turned {rotation}");
        }
        project.media[0].facts.video.as_mut().unwrap().rotation = 270;
        let picture = footage(&project, &clip).unwrap().picture.unwrap();
        assert_eq!(picture.size, (1080, 1920));
    }

    #[test]
    fn a_still_does_not_last_and_sound_alone_does() {
        let (mut project, clip) = sample();
        project.media[0].facts.video.as_mut().unwrap().still = true;
        assert_eq!(
            footage(&project, &clip).as_ref().map(Footage::lasts),
            Some(false)
        );
        project.media[0].facts.video = None;
        let found = footage(&project, &clip).unwrap();
        assert_eq!((found.picture, found.lasts()), (None, true));
    }

    #[test]
    fn a_title_a_colour_and_a_clip_of_media_that_is_gone_have_no_footage() {
        let (mut project, clip) = sample();
        let colour = Clip::new(
            "c9",
            Source::Color {
                color: Rgba([0, 0, 0, 255]),
            },
            0,
            10,
        );
        assert_eq!(footage(&project, &colour), None);
        assert_eq!(colour.source_in(), None);
        project.media.clear();
        assert_eq!(footage(&project, &clip), None);
        // It begins somewhere all the same: what it is cut from is missing.
        assert_ne!(clip.source_in(), None);
    }

    #[test]
    fn a_trim_sets_where_a_clip_of_media_begins_in_it() {
        let (mut project, _) = sample();
        apply(&mut project, trim()).unwrap();
        let trimmed = &project.timelines[0].tracks[0].clips[0];
        assert_eq!(trimmed.source_in().map(|time| time.ticks), Some(15360));
        assert_eq!((trimmed.start, trimmed.length), (0, 50));
    }

    #[test]
    fn a_trim_of_where_a_colour_begins_is_refused_by_the_name_of_the_clip() {
        let (mut project, _) = sample();
        project.timelines[0].tracks[0].clips[0].source = Source::Color {
            color: Rgba([0, 0, 0, 255]),
        };
        let before = project.clone();
        assert_eq!(
            apply(&mut project, trim()),
            Err(OpError::Source { clip: "c1".into() })
        );
        assert_eq!(project, before);
    }
}
