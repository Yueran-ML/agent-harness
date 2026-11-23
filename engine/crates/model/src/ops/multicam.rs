//! What is checked of a timeline that is a multicam clip (see [`crate::multicam`]), and of the
//! clips that are cut from one.

use std::collections::HashSet;

use super::{missing, range, taken, OpError};
use crate::multicam::{Multicam, LONGEST_ANGLE_NAME, MOST_ANGLES};
use crate::project::{Clip, Project, Timeline, TrackKind};

/// Check what makes `timeline` of `project` a multicam clip, if it is one ([`check_table`]),
/// and that no clip of its tracks is cut from a track of another timeline: one level only.
pub(super) fn check(project: &Project, timeline: &Timeline) -> Result<(), OpError> {
    let Some(multicam) = &timeline.multicam else {
        return Ok(());
    };
    check_table(project, timeline, multicam)?;
    let mut clips = timeline.tracks.iter().flat_map(|track| &track.clips);
    if let Some(clip) = clips.find(|clip| clip.nested().is_some()) {
        return Err(OpError::OneLevel {
            clip: clip.id.clone(),
            timeline: timeline.id.clone(),
        });
    }
    Ok(())
}

/// Check the table of the angles of `multicam`, as that of `timeline` of `project`: from one
/// to [`MOST_ANGLES`] angles, each with a name of 1 to [`LONGEST_ANGLE_NAME`] characters and a
/// track of picture or of sound of the timeline or both, of those kinds, no track the track of
/// two; and its bin is a bin of the project.
pub(super) fn check_table(
    project: &Project,
    timeline: &Timeline,
    multicam: &Multicam,
) -> Result<(), OpError> {
    if multicam.angles.is_empty() || multicam.angles.len() > MOST_ANGLES {
        return Err(range("angles"));
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for angle in &multicam.angles {
        let count = angle.name.chars().count();
        if count == 0 || count > LONGEST_ANGLE_NAME {
            return Err(range("angle_name"));
        }
        if angle.video.is_none() && angle.audio.is_none() {
            return Err(range("angle"));
        }
        let tracks = [
            (angle.video.as_ref(), TrackKind::Video),
            (angle.audio.as_ref(), TrackKind::Audio),
        ];
        for (track, kind) in tracks {
            let Some(track) = track else {
                continue;
            };
            let found = timeline
                .tracks
                .iter()
                .find(|r| r.id == *track)
                .ok_or_else(|| missing("track", track))?;
            if found.kind != kind {
                return Err(OpError::WrongKind {
                    track: track.clone(),
                    kind: found.kind,
                });
            }
            if !seen.insert(track.as_str()) {
                return Err(taken("track", track));
            }
        }
    }
    if let Some(bin) = &multicam.bin {
        if !project.bins.iter().any(|b| b.id == *bin) {
            return Err(missing("bin", bin));
        }
    }
    Ok(())
}

/// Check that `clip`, as a clip of `owner`, is one level deep: where it is cut from a track of
/// another timeline, `owner` is not a multicam clip. That the other timeline is one is checked
/// with the clip ([`cut_from_multicam`]).
pub(super) fn one_level(owner: Option<&Timeline>, clip: &Clip) -> Result<(), OpError> {
    match owner {
        Some(owner) if owner.multicam.is_some() && clip.nested().is_some() => {
            Err(OpError::OneLevel {
                clip: clip.id.clone(),
                timeline: owner.id.clone(),
            })
        }
        _ => Ok(()),
    }
}

/// Check that `other`, the timeline that `clip` is cut from a track of, is a multicam clip.
pub(super) fn cut_from_multicam(other: &Timeline, clip: &Clip) -> Result<(), OpError> {
    if other.multicam.is_none() {
        return Err(OpError::OneLevel {
            clip: clip.id.clone(),
            timeline: other.id.clone(),
        });
    }
    Ok(())
}

/// The first timeline of `project` that is a multicam clip kept in bin `bin`.
pub(super) fn kept_in<'a>(project: &'a Project, bin: &str) -> Option<&'a Timeline> {
    project
        .timelines
        .iter()
        .find(|timeline| {
            timeline
                .multicam
                .as_ref()
                .is_some_and(|multicam| multicam.bin.as_deref() == Some(bin))
        })
        .map(|timeline| &**timeline)
}
