//! Media in sync by their source timecode, as the Sync Bin of the Cut page shows them and
//! Source Overwrite puts them on a timeline (Reference Manual 20, pp. 563–564 and 572–575):
//! for the clip under the playhead, the frame of each medium whose timecode is the one that the
//! playhead shows.
//!
//! A frame of media is known by its timecode: the number of its first frame
//! ([`crate::project::Facts::timecode`]) and as many after that as it is from the first. Two
//! frames are in sync where their numbers are the same time of timecode: each number divided by
//! the frames that a second of timecode has at the rate of its media ([`Timecode::nominal`]),
//! so a camera of 50 frames a second is in sync with one of 25 at every other frame of its own.
//! Media with no timecode, no picture or a still picture is in sync with nothing. The clock of
//! timecode is not followed past midnight: a shoot that runs over it is in sync up to it.
//!
//! The clip under the playhead is the one that the timeline monitor shows there: on the highest
//! track of picture that is enabled and has an enabled clip at the frame.

use std::cmp::Ordering;

use crate::project::{Clip, Id, Media, Project, Source, Timeline, TrackKind};
use crate::span::{media_frame, source_tick};
use crate::time::{Rate, Time};
use crate::timecode::Timecode;

/// A place on the clock of timecode: the number of a frame from `00:00:00:00`, and the frames
/// that a second of timecode has where it is counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// The number of the frame.
    pub number: i64,
    /// The frames of a second of timecode where it is counted ([`Timecode::nominal`]), at
    /// least 1.
    pub nominal: i64,
    /// Whether the source skips labels at non-tenth minutes.
    pub drop_frame: bool,
}

impl Stamp {
    /// The number of the frame, counted at `nominal` frames a second of timecode, that this
    /// place is in: rounded down.
    #[must_use]
    pub fn at(self, nominal: i64) -> i64 {
        self.counted(nominal, false)
    }

    fn counted(self, nominal: i64, drop_frame: bool) -> i64 {
        if nominal == self.nominal && drop_frame == self.drop_frame {
            return self.number;
        }
        let (fps, dest) = (i128::from(self.nominal.max(1)), i128::from(nominal.max(1)));
        let mut label = i128::from(self.number);
        if self.drop_frame {
            let skipped = 2 * (fps / 30);
            let ten = 600 * fps - 9 * skipped;
            let minute = 60 * fps - skipped;
            let rest = label.rem_euclid(ten);
            label += skipped * (9 * label.div_euclid(ten) + (rest - skipped).max(0) / minute);
        }
        let mut index = (label * dest).div_euclid(fps);
        if drop_frame {
            let minute = index.div_euclid(60 * dest);
            let skipped = 2 * (dest / 30);
            if minute.rem_euclid(10) != 0 {
                index = index.max(minute * 60 * dest + skipped);
            }
            index -= skipped * (minute - minute.div_euclid(10));
        }
        i64::try_from(index).unwrap_or(if index < 0 { i64::MIN } else { i64::MAX })
    }
}

/// What media has of timecode: the number of its first frame, the rate and the count of the
/// frames of its picture, and how long it lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coded {
    /// The timecode of its first frame.
    pub first: Timecode,
    /// The rate of its picture.
    pub rate: Rate,
    /// How many frames its picture has.
    pub frames: i64,
    /// How long it lasts: a place in it is in ticks of this scale.
    pub duration: Time,
}

impl Coded {
    /// The timecode of `media`: none where it says none, or has no picture that moves.
    #[must_use]
    pub fn of(media: &Media) -> Option<Coded> {
        let first = media.facts.timecode?;
        let video = media.facts.video.as_ref().filter(|video| !video.still)?;
        let duration = media.facts.duration;
        if duration.ticks < 1 || video.rate.num == 0 || video.rate.den == 0 {
            return None;
        }
        let frames = media_frame(duration.ticks - 1, video.rate, duration) + 1;
        Some(Coded {
            first,
            rate: video.rate,
            frames,
            duration,
        })
    }

    /// The frames of a second of its timecode.
    #[must_use]
    pub fn nominal(&self) -> i64 {
        Timecode::nominal(self.rate)
    }

    /// The place on the clock of its frame `frame`, counted from its first.
    #[must_use]
    pub fn stamp(&self, frame: i64) -> Stamp {
        Stamp {
            number: self.first.frame.saturating_add(frame),
            nominal: self.nominal(),
            drop_frame: self.first.drop_frame,
        }
    }

    /// Its frame, counted from its first, that is at `stamp`: one before its first or after its
    /// last where it has none there.
    #[must_use]
    pub fn frame_at(&self, stamp: Stamp) -> i64 {
        stamp
            .counted(self.nominal(), self.first.drop_frame)
            .saturating_sub(self.first.frame)
    }

    /// Whether it has its frame `frame`.
    #[must_use]
    pub fn has(&self, frame: i64) -> bool {
        (0..self.frames).contains(&frame)
    }

