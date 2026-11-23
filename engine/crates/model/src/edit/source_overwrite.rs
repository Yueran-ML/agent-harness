//! Source Overwrite (Reference Manual 20, pp. 563–564 and 574): media put over the clip under
//! the playhead where its source timecode is that of the clip, as a cutaway to another camera
//! of the same shoot is.
//!
//! The clip under the playhead and the place on the clock that it shows there are those of
//! [`crate::sync_bin::reference`]; the frame of the source at that place is the one that the
//! Sync Bin shows ([`crate::sync_bin::synced`]). The source is put at the frame of the timeline
//! where the frame of its In point lies on the clock, or, with no In point, from the frame that
//! the playhead shows. It is made of the source as the other edits that put media make it
//! (`made` in [`super::place`]), so it lasts to its Out point, its end or `length` frames; media
//! marked neither In nor Out lasts five seconds, as a clip chosen in the Sync Bin does (p. 573),
//! or to its end where that is sooner.

use super::misc::new_track;
use super::place::{longest, made, put, Targets};
use super::work::{missing, Work};
use super::{EditError, Material, Unsynced};
use crate::ops::OpError;
use crate::project::{Clip, Id, TrackKind};
use crate::span::frames_for_span;
use crate::sync_bin::{reference, Coded, NoReference};
use crate::time::{Speed, Time};

/// How long media marked neither In nor Out lasts, in seconds: the Sync Bin's default (p. 573).
const DEFAULT_SECONDS: i64 = 5;

fn unsynced(why: Unsynced, of: &str) -> EditError {
    EditError::NotInSync {
        why,
        of: Some(of.into()),
    }
}

/// Put `material` over the clip under the playhead at `at`, in sync with it, on the tracks of
/// `targets` (see [`super::Edit::SourceOverwrite`]).
#[allow(
    clippy::too_many_lines,
    reason = "the place in sync, then the tracks of picture and of sound, in one reading"
)]
pub(super) fn source_overwrite(
    work: &mut Work,
    material: &Material,
    at: i64,
    targets: &Targets,
) -> Result<(), EditError> {
    let Material::Media {
        media,
        from,
        to,
        length,
    } = material
    else {
        return Err(EditError::NotInSync {
            why: Unsynced::NoTimecode,
            of: None,
        });
    };
    let under = reference(work.project(), work.timeline(), at).map_err(|why| match why {
        NoReference::NothingAt => EditError::NothingAt {
            track: None,
            frame: at,
        },
        NoReference::NoTimecode(of) => unsynced(Unsynced::NoTimecode, &of),
    })?;
    let source = work
        .project()
        .media
        .iter()
        .find(|m| m.id == *media)
        .ok_or_else(|| missing("media", media))?;
    let coded = Coded::of(source).ok_or_else(|| unsynced(Unsynced::NoTimecode, media))?;
    let scale = source.facts.duration.scale;
    let rate = work.rate();
    // The frame of the source that is on the clock where the playhead is, whether it has it or
    // not.
    let matched = coded.frame_at(under.stamp);
    let (begins, start) = if let Some(begins) = from.or(source.mark_in) {
        if begins.scale != scale {
            return Err(EditError::Op(OpError::Scale {
                scale: begins.scale,
                media_scale: scale,
            }));
        }
        // From its In point to the frame at the playhead, in frames of the timeline: the In
        // point is as many frames before the playhead, or after it where that is below 0.
        let ticks = coded.tick_of(matched).saturating_sub(begins.ticks);
        let frames = if ticks >= 0 {
            frames_for_span(ticks, Speed::ONE, rate, scale)
        } else {
            -frames_for_span(ticks.saturating_neg(), Speed::ONE, rate, scale)
        };
        (begins, at.saturating_sub(frames))
    } else {
        if !coded.has(matched) {
            return Err(unsynced(Unsynced::NoMatch, media));
        }
        let begins = Time {
            ticks: coded.tick_of(matched),
            scale,
        };
        (begins, at)
    };
    // Marked neither In nor Out and given no length, it lasts as long as the Sync Bin makes a
    // clip that is chosen there, five seconds (p. 573), or as far as it goes.
    let unmarked = from.or(source.mark_in).is_none() && to.or(source.mark_out).is_none();
    let length = if unmarked && length.is_none() {
        let five = i64::from(rate.num) * DEFAULT_SECONDS / i64::from(rate.den);
        let probe = Clip::of_media("", media.clone(), begins, 0, 1);
        Some(five.min(longest(work, &probe)).max(1))
    } else {
        *length
    };
    let placed = Material::Media {
        media: media.clone(),
        from: Some(begins),
        to: *to,
        length,
    };
    let made = made(work, &placed)?;
    let end = start.saturating_add(made.length);
    if end <= under.start || under.end <= start {
        return Err(unsynced(Unsynced::NoOverlap, media));
    }
    if start < 0 {
        return Err(EditError::Op(OpError::OutOfTimeline { start }));
    }
    let mut tracks = vec![];
    if made.video {
        match &targets[0] {
            Some(None) => {}
            Some(Some(id)) => tracks.push(named(work, id, TrackKind::Video)?),
            None => tracks.push(free(work, TrackKind::Video, Some(under.track), start, end)?),
        }
    }
    if made.audio && targets[1] != Some(None) {
        let given = targets[1].clone().flatten();
        if let Some(config) = &made.audio_config {
            // Each configured track of its sound goes on a track of its format, from the named
            // one, or from the one above the highest that has something in its frames.
            let from = if let Some(id) = &given {
                named(work, id, TrackKind::Audio)?;
                audio_index(work, id).expect("the open track of sound is there")
            } else {
                audio_index_after_busy(work, start, end)
            };
            tracks.extend(super::source_tracks::configured(work, config, from)?);
        } else {
            let id = if let Some(id) = given {
                named(work, &id, TrackKind::Audio)?
            } else {
                free(work, TrackKind::Audio, None, start, end)?
            };
            tracks.push(id);
        }
    }
    if tracks.is_empty() {
        let kind = if made.video {
            TrackKind::Video
        } else {
            TrackKind::Audio
        };
        return Err(EditError::NoTrack { kind });
    }
    work.clear_clips(&tracks, start, end)?;
    put(work, &tracks, &made, start)
}

