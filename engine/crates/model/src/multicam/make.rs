//! Making a multicam clip of media that were laid on one clock (Create New Multicam Clip,
//! Reference Manual 20, pp. 890–891): a timeline of one track of picture for each angle that
//! has picture and one of sound for each that has sound, each clip of media starting at the
//! frame that its sync found, with what of its start falls before that frame passed over in
//! its source. Where the media were laid is found elsewhere (by timecode, by In or Out points,
//! by sound: the engine's crate of sync); here they are put on their tracks and the angles
//! named.

use serde::{Deserialize, Serialize};

use super::{Angle, Multicam, SyncBy, LONGEST_ANGLE_NAME, MOST_ANGLES};
use crate::ops::OpError;
use crate::project::{Clip, Id, Media, Project, Timeline, Track, TrackKind};
use crate::shared::Shared;
use crate::span::frames_for_span;
use crate::time::{Rate, Speed, Time};
use crate::timecode::Timecode;

/// How the angles of a new multicam clip are named (Angle Name, p. 891).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AngleNames {
    /// In order: `Angle 1`, `Angle 2`.
    #[default]
    Sequential,
    /// By the angle that the slate of its first media says, else in order.
    Angle,
    /// By the camera that the slate of its first media says, else in order.
    Camera,
    /// By the name of its first media.
    Name,
}

/// Media laid on the clock of a new multicam clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Laid {
    /// The media.
    pub media: Id,
    /// The frame of the multicam clip that it starts at.
    pub frame: i64,
    /// What of its start is passed over so that it is in sync at that frame: less than a
    /// frame, in ticks of any scale.
    pub skip: Time,
}

/// What a new multicam clip is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MakeMulticam {
    /// Its name.
    pub name: String,
    /// The bin that it is kept in, or none at the root.
    pub bin: Option<Id>,
    /// How its media were laid.
    pub sync: SyncBy,
    /// How its angles are named.
    pub names: AngleNames,
    /// Localized prefix for an angle without an explicit name.
    pub angle_label: String,
    /// The rate of its frames.
    pub rate: Rate,
    /// The timecode of its first frame.
    pub start_timecode: Timecode,
    /// Its angles, in the order that they are shown: the media of each, laid. Media of one
    /// angle do not overlap (the clips of one camera).
    pub angles: Vec<Vec<Laid>>,
}

fn used_links(project: &Project) -> std::collections::HashSet<&str> {
    project
        .timelines
        .iter()
        .flat_map(|t| t.tracks.iter())
        .flat_map(|t| t.clips.iter())
        .filter_map(|c| c.link.as_deref())
        .collect()
}