    /// Where its frame `frame` begins, in ticks of the scale of its duration.
    #[must_use]
    pub fn tick_of(&self, frame: i64) -> i64 {
        self.rate.ticks_of(frame, self.duration.scale)
    }
}

/// The clip under the playhead, which other media are put in sync with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    /// The place of its track among the tracks of the timeline, counted from the first of all.
    pub track: usize,
    /// The clip.
    pub clip: Id,
    /// The frame of the timeline that it starts at.
    pub start: i64,
    /// The frame after its last.
    pub end: i64,
    /// The media that it is cut from.
    pub media: Id,
    /// The place on the clock that the playhead shows of it.
    pub stamp: Stamp,
}

/// Why there is no clip under the playhead to put media in sync with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoReference {
    /// No track of picture has a clip at the frame.
    NothingAt,
    /// The clip there is not cut from media with timecode: the media, or the clip where it is
    /// cut from none.
    NoTimecode(Id),
}

/// The clip under the playhead at `frame` of `timeline`, with the place on the clock that it
/// shows there.
///
/// # Errors
/// There is no clip there, or it is not cut from media with timecode.
pub fn reference(
    project: &Project,
    timeline: &Timeline,
    frame: i64,
) -> Result<Reference, NoReference> {
    let found = timeline
        .tracks
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, track)| track.kind == TrackKind::Video && track.enabled)
        .find_map(|(index, track)| {
            track
                .clips
                .iter()
                .find(|clip| {
                    clip.enabled
                        && !matches!(clip.source, Source::Title { .. })
                        && clip.start <= frame
                        && frame < clip.end()
                })
                .map(|clip| (index, clip))
        });
    let Some((track, clip)) = found else {
        return Err(NoReference::NothingAt);
    };
    let Source::Media { media, .. } = &clip.source else {
        return Err(NoReference::NoTimecode(clip.id.clone()));
    };
    let coded = project
        .media
        .iter()
        .find(|item| item.id == *media)
        .and_then(|media| Coded::of(media))
        .ok_or_else(|| NoReference::NoTimecode(media.clone()))?;
    Ok(Reference {
        track,
        clip: clip.id.clone(),
        start: clip.start,
        end: clip.end(),
        media: media.clone(),
        stamp: stamp_of(clip, &coded, frame, timeline.rate),
    })
}

/// The place on the clock that frame `frame` of a timeline of `rate` shows of `clip`, which is
/// cut from media of timecode `coded`.
#[must_use]
pub fn stamp_of(clip: &Clip, coded: &Coded, frame: i64, rate: Rate) -> Stamp {
    let tick = source_tick(clip, frame - clip.start, rate, coded.duration.scale);
    coded.stamp(media_frame(tick, coded.rate, coded.duration))
}

/// A medium that has a frame at the place on the clock under the playhead.
#[derive(Clone, Debug, PartialEq)]
pub struct Synced<'p> {
    /// The media.
    pub media: &'p Media,
    /// Its frame there, counted from its first.
    pub frame: i64,
    /// Whether it is the media of the clip under the playhead.
    pub current: bool,
}

/// The media of the project that have a frame at the place on the clock under the playhead,
/// each with that frame, in the order of the Sync Bin: by camera, then by angle (each in the
/// order of their numbers where both are numbers, numbers first, else of their text whatever
/// its case; media with none after those with one), then by name, then by id.
#[must_use]
pub fn synced<'p>(project: &'p Project, reference: &Reference) -> Vec<Synced<'p>> {
    let mut found: Vec<Synced<'p>> = project
        .media
        .iter()
        .filter_map(|media| {
            let coded = Coded::of(media)?;
            let frame = coded.frame_at(reference.stamp);
            if !coded.has(frame) {
                return None;
            }
            Some(Synced {
                media,
                frame,
                current: media.id == reference.media,
            })
        })
        .collect();
    found.sort_by(|a, b| order(a.media, b.media));
    found
}

/// A field of a slate as it is sorted: a number before text.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Number(u64),
    Text(String),
}

/// How a field of a slate is sorted: one that is set before one that is not.
fn key(field: Option<&str>) -> (bool, Option<Key>) {
    let field = field.map(str::trim).filter(|field| !field.is_empty());
    let key = field.map(|text| {
        text.parse::<u64>()
            .map_or_else(|_| Key::Text(text.to_lowercase()), Key::Number)
    });
    (key.is_none(), key)
}

