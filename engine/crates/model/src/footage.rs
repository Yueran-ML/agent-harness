//! The facts of what a clip is cut from: how long it lasts, and what it has of picture and of
//! sound.
//!
//! A clip of media is cut from a file of the project, and those facts are what was found in
//! the file ([`crate::project::Facts`]). Whoever needs them of a clip asks [`footage`], and
//! does not look the media of the clip up among those of the project: so that a clip that is
//! cut from something else than a file is answered here, once, and not at each place that
//! asks. A clip of a title or of a colour is cut from nothing, and has none.
//!
//! Where a clip begins in what it is cut from is the clip's own: [`Clip::source_in`], in ticks
//! of the scale of the `duration` here.

use crate::project::{Clip, Media, Project};
use crate::time::{Rate, Time};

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

    /// Whether it lasts: it is not a still, which shows one picture however it is played.
    /// Only a clip of what lasts has speed points, and only what lasts has an end that a clip
    /// must stay before.
    #[must_use]
    pub fn lasts(&self) -> bool {
        !self.picture.is_some_and(|picture| picture.still)
    }
}

/// The facts of what `clip` is cut from, in `project`. None for a clip that is cut from
/// nothing, a title or a colour, and for one whose media the project has not.
///
/// A clip that is cut from something has a place where it begins in it ([`Clip::source_in`]):
/// so `clip.source_in().is_some()` and none here says that what it is cut from is missing.
///
/// Not yet: a clip that is cut from a track of another timeline
/// ([`crate::project::Source::Nested`]) has none either, until it is settled how long such a
/// track lasts and how large its picture is. So whoever asks takes it as a clip whose source
/// is missing: it is not trimmed, slipped or given speed points, and has no handles.
#[must_use]
pub fn footage(project: &Project, clip: &Clip) -> Option<Footage> {
    let media = clip.media()?;
    let found = project.media.iter().find(|m| m.id == *media)?;
    Some(Footage::of_media(found))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{apply, Op, OpError};
    use crate::project::{Rgba, Source};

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
        let clip = project.timelines[0].tracks[0].clips[0].clone();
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
