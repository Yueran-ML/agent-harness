//! The operations on markers (see [`crate::marker`]): those of a timeline, or of a clip of it
//! where the operation names one in `clip`.
//!
//! A marker is put by [`Op::AddMarker`], taken away by [`Op::RemoveMarker`], and changed or
//! moved by [`Op::SetMarker`]; [`Op::SetMarkers`] sets all the markers of a timeline or of a
//! clip whole, as an edit that cuts a clip in two gives each half its own, and with no markers
//! takes them all away. Each gives back the operation that takes it back.
//!
//! A marker that is added with an empty id is given `r` and the number in `next_id`, as the
//! things of a project are given theirs; one that is added with an id keeps it, unless a
//! marker beside it holds it (`taken`), or it is one that the engine may make later
//! (`reserved`). An id is held among the markers of one timeline, or of one clip, only.
//!
//! One place has one marker: a marker that is put or moved to the place of another of its
//! timeline or of its clip is refused (`out_of_range`, `marker_place`), as M at a frame that
//! has a marker opens that marker in `DaVinci` rather than put a second one there (p. 869). So the markers are in the
//! order of their places, and in no other.

use std::collections::HashSet;

use super::{clip_at, missing, range, swap, taken, timeline_at, Counter, Op, OpError};
use crate::grade::LONGEST_LABEL;
use crate::marker::{self, Marker, MarkerColor, MOST_MARKERS};
use crate::project::{Clip, Id, Project};

/// The letter of the ids that the engine makes for markers.
const LETTER: char = 'r';

/// The markers that an operation is of: those of the timeline, or of its clip `clip`.
fn markers_of<'a>(
    project: &'a Project,
    timeline: &str,
    clip: Option<&str>,
) -> Result<&'a Vec<Marker>, OpError> {
    let timeline = &project.timelines[timeline_at(project, timeline)?];
    match clip {
        None => Ok(&timeline.markers),
        Some(clip) => {
            let (track, at) = clip_at(timeline, clip)?;
            Ok(&timeline.tracks[track].clips[at].markers)
        }
    }
}

/// The markers that an operation is of, to be changed.
fn markers_mut<'a>(
    project: &'a mut Project,
    timeline: &str,
    clip: Option<&str>,
) -> Result<&'a mut Vec<Marker>, OpError> {
    let t = timeline_at(project, timeline)?;
    let timeline = &mut project.timelines[t];
    match clip {
        None => Ok(&mut timeline.markers),
        Some(clip) => {
            let (track, at) = clip_at(timeline, clip)?;
            Ok(&mut timeline.tracks[track].clips[at].markers)
        }
    }
}

/// Check that no marker of `markers` other than `marker` is at its place.
fn room(markers: &[Marker], marker: &Marker) -> Result<(), OpError> {
    if markers
        .iter()
        .any(|other| other.id != marker.id && other.at == marker.at)
    {
        Err(range("marker_place"))
    } else {
        Ok(())
    }
}

/// Check the markers of a timeline (`on_timeline`) or of a clip as they are kept: no more than
/// there may be, each with an id of its own that is no name of a transaction, each as
/// [`Marker::check`] has it, and in the order of their places, no two at one.
pub(super) fn check_all(markers: &[Marker], on_timeline: bool) -> Result<(), OpError> {
    if markers.len() > MOST_MARKERS {
        return Err(range("markers"));
    }
    let mut ids = HashSet::new();
    for marker in markers {
        if marker.id.is_empty() {
            return Err(OpError::NoId);
        }
        if marker.id.starts_with('$') {
            return Err(OpError::Dollar {
                id: marker.id.clone(),
            });
        }
        if !ids.insert(marker.id.as_str()) {
            return Err(taken("marker", &marker.id));
        }
        marker.check(on_timeline)?;
    }
    if markers.windows(2).any(|pair| pair[0].at >= pair[1].at) {
        return Err(range("marker_place"));
    }
    Ok(())
}

/// Check what a clip has to be exchanged by: a name of its own, where it has one, of 1 to
/// [`LONGEST_LABEL`] characters, and its markers, as [`check_all`] checks them.
pub(super) fn check_of(clip: &Clip) -> Result<(), OpError> {
    if clip
        .name
        .as_ref()
        .is_some_and(|name| !(1..=LONGEST_LABEL).contains(&name.chars().count()))
    {
        return Err(range("clip_name"));
    }
    check_all(&clip.markers, false)
}

/// Give an id to each marker of `markers` that has none, check those that have one against
/// what the engine may make later, and put them in the order of their places: for the markers
/// of a timeline or of a clip that is added whole, or that are set whole. What they then are
/// is checked by [`check_all`].
pub(super) fn name(counter: &mut Counter, markers: &mut [Marker]) -> Result<(), OpError> {
    let mut held: HashSet<Id> = markers
        .iter()
        .filter(|marker| !marker.id.is_empty())
        .map(|marker| marker.id.clone())
        .collect();
    for marker in &mut *markers {
        if marker.id.is_empty() {
            marker.id = counter.make(LETTER, |id| held.contains(id))?;
            held.insert(marker.id.clone());
        } else {
            counter.check(&marker.id)?;
        }
    }
    marker::order(markers);
    Ok(())
}