/// The order of the Sync Bin.
fn order(a: &Media, b: &Media) -> Ordering {
    key(a.slate.camera.as_deref())
        .cmp(&key(b.slate.camera.as_deref()))
        .then_with(|| key(a.slate.angle.as_deref()).cmp(&key(b.slate.angle.as_deref())))
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| a.id.cmp(&b.id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::fixture::project;

    /// The project of the tests of the edits, its m1 at `01:00:00:00`, with m3 and m4, pictures
    /// of 250 frames at 25 frames a second like m1, m3 starting 40 frames after m1 on the
    /// clock and m4 300 frames after it, and m5, of 50 frames a second, 20 frames (of its own)
    /// before it.
    fn coded_project() -> Project {
        let mut project = project();
        project.media[0].facts.timecode = Some(Timecode {
            frame: 90_000,
            drop_frame: false,
        });
        let other = |id: &str, frame: i64| {
            let mut media = project.media[0].clone();
            media.id = id.into();
            media.name = format!("{id}.mp4");
            media.facts.timecode = Some(Timecode {
                frame,
                drop_frame: false,
            });
            media
        };
        let (m3, m4) = (other("m3", 90_040), other("m4", 90_300));
        let mut m5 = other("m5", 180_000 - 20);
        if let Some(video) = m5.facts.video.as_mut() {
            video.rate = Rate { num: 50, den: 1 };
        }
        project.media.extend([m3, m4, m5]);
        project
    }

    #[test]
    fn the_clip_under_the_playhead_is_the_highest_enabled_one_with_the_place_that_it_shows() {
        let project = coded_project();
        let timeline = &project.timelines[0];
        // At 130, c5 on V2 (from frame 50) is above c3 on V1: it shows its frame 60.
        let found = reference(&project, timeline, 130).unwrap();
        assert_eq!((found.track, found.clip.as_str()), (1, "c5"));
        assert_eq!((found.start, found.end), (120, 170));
        assert_eq!(
            found.stamp,
            Stamp {
                number: 90_060,
                nominal: 25,
                drop_frame: false,
            }
        );
        // At 30 only c1 is there.
        assert_eq!(reference(&project, timeline, 30).unwrap().clip, "c1");
        assert_eq!(
            reference(&project, timeline, 400),
            Err(NoReference::NothingAt)
        );
    }

    #[test]
    fn a_clip_of_media_without_timecode_is_no_reference() {
        let project = project();
        assert_eq!(
            reference(&project, &project.timelines[0], 30),
            Err(NoReference::NoTimecode("m1".into()))
        );
    }

    #[test]
    fn the_sync_bin_finds_each_medium_that_has_the_place_with_its_frame_and_leaves_out_others() {
        let project = coded_project();
        // At 50 c1 shows m1's frame 50: 01:00:02:00.
        let found = reference(&project, &project.timelines[0], 50).unwrap();
        let listed: Vec<_> = synced(&project, &found)
            .iter()
            .map(|one| (one.media.id.clone(), one.frame, one.current))
            .collect();
        // m3 began 40 frames later, m5 at 50 frames a second 20 of its frames earlier; m4 had
        // not begun, and m2 has no picture.
        assert_eq!(
            listed,
            [
                ("m1".to_owned(), 50, true),
                ("m3".to_owned(), 10, false),
                ("m5".to_owned(), 120, false),
            ]
        );
    }

    #[test]
    fn the_sync_bin_is_in_the_order_of_cameras_then_angles_numbers_first() {
        let mut project = coded_project();
        for (id, camera, angle) in [
            ("m1", Some("10"), None),
            ("m3", Some("2"), Some("Wide")),
            ("m5", None, None),
        ] {
            let media = project.media.iter_mut().find(|m| m.id == id).unwrap();
            media.slate.camera = camera.map(Into::into);
            media.slate.angle = angle.map(Into::into);
        }
        let found = reference(&project, &project.timelines[0], 50).unwrap();
        let ids: Vec<_> = synced(&project, &found)
            .iter()
            .map(|one| one.media.id.clone())
            .collect();
        assert_eq!(ids, ["m3", "m1", "m5"]);
        assert_eq!(key(Some("B")).cmp(&key(Some("a"))), Ordering::Greater);
        assert_eq!(key(Some("9")).cmp(&key(Some("A"))), Ordering::Less);
        assert_eq!(key(None).cmp(&key(Some("Z"))), Ordering::Greater);
    }

    #[test]
    fn drop_frame_hour_matches_a_non_dropping_hour() {
        let hour = Stamp {
            number: 107_892,
            nominal: 30,
            drop_frame: true,
        };
        assert_eq!(hour.at(25), 90_000);
        assert_eq!(hour.at(24), 86_400);
        assert_eq!(
            Stamp {
                number: 90_000,
                nominal: 25,
                drop_frame: false
            }
            .counted(30, true),
            107_892
        );
    }

    #[test]
    fn a_place_on_the_clock_is_counted_at_another_rate_rounded_down() {
        let stamp = Stamp {
            number: 51,
            nominal: 50,
            drop_frame: false,
        };
        assert_eq!(stamp.at(50), 51);
        assert_eq!(stamp.at(25), 25);
        let before = Stamp {
            number: -1,
            nominal: 50,
            drop_frame: false,
        };
        assert_eq!(before.at(25), -1);
    }
}