/// The multicam clip made of `asked` in `project`, with an empty id, to be added as it is
/// (`Op::AddTimeline`): an angle of media that has picture and sound has a track of each, one
/// of sound alone (a recorder) a track of sound, and the clips of a picture and its sound stay
/// side by side. A still puts no picture, and an angle of nothing that lasts is left out.
///
/// # Errors
/// Media that the project does not have; no angle, or more than [`MOST_ANGLES`], once those of
/// nothing are left out.
pub fn make(project: &Project, asked: &MakeMulticam) -> Result<Timeline, OpError> {
    let mut timeline = Timeline::new(String::new(), asked.name.clone(), asked.rate);
    timeline.start_timecode = asked.start_timecode;
    let (mut videos, mut audios, mut angles) = (Vec::new(), Vec::new(), Vec::new());
    let mut size = None;
    let mut next_link = project.next_id;
    let used = used_links(project);
    for laid in &asked.angles {
        let mut video = Track::new(format!("V{}", videos.len() + 1), TrackKind::Video);
        let mut audio = Track::new(format!("A{}", audios.len() + 1), TrackKind::Audio);
        let mut first: Option<&Media> = None;
        for one in laid {
            let media = project
                .media
                .iter()
                .find(|m| m.id == one.media)
                .map(|m| &**m)
                .ok_or_else(|| OpError::Missing {
                    what: "media",
                    id: one.media.clone(),
                })?;
            let scale = media.facts.duration.scale;
            let source_in = Time {
                ticks: rescaled(one.skip, scale),
                scale,
            };
            let span = media.facts.duration.ticks - source_in.ticks;
            let length = frames_for_span(span, Speed::ONE, asked.rate, scale);
            if length < 1 {
                continue;
            }
            if first.is_none() {
                first = Some(media);
            }
            let link = if media.facts.audio.is_some()
                && media.facts.video.as_ref().is_some_and(|v| !v.still)
            {
                Some(loop {
                    let id = format!("multicam-{next_link}");
                    next_link += 1;
                    if !used.contains(id.as_str()) {
                        break id;
                    }
                })
            } else {
                None
            };
            let clip = || {
                let mut clip = Clip::of_media("", media.id.clone(), source_in, one.frame, length);
                clip.link.clone_from(&link);
                clip
            };
            if let Some(picture) = media.facts.video.as_ref().filter(|v| !v.still) {
                video.clips.push(Shared::new(clip()));
                if size.is_none() {
                    size = Some(if picture.rotation.rem_euclid(180) == 90 {
                        (picture.height, picture.width)
                    } else {
                        (picture.width, picture.height)
                    });
                }
            }
            if media.facts.audio.is_some() {
                audio.clips.push(Shared::new(clip()));
            }
        }
        let (seen, heard) = (!video.clips.is_empty(), !audio.clips.is_empty());
        if !seen && !heard {
            continue;
        }
        video.clips.sort_by_key(|clip| clip.start);
        audio.clips.sort_by_key(|clip| clip.start);
        angles.push(Angle {
            name: name_of(asked.names, first, angles.len(), &asked.angle_label),
            video: seen.then(|| video.id.clone()),
            audio: heard.then(|| audio.id.clone()),
        });
        if seen {
            videos.push(video);
        }
        if heard {
            audios.push(audio);
        }
    }
    if angles.is_empty() || angles.len() > MOST_ANGLES {
        return Err(OpError::OutOfRange { what: "angles" });
    }
    if let Some((width, height)) = size {
        (timeline.width, timeline.height) = (even(width), even(height));
    }
    timeline.tracks = videos.into_iter().chain(audios).map(Shared::new).collect();
    timeline.multicam = Some(Multicam {
        angles,
        sync: asked.sync,
        bin: asked.bin.clone(),
    });
    Ok(timeline)
}

/// `time` in ticks of `scale`, to the nearest.
fn rescaled(time: Time, scale: u32) -> i64 {
    let whole = i128::from(time.ticks) * i128::from(scale);
    let per = i128::from(time.scale.max(1));
    i64::try_from((2 * whole + per).div_euclid(2 * per)).unwrap_or(0)
}

/// A side of a picture as a side of a timeline: even, from 16 to 16384.
fn even(side: u32) -> u32 {
    (side & !1).clamp(16, 16384)
}