/// A track that is named: one of `kind` that is not locked.
fn named(work: &Work, id: &str, kind: TrackKind) -> Result<Id, EditError> {
    let track = work.open(id)?;
    if track.kind != kind {
        return Err(EditError::Op(OpError::WrongKind {
            track: id.to_owned(),
            kind: track.kind,
        }));
    }
    Ok(id.to_owned())
}

/// The first track of `kind` after the one at `above` among the tracks of the timeline (or the
/// first of all, where none is given) that is not locked and has nothing from `from` to `to`;
/// or a new one above them all.
fn free(
    work: &mut Work,
    kind: TrackKind,
    above: Option<usize>,
    from: i64,
    to: i64,
) -> Result<Id, EditError> {
    let found = work
        .timeline()
        .tracks
        .iter()
        .enumerate()
        .filter(|(index, track)| track.kind == kind && above.is_none_or(|above| *index > above))
        .find(|(_, track)| {
            !track.locked
                && !track
                    .clips
                    .iter()
                    .any(|clip| clip.start < to && from < clip.end())
        })
        .map(|(_, track)| track.id.clone());
    found.map_or_else(|| new_track(work, kind, None, None, None), Ok)
}

/// The place of the track `id` among the tracks of sound.
fn audio_index(work: &Work, id: &str) -> Option<usize> {
    work.timeline()
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Audio)
        .position(|track| track.id == id)
}

/// The place among the tracks of sound after the highest that has something from `from` to
/// `to`, or 0.
fn audio_index_after_busy(work: &Work, from: i64, to: i64) -> usize {
    work.timeline()
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Audio)
        .collect::<Vec<_>>()
        .iter()
        .rposition(|track| {
            track
                .clips
                .iter()
                .any(|clip| clip.start < to && from < clip.end())
        })
        .map_or(0, |index| index + 1)
}

#[cfg(test)]
mod tests {
    use super::super::fixture::*;
    use super::super::{Edit, EditError, Material, Unsynced};
    use crate::project::{Project, TrackKind};
    use crate::timecode::Timecode;

