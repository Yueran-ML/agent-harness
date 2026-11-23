//! What a project is exchanged with other editors by, as the operations keep it: the markers
//! of a timeline and of a clip, the timecode that a timeline starts at, a name of a clip's
//! own, and the timecode and the reel of media, and the time reference of media of sound
//! alone; and that a project without them is written as it was.

use columbina_model::shared::shared;
use columbina_model::{
    apply, apply_done, expand, Change, Clip, Edit, History, Marker, MarkerColor, Op, OpError,
    Project, Rate, Rgba, Source, Time, Timecode, TransactionError, LARGEST,
};
use serde_json::json;

const RATE: Rate = Rate { num: 25, den: 1 };

fn op(value: serde_json::Value) -> Op {
    serde_json::from_value(value).unwrap()
}

fn edit(value: serde_json::Value) -> Edit {
    serde_json::from_value(value).unwrap()
}

/// The tick of m1 of the sample at which its frame `frame` begins: it counts ticks of 1/15360
/// of a second, and has 25 frames a second.
const fn tick(frame: i64) -> i64 {
    frame * 15360 / 25
}

/// Apply an operation that is not refused, and check that taking it back leaves the project
/// as it was, but for `next_id`, and that it is done again as it was done.
fn done(project: &mut Project, change: Op) -> Op {
    let before = project.clone();
    let (done, inverse) = apply_done(project, change).unwrap();
    let mut undone = project.clone();
    let again = apply(&mut undone, inverse).unwrap();
    // Of the operations that this file is about, the inverse of the inverse is the operation
    // as it was done.
    if matches!(
        done,
        Op::AddMarker { .. }
            | Op::RemoveMarker { .. }
            | Op::SetMarker { .. }
            | Op::SetMarkers { .. }
            | Op::SetMediaTimecode { .. }
    ) {
        assert_eq!(again, done, "the inverse of the inverse");
    }
    undone.next_id = before.next_id;
    assert_eq!(undone, before, "{done:?} undone");
    let mut redone = undone;
    redone.next_id = project.next_id;
    apply(&mut redone, done.clone()).unwrap();
    assert_eq!(redone, *project, "{done:?} done again");
    done
}

/// Apply an edit that is not refused, and check that taking its operations back leaves the
/// project as it was, but for `next_id`.
fn edited(project: &mut Project, edit: Edit) {
    let before = project.clone();
    let text = format!("{edit:?}");
    let expansion = expand(project, edit).unwrap_or_else(|e| panic!("{text}: {e}"));
    let mut undone = project.clone();
    for inverse in expansion.inverse.iter().rev() {
        apply(&mut undone, inverse.clone()).unwrap();
    }
    undone.next_id = before.next_id;
    assert_eq!(undone, before, "{text} undone");
}

/// The operation is refused with `error`, and the project is left as it was.
fn refused(project: &Project, change: serde_json::Value, error: &OpError) {
    let text = change.to_string();
    let mut tried = project.clone();
    assert_eq!(apply(&mut tried, op(change)).as_ref(), Err(error), "{text}");
    assert_eq!(tried, *project, "{text} left the project changed");
}

fn out(what: &'static str) -> OpError {
    OpError::OutOfRange { what }
}

fn clip<'a>(project: &'a Project, id: &str) -> &'a Clip {
    project.timelines[0]
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|clip| clip.id == id)
        .unwrap_or_else(|| panic!("no clip {id}"))
}

/// The markers that the clips of the first timeline show, each with its id and the frame of
/// the timeline that it is shown at, in the order of those frames.
fn shown(project: &Project) -> Vec<(String, i64)> {
    let timeline = &project.timelines[0];
    let mut all: Vec<(String, i64)> = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .flat_map(|clip| clip.markers_shown(timeline.rate))
        .map(|(frame, marker)| (marker.id.clone(), frame))
        .collect();
    all.sort_by_key(|(_, frame)| *frame);
    all
}

fn ids(markers: &[Marker]) -> Vec<&str> {
    markers.iter().map(|marker| marker.id.as_str()).collect()
}

/// The sample with a clip of a colour on V1 from frame 200 for 60 frames, `c3`.
fn with_colour() -> Project {
    let mut project = Project::sample();
    let colour = Clip::new(
        "",
        Source::Color {
            color: Rgba([32, 32, 32, 255]),
        },
        200,
        60,
    );
    let added = apply_done(
        &mut project,
        Op::InsertClip {
            timeline: "t1".into(),
            track: "V1".into(),
            clip: colour,
        },
    )
    .unwrap();
    assert!(matches!(added.0, Op::InsertClip { clip, .. } if clip.id == "c3"));
    project
}

#[test]
fn a_marker_is_put_on_a_timeline_with_an_id_of_its_own_and_taken_away_and_put_back() {
    let mut project = Project::sample();
    let added = done(
        &mut project,
        op(json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": 50}})),
    );
    // The engine gave it r and the next number, which then went up.
    assert_eq!(
        added,
        Op::AddMarker {
            timeline: "t1".into(),
            clip: None,
            marker: Marker::at("r3", 50),
        }
    );
    assert_eq!(project.next_id, 4);
    assert_eq!(project.timelines[0].markers, [Marker::at("r3", 50)]);
    // It is written with its timeline, whole; and the timeline is written without `markers`
    // once it has none.
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(
        written["timelines"][0]["markers"],
        json!([{"id": "r3", "at": 50, "length": 0, "color": "blue", "name": "", "note": ""}])
    );
    let taken = done(
        &mut project,
        op(json!({"op": "remove_marker", "timeline": "t1", "id": "r3"})),
    );
    assert!(matches!(taken, Op::RemoveMarker { clip: None, .. }));
    let written = serde_json::to_value(&project).unwrap();
    assert!(written["timelines"][0].get("markers").is_none());
    // Its number is not made again.
    done(
        &mut project,
        op(json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": 50}})),
    );
    assert_eq!(ids(&project.timelines[0].markers), ["r4"]);
}

#[test]
fn the_markers_of_a_timeline_and_of_a_clip_are_kept_in_the_order_of_their_places() {
    let mut project = Project::sample();
    for (id, at) in [("r1", 50), ("r2", 10), ("x", 70), ("mid", 30)] {
        let marker = json!({"id": id, "at": at, "color": "mint"});
        done(
            &mut project,
            op(json!({"op": "add_marker", "timeline": "t1", "marker": marker})),
        );
        let on_clip = json!({"id": id, "at": tick(at), "length": 614});
        done(
            &mut project,
            op(json!({"op": "add_marker", "timeline": "t1", "clip": "c2", "marker": on_clip})),
        );
    }
    assert_eq!(ids(&project.timelines[0].markers), ["r2", "mid", "r1", "x"]);
    assert_eq!(ids(&clip(&project, "c2").markers), ["r2", "mid", "r1", "x"]);
    assert_eq!(project.timelines[0].markers[0].color, MarkerColor::Mint);
    // Ids that the client chose make none: `next_id` is where it was.
    assert_eq!(project.next_id, 3);
    // An id is held among the markers of one timeline, or of one clip, only.
    assert_eq!(clip(&project, "c1").markers, []);
    refused(
        &project,
        json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "x", "at": 99}}),
        &OpError::Taken {
            what: "marker",
            id: "x".into(),
        },
    );
    refused(
        &project,
        json!({"op": "add_marker", "timeline": "t1", "clip": "c2", "marker": {"id": "x", "at": 9}}),
        &OpError::Taken {
            what: "marker",
            id: "x".into(),
        },
    );
    done(
        &mut project,
        op(
            json!({"op": "add_marker", "timeline": "t1", "clip": "c1", "marker": {"id": "x", "at": 9}}),
        ),
    );
}