pub(super) fn add_marker(
    project: &mut Project,
    timeline: &str,
    clip: Option<Id>,
    mut marker: Marker,
) -> Result<Op, OpError> {
    let markers = markers_of(project, timeline, clip.as_deref())?;
    let held = |id: &str| markers.iter().any(|other| other.id == id);
    let mut counter = Counter::of(project);
    if marker.id.is_empty() {
        marker.id = counter.make(LETTER, held)?;
    } else if held(&marker.id) {
        return Err(taken("marker", &marker.id));
    } else {
        counter.check(&marker.id)?;
    }
    marker.check(clip.is_none())?;
    if markers.len() >= MOST_MARKERS {
        return Err(range("markers"));
    }
    room(markers, &marker)?;
    let id = marker.id.clone();
    marker::put(markers_mut(project, timeline, clip.as_deref())?, marker);
    project.next_id = counter.next;
    Ok(Op::RemoveMarker {
        timeline: timeline.into(),
        clip,
        id,
    })
}

pub(super) fn remove_marker(
    project: &mut Project,
    timeline: &str,
    clip: Option<Id>,
    id: &str,
) -> Result<Op, OpError> {
    let markers = markers_mut(project, timeline, clip.as_deref())?;
    let at = markers
        .iter()
        .position(|marker| marker.id == id)
        .ok_or_else(|| missing("marker", id))?;
    let marker = markers.remove(at);
    Ok(Op::AddMarker {
        timeline: timeline.into(),
        clip,
        marker,
    })
}

/// The settings of a marker that a [`Op::SetMarker`] sets.
pub(super) struct MarkerSettings {
    pub at: Option<i64>,
    pub length: Option<i64>,
    pub color: Option<MarkerColor>,
    pub name: Option<String>,
    pub note: Option<String>,
}

pub(super) fn set_marker(
    project: &mut Project,
    timeline: &str,
    clip: Option<Id>,
    id: &str,
    set: MarkerSettings,
) -> Result<Op, OpError> {
    let markers = markers_of(project, timeline, clip.as_deref())?;
    let at = markers
        .iter()
        .position(|marker| marker.id == id)
        .ok_or_else(|| missing("marker", id))?;
    let old = markers[at].clone();
    let mut new = old.clone();
    swap(&mut new.at, set.at);
    swap(&mut new.length, set.length);
    swap(&mut new.color, set.color);
    swap(&mut new.name, set.name.clone());
    swap(&mut new.note, set.note.clone());
    new.check(clip.is_none())?;
    room(markers, &new)?;
    let markers = markers_mut(project, timeline, clip.as_deref())?;
    markers.remove(at);
    marker::put(markers, new);
    Ok(Op::SetMarker {
        timeline: timeline.into(),
        clip,
        id: id.into(),
        at: set.at.map(|_| old.at),
        length: set.length.map(|_| old.length),
        color: set.color.map(|_| old.color),
        name: set.name.map(|_| old.name),
        note: set.note.map(|_| old.note),
    })
}

pub(super) fn set_markers(
    project: &mut Project,
    timeline: &str,
    clip: Option<Id>,
    mut markers: Vec<Marker>,
) -> Result<Op, OpError> {
    // The timeline and the clip are found before anything is made.
    markers_of(project, timeline, clip.as_deref())?;
    let mut counter = Counter::of(project);
    name(&mut counter, &mut markers)?;
    check_all(&markers, clip.is_none())?;
    let kept = markers_mut(project, timeline, clip.as_deref())?;
    let before = std::mem::replace(kept, markers);
    project.next_id = counter.next;
    Ok(Op::SetMarkers {
        timeline: timeline.into(),
        clip,
        markers: before,
    })
}

/// The operation that adds back the marker that `inverse` takes away, as it is in the project.
pub(super) fn added(project: &Project, inverse: &Op) -> Option<Op> {
    let Op::RemoveMarker { timeline, clip, id } = inverse else {
        return None;
    };
    let markers = markers_of(project, timeline, clip.as_deref()).ok()?;
    let marker = markers.iter().find(|marker| marker.id == *id)?;
    Some(Op::AddMarker {
        timeline: timeline.clone(),
        clip: clip.clone(),
        marker: marker.clone(),
    })
}

/// A [`Op::SetMarkers`] as it was done: the markers as they are in the project, each with the
/// id that it was given, in their order.
pub(super) fn done(project: &Project, op: Op) -> Op {
    let Op::SetMarkers { timeline, clip, .. } = &op else {
        return op;
    };
    match markers_of(project, timeline, clip.as_deref()) {
        Ok(markers) => Op::SetMarkers {
            timeline: timeline.clone(),
            clip: clip.clone(),
            markers: markers.clone(),
        },
        Err(_) => op,
    }
}