    /// The project of the tests of the edits, its m1 at `01:00:00:00` on the clock, and m3, a
    /// camera like m1 of 250 frames at 25 frames a second that began 40 frames after it.
    fn coded() -> Project {
        let mut project = project();
        project.media[0].facts.timecode = Some(Timecode {
            frame: 90_000,
            drop_frame: false,
        });
        let mut m3 = project.media[0].clone();
        m3.id = "m3".into();
        m3.name = "m3.mp4".into();
        m3.path = "C:/media/m3.mp4".into();
        m3.facts.timecode = Some(Timecode {
            frame: 90_040,
            drop_frame: false,
        });
        project.media.push(crate::Shared::new(m3));
        project.validate().unwrap();
        project
    }

    /// m3 from `from` to `to`, in frames.
    fn m3(from: Option<i64>, to: Option<i64>, length: Option<i64>) -> Material {
        Material::Media {
            media: "m3".into(),
            from: from.map(at),
            to: to.map(at),
            length,
        }
    }

    fn source_overwrite(source: Material, at: i64) -> Edit {
        Edit::SourceOverwrite {
            timeline: "t1".into(),
            source,
            at,
            video_track: None,
            audio_track: None,
        }
    }

    /// The clips of a track of t1 without their ids: start, length and where each begins.
    fn spans(project: &Project, track: &str) -> Vec<(i64, i64, i64)> {
        clips(project, track)
            .into_iter()
            .map(|(_, start, length, from)| (start, length, from))
            .collect()
    }

    #[test]
    fn a_source_with_an_in_point_is_put_where_its_timecode_meets_that_under_the_playhead() {
        let mut project = coded();
        // At 30, c1 shows m1's frame 30, 01:00:01:05; m3's frame 10 is at 01:00:02:00, which c1
        // shows at 50. V2 is the first track above V1 free from 50 to 70, A2 the first of sound.
        edit(
            &mut project,
            source_overwrite(m3(Some(10), Some(30), None), 30),
        );
        assert_eq!(spans(&project, "V2"), [(50, 20, 10), (120, 50, 50)]);
        assert_eq!(spans(&project, "A2"), [(50, 20, 10)]);
        assert_eq!(spans(&project, "V1"), [(0, 100, 0), (100, 50, 150)]);
        let (video, sound) = (&clips(&project, "V2")[0].0, &clips(&project, "A2")[0].0);
        assert_eq!(the(&project, video).link, the(&project, sound).link);
        assert!(the(&project, video).link.is_some());
    }

    #[test]
    fn a_source_without_an_in_point_begins_at_the_frame_of_the_timecode_at_the_playhead() {
        let mut project = coded();
        // At 60 c1 shows 01:00:02:10, m3's frame 20.
        edit(&mut project, source_overwrite(m3(None, None, Some(15)), 60));
        assert_eq!(spans(&project, "V2"), [(60, 15, 20), (120, 50, 50)]);
    }

    #[test]
    fn a_source_marked_neither_in_nor_out_lasts_five_seconds() {
        let mut project = coded();
        // At 60 c1 shows m3's frame 20. Five seconds at 25 frames a second are 125 frames, which
        // run into c5 on V2: a new track above takes them.
        edit(&mut project, source_overwrite(m3(None, None, None), 60));
        let top = project.timelines[0]
            .tracks
            .iter()
            .rfind(|track| track.kind == TrackKind::Video)
            .unwrap()
            .id
            .clone();
        assert_ne!(top, "V2");
        assert_eq!(spans(&project, &top), [(60, 125, 20)]);
        assert_eq!(spans(&project, "A2"), [(60, 125, 20)]);
    }