#[test]
fn a_marker_is_changed_and_moved_among_the_others() {
    let mut project = Project::sample();
    for at in [10, 30, 50] {
        done(
            &mut project,
            op(json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": at}})),
        );
    }
    assert_eq!(ids(&project.timelines[0].markers), ["r3", "r4", "r5"]);
    done(
        &mut project,
        op(json!({
            "op": "set_marker", "timeline": "t1", "id": "r3", "at": 40, "length": 25,
            "color": "rose", "name": "Chapter 2", "note": "Music in",
        })),
    );
    let markers = &project.timelines[0].markers;
    assert_eq!(ids(markers), ["r4", "r3", "r5"]);
    assert_eq!(
        markers[1],
        Marker {
            id: "r3".into(),
            at: 40,
            length: 25,
            color: MarkerColor::Rose,
            name: "Chapter 2".into(),
            note: "Music in".into(),
        }
    );
    // What is left out stays: only the note is set.
    done(
        &mut project,
        op(json!({"op": "set_marker", "timeline": "t1", "id": "r3", "note": ""})),
    );
    let marker = &project.timelines[0].markers[1];
    assert_eq!(
        (marker.at, marker.length, marker.note.as_str()),
        (40, 25, "")
    );
    assert_eq!(marker.name, "Chapter 2");
    // And so on a clip, at places of its media.
    done(
        &mut project,
        op(
            json!({"op": "add_marker", "timeline": "t1", "clip": "c1", "marker": {"id": "", "at": tick(20)}}),
        ),
    );
    done(
        &mut project,
        op(json!({"op": "set_marker", "timeline": "t1", "clip": "c1", "id": "r6", "at": tick(80)})),
    );
    assert_eq!(shown(&project), [("r6".to_owned(), 80)]);
}

#[test]
fn one_place_has_one_marker() {
    let mut project = Project::sample();
    for at in [10, 30] {
        done(
            &mut project,
            op(json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": at}})),
        );
    }
    let place = out("marker_place");
    refused(
        &project,
        json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": 30, "length": 5}}),
        &place,
    );
    refused(
        &project,
        json!({"op": "set_marker", "timeline": "t1", "id": "r3", "at": 30}),
        &place,
    );
    refused(
        &project,
        json!({"op": "set_markers", "timeline": "t1", "markers": [{"id": "", "at": 7}, {"id": "", "at": 7}]}),
        &place,
    );
    // A marker set to where it is, is where it is; and a clip has its own places.
    done(
        &mut project,
        op(json!({"op": "set_marker", "timeline": "t1", "id": "r3", "at": 10, "name": "Here"})),
    );
    done(
        &mut project,
        op(
            json!({"op": "add_marker", "timeline": "t1", "clip": "c1", "marker": {"id": "", "at": 30}}),
        ),
    );
}

#[test]
fn markers_set_whole_are_given_ids_put_in_order_and_taken_away_with_none() {
    let mut project = Project::sample();
    done(
        &mut project,
        op(json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": 5}})),
    );
    let set = done(
        &mut project,
        op(json!({
            "op": "set_markers", "timeline": "t1",
            "markers": [{"id": "", "at": 90}, {"id": "r3", "at": 40, "name": "Kept"}, {"id": "", "at": 2}],
        })),
    );
    // What was done names every marker by the id that it was given, in their order.
    let Op::SetMarkers {
        markers, clip: of, ..
    } = set
    else {
        panic!("{set:?}")
    };
    assert_eq!(of, None);
    assert_eq!(markers, project.timelines[0].markers);
    assert_eq!(ids(&markers), ["r5", "r3", "r4"]);
    assert_eq!(
        markers.iter().map(|m| m.at).collect::<Vec<_>>(),
        [2, 40, 90]
    );
    assert_eq!(project.next_id, 6);
    // Of a clip, and of none: Clear All.
    done(
        &mut project,
        op(
            json!({"op": "set_markers", "timeline": "t1", "clip": "c2", "markers": [{"id": "a", "at": 0}]}),
        ),
    );
    assert_eq!(ids(&clip(&project, "c2").markers), ["a"]);
    for of in [json!(null), json!("c2")] {
        let mut change = json!({"op": "set_markers", "timeline": "t1", "markers": []});
        if !of.is_null() {
            change["clip"] = of;
        }
        done(&mut project, op(change));
    }
    assert_eq!(project.timelines[0].markers, []);
    assert_eq!(clip(&project, "c2").markers, []);
}

#[test]
#[allow(clippy::too_many_lines, reason = "one story, told in order")]
fn a_marker_that_may_not_be_is_refused_and_the_project_is_left_as_it_was() {
    let mut project = Project::sample();
    done(
        &mut project,
        op(json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": 5}})),
    );
    let add =
        |marker: serde_json::Value| json!({"op": "add_marker", "timeline": "t1", "marker": marker});
    let on_clip = |marker: serde_json::Value| json!({"op": "add_marker", "timeline": "t1", "clip": "c1", "marker": marker});
    // A timeline has no frame before its first; a clip has media before where it begins.
    refused(&project, add(json!({"id": "", "at": -1})), &out("marker"));
    assert!(apply(
        &mut project.clone(),
        op(on_clip(json!({"id": "", "at": -1})))
    )
    .is_ok());
    refused(
        &project,
        add(json!({"id": "", "at": 9, "length": -1})),
        &out("marker"),
    );
    refused(
        &project,
        on_clip(json!({"id": "", "at": 9, "length": -1})),
        &out("marker"),
    );
    let large = OpError::TooLarge { what: "marker" };
    refused(&project, add(json!({"id": "", "at": LARGEST + 1})), &large);
    refused(
        &project,
        add(json!({"id": "", "at": LARGEST, "length": 1})),
        &large,
    );
    refused(
        &project,
        add(json!({"id": "", "at": 9, "name": "n".repeat(101)})),
        &out("marker_name"),
    );
    refused(
        &project,
        add(json!({"id": "", "at": 9, "note": "n".repeat(1001)})),
        &out("marker_note"),
    );
    assert!(apply(
        &mut project.clone(),
        op(add(
            json!({"id": "", "at": 9, "name": "名".repeat(100), "note": "注".repeat(1000)})
        ))
    )
    .is_ok());
    // An id that the engine may make later, and the name of a transaction.
    refused(
        &project,
        add(json!({"id": "r4", "at": 9})),
        &OpError::Reserved { id: "r4".into() },
    );
    refused(
        &project,
        add(json!({"id": "$m", "at": 9})),
        &OpError::Dollar { id: "$m".into() },
    );
    refused(
        &project,
        json!({"op": "set_markers", "timeline": "t1", "markers": [{"id": "$m", "at": 9}]}),
        &OpError::Dollar { id: "$m".into() },
    );
    refused(
        &project,
        json!({"op": "set_markers", "timeline": "t1", "markers": [{"id": "a", "at": 9}, {"id": "a", "at": 10}]}),
        &OpError::Taken {
            what: "marker",
            id: "a".into(),
        },
    );
    // What is named is there.
    let missing = |what: &'static str, id: &str| OpError::Missing {
        what,
        id: id.into(),
    };
    refused(
        &project,
        json!({"op": "add_marker", "timeline": "t9", "marker": {"id": "", "at": 9}}),
        &missing("timeline", "t9"),
    );
    refused(
        &project,
        json!({"op": "add_marker", "timeline": "t1", "clip": "c9", "marker": {"id": "", "at": 9}}),
        &missing("clip", "c9"),
    );
    refused(
        &project,
        json!({"op": "remove_marker", "timeline": "t1", "id": "r9"}),
        &missing("marker", "r9"),
    );
    // A marker of the timeline is not one of a clip.
    refused(
        &project,
        json!({"op": "remove_marker", "timeline": "t1", "clip": "c1", "id": "r3"}),
        &missing("marker", "r3"),
    );
    refused(
        &project,
        json!({"op": "set_marker", "timeline": "t1", "id": "r9", "at": 1}),
        &missing("marker", "r9"),
    );
    refused(
        &project,
        json!({"op": "set_markers", "timeline": "t1", "clip": "c9", "markers": []}),
        &missing("clip", "c9"),
    );
    refused(
        &project,
        json!({"op": "set_marker", "timeline": "t1", "id": "r3", "at": -4}),
        &out("marker"),
    );
    refused(
        &project,
        json!({"op": "set_marker", "timeline": "t1", "id": "r3", "name": "n".repeat(101)}),
        &out("marker_name"),
    );
    // A field that is not known is refused where it is read, and so is a colour that is none.
    for wrong in [
        json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": 9, "colour": "red"}}),
        json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": 9, "color": "orange"}}),
        json!({"op": "add_marker", "timeline": "t1", "track": "V1", "marker": {"id": "", "at": 9}}),
        json!({"op": "set_marker", "timeline": "t1", "id": "r3", "frame": 9}),
    ] {
        assert!(
            serde_json::from_value::<Op>(wrong.clone()).is_err(),
            "{wrong}"
        );
    }
}

#[test]
fn a_timeline_and_a_clip_have_no_more_markers_than_they_may() {
    let mut project = Project::sample();
    let most = i64::try_from(columbina_model::marker::MOST_MARKERS).unwrap();
    let markers: Vec<serde_json::Value> = (0..most).map(|at| json!({"id": "", "at": at})).collect();
    done(
        &mut project,
        op(json!({"op": "set_markers", "timeline": "t1", "markers": markers})),
    );
    refused(
        &project,
        json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": most}}),
        &out("markers"),
    );
    let more: Vec<serde_json::Value> = (0..=most).map(|at| json!({"id": "", "at": at})).collect();
    refused(
        &project,
        json!({"op": "set_markers", "timeline": "t1", "clip": "c1", "markers": more}),
        &out("markers"),
    );
}

#[test]
fn a_marker_of_a_clip_moves_with_its_clip_and_stays_on_its_moment_of_the_source() {
    let mut project = Project::sample();
    done(
        &mut project,
        op(
            json!({"op": "add_marker", "timeline": "t1", "clip": "c1", "marker": {"id": "", "at": tick(40)}}),
        ),
    );
    assert_eq!(shown(&project), [("r3".to_owned(), 40)]);
    // Moved, it goes along.
    done(
        &mut project,
        op(json!({"op": "move_clip", "timeline": "t1", "id": "c1", "track": "V1", "start": 300})),
    );
    assert_eq!(shown(&project), [("r3".to_owned(), 340)]);
    // Slipped ten frames later in its media, the moment is shown ten frames sooner.
    edited(
        &mut project,
        edit(json!({"edit": "slip", "timeline": "t1", "clip": "c1", "delta": 10, "linked": false})),
    );
    assert_eq!(shown(&project), [("r3".to_owned(), 330)]);
    // At twice the speed it is shown in half the frames; backward, from the other end.
    done(
        &mut project,
        op(json!({"op": "trim_clip", "timeline": "t1", "id": "c1", "start": 300, "length": 40})),
    );
    done(
        &mut project,
        op(json!({"op": "set_clip", "timeline": "t1", "id": "c1", "speed": {"num": 2, "den": 1}})),
    );
    assert_eq!(shown(&project), [("r3".to_owned(), 315)]);
    done(
        &mut project,
        op(json!({"op": "set_clip", "timeline": "t1", "id": "c1", "reverse": true})),
    );
    // It shows frames 10 to 89 of its media, the last first: frame 40 at its frame 24.
    assert_eq!(shown(&project), [("r3".to_owned(), 324)]);
    // None of this changed the marker.
    assert_eq!(clip(&project, "c1").markers, [Marker::at("r3", tick(40))]);
}

#[test]
fn a_marker_that_a_clip_is_trimmed_past_is_kept_and_shown_again_once_it_is_trimmed_back() {
    let mut project = Project::sample();
    for at in [10, 40] {
        done(
            &mut project,
            op(
                json!({"op": "add_marker", "timeline": "t1", "clip": "c1", "marker": {"id": "", "at": tick(at)}}),
            ),
        );
    }
    let kept = clip(&project, "c1").markers.clone();
    edited(
        &mut project,
        edit(
            json!({"edit": "trim", "timeline": "t1", "clip": "c1", "edge": "in", "delta": 20, "linked": false}),
        ),
    );
    // The one that is still shown is at its frame of the timeline; the other is not shown.
    assert_eq!(shown(&project), [("r4".to_owned(), 40)]);
    assert_eq!(clip(&project, "c1").markers, kept);
    edited(
        &mut project,
        edit(
            json!({"edit": "trim", "timeline": "t1", "clip": "c1", "edge": "out", "delta": -70, "linked": false}),
        ),
    );
    assert_eq!(shown(&project), []);
    assert_eq!(clip(&project, "c1").markers, kept);
    edited(
        &mut project,
        edit(
            json!({"edit": "trim", "timeline": "t1", "clip": "c1", "edge": "out", "delta": 70, "linked": false}),
        ),
    );
    edited(
        &mut project,
        edit(
            json!({"edit": "trim", "timeline": "t1", "clip": "c1", "edge": "in", "delta": -20, "linked": false}),
        ),
    );
    assert_eq!(
        shown(&project),
        [("r3".to_owned(), 10), ("r4".to_owned(), 40)]
    );
    assert_eq!(clip(&project, "c1").markers, kept);
}

#[test]
fn a_clip_cut_in_two_gives_each_marker_to_the_half_that_shows_its_place() {
    let mut project = Project::sample();
    // Shown at frames 10, 50 and 60; and one after what the clip shows, 150 frames into its
    // media, and one before the media begins.
    for at in [10, 50, 60, 150, -5] {
        let marker = json!({"id": "", "at": tick(at), "length": 3072, "name": format!("at {at}")});
        done(
            &mut project,
            op(json!({"op": "add_marker", "timeline": "t1", "clip": "c1", "marker": marker})),
        );
    }
    let before = shown(&project);
    assert_eq!(
        before,
        [
            ("r3".to_owned(), 10),
            ("r4".to_owned(), 50),
            ("r5".to_owned(), 60)
        ]
    );
    let all = clip(&project, "c1").markers.clone();
    edited(
        &mut project,
        edit(
            json!({"edit": "blade", "timeline": "t1", "at": 50, "tracks": ["V1"], "linked": false}),
        ),
    );
    let clips = &project.timelines[0].tracks[0].clips;
    assert_eq!(clips.len(), 2);
    // The first half keeps the id of the clip, and the markers before the cut in its media;
    // the second has those from the cut on, the one at the cut among them, each whole and
    // with its id.
    assert_eq!(clips[0].id, "c1");
    assert_eq!(ids(&clips[0].markers), ["r7", "r3"]);
    assert_eq!(ids(&clips[1].markers), ["r4", "r5", "r6"]);
    let mut together = [clips[0].markers.clone(), clips[1].markers.clone()].concat();
    together.sort_by_key(|marker| marker.at);
    assert_eq!(together, all);
    // Every marker is shown where it was.
    assert_eq!(shown(&project), before);
    // The half that is trimmed out again over a marker that was not shown comes to show it.
    let second = clips[1].id.clone();
    edited(
        &mut project,
        edit(
            json!({"edit": "trim", "timeline": "t1", "clip": second, "edge": "out", "delta": 60, "linked": false}),
        ),
    );
    assert_eq!(shown(&project).last(), Some(&("r6".to_owned(), 150)));
}

#[test]
fn a_clip_that_plays_backward_is_cut_with_its_markers_on_their_moments() {
    let mut project = Project::sample();
    done(
        &mut project,
        op(json!({"op": "set_clip", "timeline": "t1", "id": "c1", "reverse": true})),
    );
    for at in [20, 70, 49, 50] {
        done(
            &mut project,
            op(
                json!({"op": "add_marker", "timeline": "t1", "clip": "c1", "marker": {"id": "", "at": tick(at)}}),
            ),
        );
    }
    // Backward, frame `k` of the clip shows frame `99 - k` of its media.
    let before = shown(&project);
    assert_eq!(
        before,
        [
            ("r4".to_owned(), 29),
            ("r6".to_owned(), 49),
            ("r5".to_owned(), 50),
            ("r3".to_owned(), 79)
        ]
    );
    edited(
        &mut project,
        edit(
            json!({"edit": "blade", "timeline": "t1", "at": 50, "tracks": ["V1"], "linked": false}),
        ),
    );
    let clips = &project.timelines[0].tracks[0].clips;
    // The first half shows the later part of the media, and has its markers.
    assert_eq!(ids(&clips[0].markers), ["r6", "r4"]);
    assert_eq!(ids(&clips[1].markers), ["r3", "r5"]);
    assert_eq!(shown(&project), before);
}

#[test]
fn a_clip_with_speed_points_is_cut_with_its_markers_in_the_halves_that_show_them() {
    let mut project = Project::sample();
    // Forty frames at the speed of the source, a freeze of twenty, and forty more.
    done(
        &mut project,
        op(json!({
            "op": "set_retime", "timeline": "t1", "id": "c1",
            "retime": {"points": [
                {"frame": 0, "speed": {"num": 1, "den": 1}},
                {"frame": 40, "speed": {"num": 0, "den": 1}},
                {"frame": 60, "speed": {"num": 1, "den": 1}},
            ]},
        })),
    );
    for at in [10, 40, 60, 95] {
        done(
            &mut project,
            op(
                json!({"op": "add_marker", "timeline": "t1", "clip": "c1", "marker": {"id": "", "at": tick(at)}}),
            ),
        );
    }
    // Frame 60 of the media is shown 20 frames late, after the freeze; frame 95 is not shown.
    let before = shown(&project);
    assert_eq!(
        before,
        [
            ("r3".to_owned(), 10),
            ("r4".to_owned(), 40),
            ("r5".to_owned(), 80)
        ]
    );
    edited(
        &mut project,
        edit(
            json!({"edit": "blade", "timeline": "t1", "at": 50, "tracks": ["V1"], "linked": false}),
        ),
    );
    let clips = &project.timelines[0].tracks[0].clips;
    // The one that is not shown stays with the first half, which keeps the id of the clip.
    assert_eq!(ids(&clips[0].markers), ["r3", "r4", "r6"]);
    assert_eq!(ids(&clips[1].markers), ["r5"]);
    assert_eq!(shown(&project), before);
}

#[test]
fn the_markers_of_a_clip_of_no_source_count_its_frames_and_stay_at_their_frames_of_the_timeline() {
    let mut project = with_colour();
    for at in [5, 20, 40] {
        done(
            &mut project,
            op(
                json!({"op": "add_marker", "timeline": "t1", "clip": "c3", "marker": {"id": "", "at": at}}),
            ),
        );
    }
    let before = shown(&project);
    assert_eq!(
        before,
        [
            ("r4".to_owned(), 205),
            ("r5".to_owned(), 220),
            ("r6".to_owned(), 240)
        ]
    );
    // Cut in two: those of the second half count its frames, from its first.
    edited(
        &mut project,
        edit(
            json!({"edit": "blade", "timeline": "t1", "at": 220, "tracks": ["V1"], "linked": false}),
        ),
    );
    let clips = &project.timelines[0].tracks[0].clips;
    let (first, second) = (&clips[1], &clips[2]);
    assert_eq!(first.markers, [Marker::at("r4", 5)]);
    assert_eq!(second.markers, [Marker::at("r5", 0), Marker::at("r6", 20)]);
    assert_eq!(shown(&project), before);
    // Its head moved ten frames later: its markers stay at their frames of the timeline, and
    // the one that it is trimmed past is kept, before its first frame.
    let second = second.id.clone();
    edited(
        &mut project,
        edit(json!({"edit": "trim", "timeline": "t1", "clip": second, "edge": "in", "delta": 10})),
    );
    let trimmed = clip(&project, &second);
    assert_eq!(
        trimmed.markers,
        [Marker::at("r5", -10), Marker::at("r6", 10)]
    );
    assert_eq!(
        shown(&project),
        [("r4".to_owned(), 205), ("r6".to_owned(), 240)]
    );
    edited(
        &mut project,
        edit(json!({"edit": "trim", "timeline": "t1", "clip": second, "edge": "in", "delta": -10})),
    );
    assert_eq!(shown(&project), before);
    // Its tail moved: nothing of them changes.
    edited(
        &mut project,
        edit(json!({"edit": "trim", "timeline": "t1", "clip": second, "edge": "out", "delta": -5})),
    );
    assert_eq!(shown(&project), before);
}

#[test]
#[allow(clippy::too_many_lines, reason = "one story, told in order")]
fn a_clip_and_a_timeline_that_are_added_whole_bring_their_markers() {
    let mut project = Project::sample();
    let mut clip = Clip::of_media(
        "",
        "m1",
        columbina_model::Time {
            ticks: 0,
            scale: 15360,
        },
        150,
        50,
    );
    clip.markers = vec![
        Marker::at("", tick(30)),
        Marker::at("mine", tick(10)),
        Marker::at("", tick(20)),
    ];
    clip.name = Some("B-roll".into());
    let added = done(
        &mut project,
        Op::InsertClip {
            timeline: "t1".into(),
            track: "V1".into(),
            clip,
        },
    );
    // The clip is given its id first, then its markers theirs, in the order that they were
    // given in; they are then put in order.
    let Op::InsertClip { clip, .. } = added else {
        panic!("{added:?}")
    };
    assert_eq!(clip.id, "c3");
    assert_eq!(ids(&clip.markers), ["mine", "r5", "r4"]);
    assert_eq!(project.next_id, 6);
    // A track with such a clip, and a timeline with markers of its own.
    let mut track = columbina_model::Track::new("", columbina_model::TrackKind::Video);
    let mut on_track = Clip::of_media(
        "",
        "m1",
        columbina_model::Time {
            ticks: 0,
            scale: 15360,
        },
        0,
        50,
    );
    on_track.markers = vec![Marker::at("", 0)];
    track.clips = shared(vec![on_track]);
    let mut timeline = columbina_model::Timeline::new("", "Cut 2", RATE);
    timeline.tracks = shared(vec![track]);
    timeline.markers = vec![Marker::at("", 80), Marker::at("", 8)];
    timeline.start_timecode = Timecode::hour(RATE);
    let added = done(
        &mut project,
        Op::AddTimeline {
            timeline,
            index: None,
        },
    );
    let Op::AddTimeline { timeline, .. } = added else {
        panic!("{added:?}")
    };
    // The timeline, its track's clip and that clip's marker, then the markers of the timeline.
    assert_eq!(timeline.id, "t6");
    assert_eq!(timeline.tracks[0].clips[0].id, "c7");
    assert_eq!(ids(&timeline.tracks[0].clips[0].markers), ["r8"]);
    assert_eq!(ids(&timeline.markers), ["r10", "r9"]);
    assert_eq!(
        timeline.start_timecode,
        Timecode {
            frame: 90000,
            drop_frame: false
        }
    );
    // A marker in what is added that may not be is refused with it.
    let mut wrong = Clip::of_media(
        "",
        "m1",
        columbina_model::Time {
            ticks: 0,
            scale: 15360,
        },
        400,
        50,
    );
    wrong.markers = vec![Marker::at("a", 5), Marker::at("a", 9)];
    let mut tried = project.clone();
    let error = apply(
        &mut tried,
        Op::InsertClip {
            timeline: "t1".into(),
            track: "V1".into(),
            clip: wrong,
        },
    )
    .unwrap_err();
    assert_eq!(
        error,
        OpError::Taken {
            what: "marker",
            id: "a".into()
        }
    );
    assert_eq!(tried, project);
}

#[test]
#[allow(clippy::too_many_lines, reason = "one story, told in order")]
fn a_timeline_starts_at_the_timecode_that_it_is_set_to() {
    let mut project = Project::sample();
    assert_eq!(project.timelines[0].start_timecode, Timecode::ZERO);
    let set = done(
        &mut project,
        op(json!({"op": "set_timeline", "id": "t1", "start_timecode": {"frame": 90000}})),
    );
    assert_eq!(
        serde_json::to_value(&set).unwrap(),
        json!({
            "op": "set_timeline", "id": "t1", "start_timecode": {"frame": 90000, "drop_frame": false},
        })
    );
    assert_eq!(project.timelines[0].start_timecode, Timecode::hour(RATE));
    assert_eq!(
        project.timelines[0].start_timecode.text(RATE),
        "01:00:00:00"
    );
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(
        written["timelines"][0]["start_timecode"],
        json!({"frame": 90000, "drop_frame": false})
    );
    // 25 frames a second drops no frames, and a day has 2160000 of them.
    refused(
        &project,
        json!({"op": "set_timeline", "id": "t1", "start_timecode": {"frame": 0, "drop_frame": true}}),
        &out("start_timecode"),
    );
    refused(
        &project,
        json!({"op": "set_timeline", "id": "t1", "start_timecode": {"frame": -1}}),
        &out("start_timecode"),
    );
    refused(
        &project,
        json!({"op": "set_timeline", "id": "t1", "start_timecode": {"frame": 2_160_000}}),
        &out("start_timecode"),
    );
    // 29.97 does: the rate and the timecode are set together.
    done(
        &mut project,
        op(json!({
            "op": "set_timeline", "id": "t1", "rate": {"num": 30000, "den": 1001},
            "start_timecode": {"frame": 107_892, "drop_frame": true},
        })),
    );
    let timeline = &project.timelines[0];
    assert_eq!(timeline.start_timecode.text(timeline.rate), "01:00:00;00");
    assert_eq!(
        timeline
            .start_timecode
            .after(1800, timeline.rate)
            .text(timeline.rate),
        "01:01:00;02"
    );
    // A rate that drops none is refused while the timecode drops frames, and taken with one
    // that does not.
    refused(
        &project,
        json!({"op": "set_timeline", "id": "t1", "rate": {"num": 25, "den": 1}}),
        &out("start_timecode"),
    );
    refused(
        &project,
        json!({"op": "set_timeline", "id": "t1", "rate": {"num": 24000, "den": 1001}}),
        &out("start_timecode"),
    );
    done(
        &mut project,
        op(json!({"op": "set_timeline", "id": "t1", "rate": {"num": 60000, "den": 1001}})),
    );
    done(
        &mut project,
        op(json!({
            "op": "set_timeline", "id": "t1", "rate": {"num": 25, "den": 1},
            "start_timecode": {"frame": 0},
        })),
    );
    // Back at 00:00:00:00 it is written as it was before it could start elsewhere.
    assert_eq!(project, Project::sample());
    assert!(serde_json::to_value(&project).unwrap()["timelines"][0]
        .get("start_timecode")
        .is_none());
}

#[test]
fn a_clip_has_a_name_of_its_own_or_that_of_its_media() {
    let mut project = Project::sample();
    assert_eq!(clip(&project, "c1").name, None);
    let set = done(
        &mut project,
        op(json!({"op": "set_clip", "timeline": "t1", "id": "c1", "name": "Interview, take 2"})),
    );
    assert_eq!(
        serde_json::to_value(&set).unwrap(),
        json!({
            "op": "set_clip", "timeline": "t1", "id": "c1", "name": "Interview, take 2",
        })
    );
    assert_eq!(
        clip(&project, "c1").name.as_deref(),
        Some("Interview, take 2")
    );
    // It is shown by its own name; the other clip of the media by the name of the media, and
    // a clip of no media by none.
    assert_eq!(
        clip(&project, "c1").name_in(&project),
        Some("Interview, take 2")
    );
    assert_eq!(clip(&project, "c2").name_in(&project), Some("talk.mp4"));
    let colour = with_colour();
    assert_eq!(clip(&colour, "c3").name_in(&colour), None);
    // The media keeps its name, and so does the other clip of it.
    assert_eq!(project.media[0].name, "talk.mp4");
    assert_eq!(clip(&project, "c2").name, None);
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(
        written["timelines"][0]["tracks"][0]["clips"][0]["name"],
        "Interview, take 2"
    );
    assert!(written["timelines"][0]["tracks"][1]["clips"][0]
        .get("name")
        .is_none());
    // A name of no character or of too many is refused; `null` takes the name away.
    refused(
        &project,
        json!({"op": "set_clip", "timeline": "t1", "id": "c1", "name": ""}),
        &out("clip_name"),
    );
    refused(
        &project,
        json!({"op": "set_clip", "timeline": "t1", "id": "c1", "name": "n".repeat(101)}),
        &out("clip_name"),
    );
    done(
        &mut project,
        op(json!({"op": "set_clip", "timeline": "t1", "id": "c1", "name": "名".repeat(100)})),
    );
    let cleared = done(
        &mut project,
        op(json!({"op": "set_clip", "timeline": "t1", "id": "c1", "name": null})),
    );
    assert_eq!(
        serde_json::to_value(&cleared).unwrap(),
        json!({
            "op": "set_clip", "timeline": "t1", "id": "c1", "name": null,
        })
    );
    assert_eq!(project, Project::sample());
    // A clip that is cut in two has the name in both halves.
    done(
        &mut project,
        op(json!({"op": "set_clip", "timeline": "t1", "id": "c1", "name": "Wide"})),
    );
    edited(
        &mut project,
        edit(
            json!({"edit": "blade", "timeline": "t1", "at": 50, "tracks": ["V1"], "linked": false}),
        ),
    );
    let clips = &project.timelines[0].tracks[0].clips;
    assert_eq!(
        (clips[0].name.as_deref(), clips[1].name.as_deref()),
        (Some("Wide"), Some("Wide"))
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "one story, told in order")]
fn the_facts_of_media_say_the_timecode_of_its_first_frame_and_its_reel() {
    let mut project = Project::sample();
    let set = done(
        &mut project,
        op(json!({
            "op": "set_media_timecode", "id": "m1",
            "timecode": {"frame": 90000, "drop_frame": false}, "reel": "A001",
        })),
    );
    assert!(matches!(set, Op::SetMediaTimecode { .. }));
    let facts = &project.media[0].facts;
    assert_eq!(
        facts.timecode,
        Some(Timecode {
            frame: 90000,
            drop_frame: false
        })
    );
    assert_eq!(facts.reel.as_deref(), Some("A001"));
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(
        written["media"][0]["facts"]["timecode"],
        json!({"frame": 90000, "drop_frame": false})
    );
    assert_eq!(written["media"][0]["facts"]["reel"], "A001");
    // Both are set, whole: one that is left out is taken away.
    done(
        &mut project,
        op(json!({"op": "set_media_timecode", "id": "m1", "timecode": {"frame": 0}})),
    );
    let facts = &project.media[0].facts;
    assert_eq!(
        (facts.timecode, facts.reel.as_deref()),
        (Some(Timecode::ZERO), None)
    );
    // 00:00:00:00 is a timecode, and is written, unlike a file that says none.
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(
        written["media"][0]["facts"]["timecode"],
        json!({"frame": 0, "drop_frame": false})
    );
    assert!(written["media"][0]["facts"].get("reel").is_none());
    refused(
        &project,
        json!({"op": "set_media_timecode", "id": "m9"}),
        &OpError::Missing {
            what: "media",
            id: "m9".into(),
        },
    );
    // The picture of m1 has 25 frames a second, which drop none, and a day of 2160000.
    refused(
        &project,
        json!({"op": "set_media_timecode", "id": "m1", "timecode": {"frame": 0, "drop_frame": true}}),
        &out("timecode"),
    );
    refused(
        &project,
        json!({"op": "set_media_timecode", "id": "m1", "timecode": {"frame": 2_160_000}}),
        &out("timecode"),
    );
    refused(
        &project,
        json!({"op": "set_media_timecode", "id": "m1", "timecode": {"frame": -1}}),
        &out("timecode"),
    );
    refused(
        &project,
        json!({"op": "set_media_timecode", "id": "m1", "reel": ""}),
        &out("reel"),
    );
    refused(
        &project,
        json!({"op": "set_media_timecode", "id": "m1", "reel": "r".repeat(256)}),
        &out("reel"),
    );
    done(
        &mut project,
        op(json!({"op": "set_media_timecode", "id": "m1"})),
    );
    assert_eq!(project, Project::sample());
    // Sound alone has no frames to count a timecode in, but may have a reel.
    let mut sound = columbina_model::Media::clone(&Project::sample().media[0]);
    sound.id = String::new();
    sound.facts.video = None;
    done(
        &mut project,
        Op::AddMedia {
            media: sound,
            index: None,
        },
    );
    refused(
        &project,
        json!({"op": "set_media_timecode", "id": "m3", "timecode": {"frame": 0}}),
        &out("timecode"),
    );
    done(
        &mut project,
        op(json!({"op": "set_media_timecode", "id": "m3", "reel": "SOUND 12"})),
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "one story, told in order")]
fn the_facts_of_media_of_sound_alone_say_the_time_reference_of_its_sound() {
    let mut project = Project::sample();
    assert!(!serde_json::to_string(&project)
        .unwrap()
        .contains("time_reference"));
    // Sound alone, as a recorder writes it: m3, of 48000 samples a second.
    let mut sound = columbina_model::Media::clone(&project.media[0]);
    sound.id = String::new();
    sound.facts.video = None;
    done(
        &mut project,
        Op::AddMedia {
            media: sound,
            index: None,
        },
    );
    let without = project.clone();
    // Its first sample was taken an hour after midnight.
    let hour = Time {
        ticks: 172_800_000,
        scale: 48000,
    };
    let set = done(
        &mut project,
        op(json!({
            "op": "set_media_timecode", "id": "m3", "reel": "SOUND 12",
            "time_reference": {"ticks": 172_800_000, "scale": 48000},
        })),
    );
    let facts = &project.media[1].facts;
    assert_eq!(
        (facts.time_reference, facts.reel.as_deref(), facts.timecode),
        (Some(hour), Some("SOUND 12"), None)
    );
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(
        written["media"][1]["facts"]["time_reference"],
        json!({"ticks": 172_800_000, "scale": 48000})
    );
    assert_eq!(Project::from_value(written).unwrap(), project);
    // The operation is written with it; one of media that says none is written as it was
    // before there was any.
    assert_eq!(
        serde_json::to_value(&set).unwrap(),
        json!({
            "op": "set_media_timecode", "id": "m3", "timecode": null, "reel": "SOUND 12",
            "time_reference": {"ticks": 172_800_000, "scale": 48000},
        })
    );
    let none = Op::SetMediaTimecode {
        id: "m3".into(),
        timecode: None,
        reel: None,
        time_reference: None,
    };
    assert_eq!(
        serde_json::to_value(&none).unwrap(),
        json!({"op": "set_media_timecode", "id": "m3", "timecode": null, "reel": null})
    );
    // All are set, whole: one that is left out is taken away, and written no more.
    done(
        &mut project,
        op(json!({"op": "set_media_timecode", "id": "m3", "reel": "SOUND 12"})),
    );
    assert_eq!(project.media[1].facts.time_reference, None);
    let written = serde_json::to_value(&project).unwrap();
    assert!(written["media"][1]["facts"].get("time_reference").is_none());
    // Midnight is a time, and is written, unlike a file that says none; and so is the last
    // sample of the day.
    for ticks in [0_i64, 86400 * 48000 - 1] {
        done(
            &mut project,
            op(json!({
                "op": "set_media_timecode", "id": "m3",
                "time_reference": {"ticks": ticks, "scale": 48000},
            })),
        );
        let written = serde_json::to_value(&project).unwrap();
        assert_eq!(
            written["media"][1]["facts"]["time_reference"],
            json!({"ticks": ticks, "scale": 48000})
        );
    }
    // Before midnight, a day or more after it, or counted at another rate than that of the
    // sound, it is no time reference.
    for wrong in [
        json!({"ticks": -1, "scale": 48000}),
        json!({"ticks": 86400_i64 * 48000, "scale": 48000}),
        json!({"ticks": 0, "scale": 44100}),
    ] {
        refused(
            &project,
            json!({"op": "set_media_timecode", "id": "m3", "time_reference": wrong}),
            &out("time_reference"),
        );
    }
    // Media with a picture has a timecode, and no time reference.
    refused(
        &project,
        json!({
            "op": "set_media_timecode", "id": "m1",
            "time_reference": {"ticks": 0, "scale": 48000},
        }),
        &out("time_reference"),
    );
    // Nor is a project read whose media says one that it cannot have.
    let mut value = serde_json::to_value(&without).unwrap();
    value["media"][0]["facts"]["time_reference"] = json!({"ticks": 0, "scale": 48000});
    let error = Project::from_value(value).unwrap_err().to_string();
    assert!(error.contains("time reference"), "{error}");
    // Taken away, the project is as it was before it was set.
    done(
        &mut project,
        op(json!({"op": "set_media_timecode", "id": "m3"})),
    );
    assert_eq!(project, without);
}

/// A project with all of it: markers on a timeline and on its clips, a start timecode, a name
/// of a clip's own, and the timecode and the reel of its media.
fn full() -> Project {
    let mut project = with_colour();
    for change in [
        json!({"op": "set_timeline", "id": "t1", "start_timecode": {"frame": 90000}}),
        json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": 50, "length": 25, "color": "lemon", "name": "Chapter 1", "note": "Opening"}}),
        json!({"op": "add_marker", "timeline": "t1", "marker": {"id": "", "at": 0}}),
        json!({"op": "add_marker", "timeline": "t1", "clip": "c1", "marker": {"id": "", "at": tick(40), "color": "cocoa"}}),
        json!({"op": "add_marker", "timeline": "t1", "clip": "c3", "marker": {"id": "", "at": 12}}),
        json!({"op": "set_clip", "timeline": "t1", "id": "c2", "name": "Sync sound"}),
        json!({"op": "set_media_timecode", "id": "m1", "timecode": {"frame": 107_000}, "reel": "A001"}),
    ] {
        apply(&mut project, op(change)).unwrap();
    }
    project
}

#[test]
#[allow(clippy::too_many_lines, reason = "one story, told in order")]
fn a_project_with_markers_timecodes_and_names_is_written_and_read_back_as_it_is() {
    let project = full();
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(Project::from_value(written.clone()).unwrap(), project);
    // As the store writes it, and reads it.
    let text = serde_json::to_string_pretty(&project).unwrap();
    let read = Project::from_value(serde_json::from_str(&text).unwrap()).unwrap();
    assert_eq!(read, project);
    assert_eq!(serde_json::to_string_pretty(&read).unwrap(), text);
    // Markers that are written out of their order are put in it; `next_id` is raised above
    // the number of a marker that the engine could have made.
    let mut shuffled = written.clone();
    let markers = shuffled["timelines"][0]["markers"].as_array_mut().unwrap();
    markers.reverse();
    markers[0]["id"] = "r70".into();
    let read = Project::from_value(shuffled).unwrap();
    assert_eq!(
        read.timelines[0]
            .markers
            .iter()
            .map(|m| m.at)
            .collect::<Vec<_>>(),
        [0, 50]
    );
    assert_eq!(read.next_id, 71);
    // What an operation would refuse is refused where a project is read.
    let wrong = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut value = written.clone();
        change(&mut value);
        Project::from_value(value).unwrap_err().to_string()
    };
    let twice = wrong(&|v| {
        v["timelines"][0]["markers"][1]["id"] = v["timelines"][0]["markers"][0]["id"].clone();
    });
    assert!(twice.contains("held by another marker"), "{twice}");
    let place = wrong(&|v| v["timelines"][0]["markers"][1]["at"] = 0.into());
    assert!(
        place.contains("a marker is at that place already"),
        "{place}"
    );
    let before = wrong(&|v| v["timelines"][0]["markers"][0]["at"] = (-1).into());
    assert!(before.contains("before the first frame"), "{before}");
    let nameless =
        wrong(&|v| v["timelines"][0]["tracks"][0]["clips"][0]["markers"][0]["id"] = "".into());
    assert!(nameless.contains("has no id"), "{nameless}");
    let dollar =
        wrong(&|v| v["timelines"][0]["tracks"][0]["clips"][0]["markers"][0]["id"] = "$m".into());
    assert!(dollar.contains("$m"), "{dollar}");
    let drop = wrong(&|v| v["timelines"][0]["start_timecode"]["drop_frame"] = true.into());
    assert!(drop.contains("drops frames"), "{drop}");
    let empty = wrong(&|v| v["timelines"][0]["tracks"][1]["clips"][0]["name"] = "".into());
    assert!(empty.contains("name of a clip"), "{empty}");
    let reel = wrong(&|v| v["media"][0]["facts"]["reel"] = "".into());
    assert!(reel.contains("reel"), "{reel}");
    let day = wrong(&|v| v["media"][0]["facts"]["timecode"]["frame"] = 2_160_000.into());
    assert!(day.contains("timecode of the first frame"), "{day}");
    let unknown = wrong(&|v| v["timelines"][0]["markers"][0]["keyword"] = "x".into());
    assert!(unknown.contains("unknown field `keyword`"), "{unknown}");
}

/// The fields that this file is about, as they are written in a project.
const NEW_KEYS: [&str; 5] = [
    "\"markers\"",
    "\"start_timecode\"",
    "\"timecode\"",
    "\"reel\"",
    "\"name\": \"Sync",
];

#[test]
fn a_project_without_them_is_written_as_it_was() {
    // None of the fields is written where it has no value: the sample is written without
    // any of them, and read and written back to the byte.
    let sample = Project::sample();
    let text = serde_json::to_string_pretty(&sample).unwrap();
    for key in NEW_KEYS {
        assert!(
            !text.contains(key),
            "{key} is written in a project without it"
        );
    }
    let clip = &serde_json::to_value(&sample).unwrap()["timelines"][0]["tracks"][0]["clips"][0];
    assert!(clip.get("name").is_none() && clip.get("markers").is_none());
    let read = Project::from_value(serde_json::from_str(&text).unwrap()).unwrap();
    assert_eq!(read, sample);
    assert_eq!(serde_json::to_string_pretty(&read).unwrap(), text);
    // And one that has them is written with them, so the check above tells.
    let text = serde_json::to_string_pretty(&full()).unwrap();
    for key in NEW_KEYS {
        assert!(
            text.contains(key),
            "{key} is not written in a project with it"
        );
    }
}

/// A project as the engine wrote it before it knew markers, start timecodes, names of clips
/// and the timecode of media (`fb24c043`, by `serde_json::to_string_pretty`, as the store
/// writes `project.json`): the base of the examples of the operations with most of the
/// examples applied, so that it has a little of everything of schema 6.
const WRITTEN_BEFORE: &str = include_str!("data/schema6-before-markers.json");

#[test]
fn a_project_that_an_engine_without_them_wrote_is_read_and_written_back_byte_for_byte() {
    let text = WRITTEN_BEFORE.replace("\r\n", "\n");
    let project = Project::from_value(serde_json::from_str(&text).unwrap()).unwrap();
    let mut again = serde_json::to_string_pretty(&project).unwrap();
    again.push('\n');
    assert_eq!(again, text);
    // It is a project with clips, timelines and media to tell by, and none of the new fields.
    assert!(
        project
            .timelines
            .iter()
            .flat_map(|t| &t.tracks)
            .map(|r| r.clips.len())
            .sum::<usize>()
            >= 4
    );
    assert!(!project.media.is_empty() && !project.photos.is_empty());
    for timeline in &project.timelines {
        assert!(timeline.markers.is_empty() && timeline.start_timecode.is_zero());
        for clip in timeline.tracks.iter().flat_map(|track| &track.clips) {
            assert!(clip.markers.is_empty() && clip.name.is_none());
        }
    }
    for media in &project.media {
        assert!(media.facts.timecode.is_none() && media.facts.reel.is_none());
        assert!(media.facts.time_reference.is_none());
    }
}

#[test]
fn a_change_of_markers_or_of_the_timecode_of_media_that_changes_nothing_makes_no_step() {
    let mut history = History::new(full());
    let revision = history.revision();
    let markers = serde_json::to_value(&history.project().timelines[0].markers).unwrap();
    let id = markers[0]["id"].clone();
    for change in [
        json!({"op": "set_marker", "timeline": "t1", "id": id, "at": 0, "color": "blue"}),
        json!({"op": "set_markers", "timeline": "t1", "markers": markers}),
        json!({"op": "set_markers", "timeline": "t1", "clip": "c2", "markers": []}),
        json!({"op": "set_media_timecode", "id": "m1", "timecode": {"frame": 107_000}, "reel": "A001"}),
    ] {
        let nothing = history.change(vec![Change::Op(op(change.clone()))], "desktop", |c, _| c);
        assert_eq!(nothing.err(), Some(TransactionError::Empty), "{change}");
    }
    assert_eq!(history.revision(), revision);
    assert!(!history.can_undo());
    // Edits and operations together are one step, which is taken back and done again whole.
    let before = history.project().clone();
    let changed = history
        .change(
            vec![
                Change::Op(op(json!({"op": "set_marker", "timeline": "t1", "id": id, "at": 7}))),
                Change::Edit(edit(
                    json!({"edit": "blade", "timeline": "t1", "at": 60, "tracks": ["V1"], "linked": false}),
                )),
                Change::Op(op(json!({"op": "set_markers", "timeline": "t1", "markers": []}))),
            ],
            "desktop",
            |c, _| c,
        )
        .unwrap();
    let after = history.project().clone();
    assert_eq!(after.timelines[0].markers, []);
    // The first half of c1 keeps the marker of the clip, which it shows: it has what it had,
    // and no operation is made for it.
    assert_eq!(shown(&after), shown(&before));
    assert!(changed
        .applied
        .done
        .iter()
        .all(|done| !matches!(done, Op::SetMarkers { clip: Some(_), .. })));
    history.undo("desktop").unwrap().unwrap();
    let mut undone = history.project().clone();
    undone.next_id = before.next_id;
    assert_eq!(undone, before);
    history.redo("desktop").unwrap().unwrap();
    assert_eq!(history.project(), &after);
}
