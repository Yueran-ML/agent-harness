//! The editing that the benchmarks do on a large project ([`super::large`]): a few minutes of
//! an editor's work, the same every time, written as a client sends it.
//!
//! [`session`] gives the steps for a project: a trim, a ripple delete, a move, a drag of a
//! colour wheel as [`WHEEL`] transactions of one gesture, an undo, a redo and a save. Each
//! change is JSON as `transaction.apply` takes it, so that the model, the store and the engine
//! are driven by the same words, and names clips of the main timeline that are chosen so that
//! the change is taken: clips of the highest track of picture, which are linked to nothing and
//! lie at no transition, and frames that no transition lies over.

use serde_json::{json, Value};

use super::large::at_transitions;
use crate::project::{Clip, Project, Timeline, Track, TrackKind};

/// How many transactions the drag of the colour wheel is: a second of dragging at 60 a second.
pub const WHEEL: u32 = 60;

/// The frames that the ripple delete cuts out: two seconds.
pub const RIPPLED: i64 = 48;

/// A step of the session.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A transaction of one change.
    Change {
        /// What the benchmarks call it: `trim`, `ripple` or `move`.
        name: &'static str,
        /// The change, as it is sent.
        change: Value,
    },
    /// The transactions of one gesture, each of one change; the last ends it.
    Gesture {
        /// What the benchmarks call it: `wheel`.
        name: &'static str,
        /// The change of each transaction, in order.
        changes: Vec<Value>,
    },
    /// `history.undo`.
    Undo,
    /// `history.redo`.
    Redo,
    /// The project is saved, whole, and the save waited for.
    Save,
}

impl Step {
    /// What the benchmarks call the step.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Step::Change { name, .. } | Step::Gesture { name, .. } => name,
            Step::Undo => "undo",
            Step::Redo => "redo",
            Step::Save => "save",
        }
    }
}

/// The steps of the session on `project`, whose first timeline is the one that is edited: a
/// trim, a ripple delete, a move, the drag of a wheel, an undo (of the drag), a redo and a
/// save.
///
/// The trim and the move are in the first half of the timeline and the ripple delete in the
/// second, so that none changes what another names.
///
/// # Panics
/// The project has no timeline, or its first timeline has not what the steps need: on its
/// highest track of picture, before the middle, a clip of 40 frames with no link and no
/// transition, and another with 24 frames free after it; a clip of its first track with a node;
/// and frames after the middle that no transition lies over. A project of [`super::large`] has
/// them.
#[must_use]
pub fn session(project: &Project) -> Vec<Step> {
    let timeline = project
        .timelines
        .first()
        .expect("the session edits the first timeline");
    let top = timeline
        .tracks
        .iter()
        .rfind(|track| track.kind == TrackKind::Video)
        .expect("the session edits a track of picture");
    let middle = crate::resolve::duration(timeline) / 2;
    let trimmed = free_clip(top, middle, |clip, _| clip.length >= 40)
        .expect("a clip to trim on the highest track of picture");
    let moved = free_clip(top, middle, |clip, next| {
        clip.id != trimmed.id && next.is_some_and(|next| next.start - clip.end() >= 24)
    })
    .expect("a clip to move, with frames free after it, on the highest track of picture");
    let from = clear_frames(timeline, middle).expect("frames to cut out that lie at no transition");
    let (graded, node) = timeline.tracks[0]
        .clips
        .iter()
        .find_map(|clip| Some((clip, clip.grade.nodes.first()?)))
        .expect("a graded clip on the first track");
    let id = &timeline.id;
    let grade = json!({ "level": "clip", "timeline": id, "clip": graded.id });
    let wheel = (1..=WHEEL)
        .map(|turn| {
            // Off the grid of the values that the generator sets, so that each turn changes it.
            let gain = 1.001 + f64::from(turn) * 0.01;
            json!({
                "op": "set_node", "grade": grade, "id": node.id,
                "params": { "primaries": { "gain": { "y": gain } } },
            })
        })
        .collect();
    vec![
        Step::Change {
            name: "trim",
            change: json!({
                "edit": "trim", "timeline": id, "clip": trimmed.id, "edge": "out", "delta": -5,
            }),
        },
        Step::Change {
            name: "ripple",
            change: json!({
                "edit": "ripple_delete_range", "timeline": id, "from": from, "to": from + RIPPLED,
            }),
        },
        Step::Change {
            name: "move",
            change: json!({ "edit": "move", "timeline": id, "clips": [moved.id], "delta": 12 }),
        },
        Step::Gesture {
            name: "wheel",
            changes: wheel,
        },
        Step::Undo,
        Step::Redo,
        Step::Save,
    ]
}