    #[test]
    fn a_source_goes_on_a_new_track_where_none_above_the_clip_under_the_playhead_is_free() {
        let mut project = coded();
        // At 130 c5 on V2 is under the playhead, showing m1's frame 60: m3's frame 20.
        edit(
            &mut project,
            source_overwrite(m3(Some(20), Some(40), None), 130),
        );
        let tracks = &project.timelines[0].tracks;
        let video: Vec<_> = tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video)
            .collect();
        assert_eq!(video.len(), 3);
        let top = video[2].id.clone();
        assert_eq!(spans(&project, &top), [(130, 20, 20)]);
    }

    #[test]
    fn a_named_track_is_overwritten_and_a_null_one_is_not_used() {
        let mut project = coded();
        let edit_ = Edit::SourceOverwrite {
            timeline: "t1".into(),
            source: m3(Some(10), Some(30), None),
            at: 30,
            video_track: Some(Some("V1".into())),
            audio_track: Some(None),
        };
        edit(&mut project, edit_);
        assert!(spans(&project, "V1").contains(&(50, 20, 10)));
        assert_eq!(spans(&project, "V2"), [(120, 50, 50)]);
        assert_eq!(spans(&project, "A2"), [] as [(i64, i64, i64); 0]);
    }

    #[test]
    fn a_source_or_a_clip_under_the_playhead_without_timecode_is_refused() {
        let mut project = coded();
        project.media[2].facts.timecode = None;
        assert_eq!(
            refused(project, source_overwrite(m3(Some(10), None, None), 30)),
            EditError::NotInSync {
                why: Unsynced::NoTimecode,
                of: Some("m3".into()),
            }
        );
        let mut project = coded();
        project.media[0].facts.timecode = None;
        assert_eq!(
            refused(project, source_overwrite(m3(Some(10), None, None), 30)),
            EditError::NotInSync {
                why: Unsynced::NoTimecode,
                of: Some("m1".into()),
            }
        );
        let colour = Material::Color {
            color: crate::project::Rgba([0, 0, 0, 255]),
            length: 10,
        };
        assert_eq!(
            refused(coded(), source_overwrite(colour, 30)),
            EditError::NotInSync {
                why: Unsynced::NoTimecode,
                of: None,
            }
        );
    }

    #[test]
    fn a_source_without_an_in_point_that_has_no_frame_at_the_playhead_is_refused() {
        // At 10 c1 shows 01:00:00:10, 30 frames before m3 began.
        assert_eq!(
            refused(coded(), source_overwrite(m3(None, None, Some(10)), 10)),
            EditError::NotInSync {
                why: Unsynced::NoMatch,
                of: Some("m3".into()),
            }
        );
    }

    #[test]
    fn a_source_in_sync_beside_the_clip_under_the_playhead_is_refused() {
        // m3's frame 200 is at 01:00:09:15, which would be frame 240: past c1, which ends at 100.
        assert_eq!(
            refused(
                coded(),
                source_overwrite(m3(Some(200), Some(220), None), 30)
            ),
            EditError::NotInSync {
                why: Unsynced::NoOverlap,
                of: Some("m3".into()),
            }
        );
        assert_eq!(
            refused(coded(), source_overwrite(m3(Some(10), None, None), 400)),
            EditError::NothingAt {
                track: None,
                frame: 400,
            }
        );
    }

    #[test]
    fn a_refusal_is_written_with_its_reason() {
        let written = serde_json::to_value(EditError::NotInSync {
            why: Unsynced::NoOverlap,
            of: Some("m3".into()),
        })
        .unwrap();
        assert_eq!(written["reason"], "no_overlap");
        assert_eq!(written["of"], "m3");
        assert_eq!(
            written["message"],
            "the source in sync does not overlap the clip under the playhead"
        );
    }

    #[test]
    fn a_source_overwrite_is_one_step_of_undo() {
        let before = coded();
        let mut history = crate::History::new(before.clone());
        history
            .edit(
                vec![source_overwrite(m3(Some(10), Some(30), None), 30)],
                "desktop",
            )
            .unwrap();
        assert_ne!(history.project(), &before);
        history.undo("desktop").unwrap().unwrap();
        // Ids are not given twice: what an undo leaves is the project as it was, but its next id.
        let mut undone = history.project().clone();
        undone.next_id = before.next_id;
        assert_eq!(undone, before);
        assert!(!history.can_undo());
    }

    #[test]
    fn a_source_overwrite_is_read_from_json() {
        let read: Edit = serde_json::from_value(serde_json::json!({
            "edit": "source_overwrite", "timeline": "t1", "at": 30,
            "source": { "kind": "media", "media": "m3" }, "audio_track": null,
        }))
        .unwrap();
        assert_eq!(
            read,
            Edit::SourceOverwrite {
                timeline: "t1".into(),
                source: m3(None, None, None),
                at: 30,
                video_track: None,
                audio_track: Some(None),
            }
        );
    }
}