/// The name of the angle at `at` (from 0), as `names` says, of its first media.
fn name_of(names: AngleNames, media: Option<&Media>, at: usize, label: &str) -> String {
    let said = media.and_then(|media| match names {
        AngleNames::Sequential => None,
        AngleNames::Angle => media.slate.angle.clone(),
        AngleNames::Camera => media.slate.camera.clone(),
        AngleNames::Name => Some(media.name.clone()),
    });
    let name = said
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| format!("{label} {}", at + 1));
    name.chars().take(LONGEST_ANGLE_NAME).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sample with three media: `m1`, the sample's, of picture and sound; `m2`, a copy of
    /// it shot by camera `B`; and `m3`, of sound alone.
    fn project() -> Project {
        let mut project = Project::sample();
        let mut second = project.media[0].clone();
        second.id = "m2".into();
        second.name = "B001.mov".into();
        second.slate.camera = Some("B".into());
        let mut sound = project.media[0].clone();
        sound.id = "m3".into();
        sound.facts.video = None;
        project.media.push(second);
        project.media.push(sound);
        project.next_id = 20;
        project
    }

    #[test]
    fn rotated_video_sets_the_display_size() {
        let mut project = project();
        let video = project.media[0].facts.video.as_mut().unwrap();
        video.rotation = 90;
        let size = (video.height, video.width);
        let made = make(
            &project,
            &asked(AngleNames::Sequential, vec![vec![laid("m1", 0)]]),
        )
        .unwrap();
        assert_eq!((made.width, made.height), size);
    }

    fn laid(media: &str, frame: i64) -> Laid {
        Laid {
            media: media.into(),
            frame,
            skip: Time {
                ticks: 0,
                scale: 25,
            },
        }
    }

    fn asked(names: AngleNames, angles: Vec<Vec<Laid>>) -> MakeMulticam {
        MakeMulticam {
            name: "Multicam 1".into(),
            bin: None,
            sync: SyncBy::Timecode,
            names,
            angle_label: "Angle".into(),
            rate: Rate { num: 25, den: 1 },
            start_timecode: Timecode::ZERO,
            angles,
        }
    }

    #[test]
    fn each_angle_has_a_track_of_picture_and_one_of_sound_as_its_media_has_them() {
        let project = project();
        let angles = vec![
            vec![laid("m1", 0)],
            vec![laid("m2", 50)],
            vec![laid("m3", 7)],
        ];
        let made = make(&project, &asked(AngleNames::Sequential, angles)).unwrap();
        let tracks: Vec<(&str, TrackKind, Vec<i64>)> = made
            .tracks
            .iter()
            .map(|t| {
                (
                    t.id.as_str(),
                    t.kind,
                    t.clips.iter().map(|c| c.start).collect(),
                )
            })
            .collect();
        assert_eq!(
            tracks,
            [
                ("V1", TrackKind::Video, vec![0]),
                ("V2", TrackKind::Video, vec![50]),
                ("A1", TrackKind::Audio, vec![0]),
                ("A2", TrackKind::Audio, vec![50]),
                ("A3", TrackKind::Audio, vec![7]),
            ]
        );
        let multicam = made.multicam.unwrap();
        let table: Vec<(&str, Option<&str>, Option<&str>)> = multicam
            .angles
            .iter()
            .map(|a| (a.name.as_str(), a.video.as_deref(), a.audio.as_deref()))
            .collect();
        assert_eq!(
            table,
            [
                ("Angle 1", Some("V1"), Some("A1")),
                ("Angle 2", Some("V2"), Some("A2")),
                ("Angle 3", None, Some("A3")),
            ]
        );
    }

    #[test]
    fn an_angle_is_named_by_the_slate_or_the_name_of_its_media_else_in_order() {
        let project = project();
        let angles = || vec![vec![laid("m1", 0)], vec![laid("m2", 0)]];
        let names = |by| {
            let made = make(&project, &asked(by, angles())).unwrap();
            let multicam = made.multicam.unwrap();
            multicam
                .angles
                .into_iter()
                .map(|a| a.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(AngleNames::Camera), ["Angle 1", "B"]);
        assert_eq!(
            names(AngleNames::Name),
            [project.media[0].name.as_str(), "B001.mov"]
        );
    }

    #[test]
    fn what_of_a_start_falls_before_its_frame_is_passed_over_in_its_source() {
        let project = project();
        let mut one = laid("m1", 3);
        // A third of a frame of 25 a second, in flicks.
        one.skip = Time {
            ticks: 9_408_000,
            scale: 705_600_000,
        };
        let made = make(&project, &asked(AngleNames::Sequential, vec![vec![one]])).unwrap();
        let clip = &made.tracks[0].clips[0];
        let scale = project.media[0].facts.duration.scale;
        // A third of a frame in its ticks, to the nearest.
        let third = (i64::from(scale) * 2 + 75) / 150;
        assert_eq!(clip.start, 3);
        assert_eq!(
            clip.source_in().map(|t| (t.ticks, t.scale)),
            Some((third, scale))
        );
    }

    #[test]
    fn media_that_the_project_does_not_have_is_refused() {
        let project = project();
        let refused = make(
            &project,
            &asked(AngleNames::Sequential, vec![vec![laid("m9", 0)]]),
        );
        assert_eq!(
            refused,
            Err(OpError::Missing {
                what: "media",
                id: "m9".into()
            })
        );
    }
}