/// The first clip of `track` that ends before frame `before`, is linked to nothing, lies at no
/// transition and is one that `fits` takes, given the clip after it.
fn free_clip(
    track: &Track,
    before: i64,
    fits: impl Fn(&Clip, Option<&Clip>) -> bool,
) -> Option<&Clip> {
    let taken = at_transitions(track);
    track.clips.iter().enumerate().find_map(|(at, clip)| {
        let clip: &Clip = clip;
        let next = track.clips.get(at + 1).map(|next| &**next);
        let free = clip.end() < before && clip.link.is_none() && !taken.contains(clip.id.as_str());
        (free && fits(clip, next)).then_some(clip)
    })
}

/// The first frame from `after` on, a whole second, from which [`RIPPLED`] frames can be cut
/// out with no transition of the timeline lying over either end of them, or within a second of
/// one.
fn clear_frames(timeline: &Timeline, after: i64) -> Option<i64> {
    // The frames that each transition lies over, a second wider at each end.
    let mut taken: Vec<(i64, i64)> = vec![];
    for track in &timeline.tracks {
        for transition in &track.transitions {
            let Some(right) = track.clips.iter().find(|clip| clip.id == transition.right) else {
                continue;
            };
            taken.push((
                right.start - transition.length - 24,
                right.start + transition.length + 24,
            ));
        }
    }
    let clear = |frame: i64| !taken.iter().any(|&(from, to)| from <= frame && frame < to);
    let end = crate::resolve::duration(timeline);
    (after / 24 + 1..end / 24)
        .map(|second| second * 24)
        .find(|&from| clear(from) && clear(from + RIPPLED))
}

#[cfg(test)]
mod tests {
    use super::super::large::{large, Size, Spec};
    use super::*;
    use crate::edit::Change;
    use crate::history::History;
    use crate::ops::Op;

    #[test]
    fn every_step_of_the_session_is_taken_by_a_project_of_the_middle_size() {
        let project = large(&Spec::of(Size::M), 7);
        let steps = session(&project);
        let names: Vec<&str> = steps.iter().map(Step::name).collect();
        assert_eq!(
            names,
            ["trim", "ripple", "move", "wheel", "undo", "redo", "save"]
        );
        let mut history = History::new(project);
        let read = |change: &Value| serde_json::from_value::<Change>(change.clone()).unwrap();
        let mut same = |change: Change, _: &[Op]| change;
        for step in &steps {
            match step {
                Step::Change { name, change } => {
                    let done = history.change(vec![read(change)], "desktop", |change, _| change);
                    assert!(done.is_ok(), "{name}: {done:?}");
                }
                Step::Gesture { name, changes } => {
                    assert_eq!(changes.len(), 60);
                    for (at, change) in changes.iter().enumerate() {
                        let end = at + 1 == changes.len();
                        let done = history.change_in_gesture(
                            vec![read(change)],
                            "desktop",
                            &mut same,
                            "wheel",
                            end,
                        );
                        assert!(done.is_ok(), "{name} {at}: {done:?}");
                    }
                }
                Step::Undo => assert!(matches!(history.undo("desktop"), Some(Ok(_)))),
                Step::Redo => assert!(matches!(history.redo("desktop"), Some(Ok(_)))),
                Step::Save => {}
            }
        }
        // Three steps, the gesture, its undo and its redo: 3 + 60 + 2 revisions.
        assert_eq!(history.revision(), 65);
        let mut after = history.project().clone();
        assert!(after.validate().is_ok());
    }
}
