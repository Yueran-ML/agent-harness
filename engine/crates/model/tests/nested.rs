//! A clip that is cut from a track of another timeline (`Source::Nested`): how it is written
//! and read, what it may name, and what is refused of it.

use columbina_model::footage::footage;
use columbina_model::resolve::video_at;
use columbina_model::shared::shared;
use columbina_model::{
    apply, expand, Angle, Clip, Edge, Edit, EditError, Expansion, Invalid, Marker, Multicam, Op,
    OpError, Project, Rate, Source, SyncBy, Time, Timeline, Track, TrackKind,
};
use serde_json::json;

/// A place `ticks` into the media of the sample, in the ticks of its scale.
const fn at(ticks: i64) -> Time {
    Time {
        ticks,
        scale: 15360,
    }
}

/// A place `ticks` into a timeline of 25 frames a second, as a clip cut from a track of it
/// begins at: in ticks of its frames in 1024 parts, 25600 a second.
const fn place(ticks: i64) -> Time {
    Time {
        ticks,
        scale: 25600,
    }
}

/// The sample, whose timeline `t1` has the tracks `V1` and `A1`, with another timeline, `t2`,
/// a multicam clip of a track of picture `V2`, which holds a clip of the sample's media,
/// another of picture, `V3`, which are its two angles, and one of sound, `A2`. The ids that the
/// tests give are below its `next_id`.
fn project() -> Project {
    let mut project = Project::sample();
    let mut other = Timeline::new("t2", "Angles", Rate { num: 25, den: 1 });
    let angle = |name: &str, video: &str| Angle {
        name: name.into(),
        video: Some(video.into()),
        audio: None,
    };
    other.multicam = Some(Multicam {
        angles: vec![angle("Wide", "V2"), angle("Close", "V3")],
        sync: SyncBy::Timecode,
        bin: None,
    });
    other.tracks = shared(vec![
        Track::new("V2", TrackKind::Video).with_clips(vec![Clip::of_media(
            "c3",
            "m1",
            at(0),
            0,
            100,
        )]),
        Track::new("V3", TrackKind::Video),
        Track::new("A2", TrackKind::Audio),
    ]);
    project.timelines.push(other.into());
    project.next_id = 20;
    project
}

/// Put `clip` on track `track` of timeline `timeline`.
fn insert(timeline: &str, track: &str, clip: Clip) -> Op {
    Op::InsertClip {
        timeline: timeline.into(),
        track: track.into(),
        clip,
    }
}

/// A clip `id` of track `track` of timeline `timeline` from its first frame, at frame 100
/// for 50 frames.
fn nested(id: &str, timeline: &str, track: &str) -> Clip {
    Clip::of_nested(id, timeline, track, place(0), 100, 50)
}

/// The project with clip `c4` on `V1` of `t1`, cut from `V2` of `t2`.
fn with_nested() -> Project {
    let mut project = project();
    apply(&mut project, insert("t1", "V1", nested("c4", "t2", "V2"))).unwrap();
    project
}

/// What is wrong with `project` once `change` was made in a copy of it, as it is read.
fn invalid(project: &Project, change: impl FnOnce(&mut Project)) -> Invalid {
    let mut changed = project.clone();
    change(&mut changed);
    changed.validate().unwrap_err()
}

#[test]
fn a_clip_of_a_track_of_another_timeline_is_written_by_its_timeline_its_track_and_its_place() {
    let project = with_nested();
    let value = serde_json::to_value(&project).unwrap();
    assert_eq!(
        value["timelines"][0]["tracks"][0]["clips"][1]["source"],
        json!({
            "kind": "nested",
            "timeline": "t2",
            "track": "V2",
            "in": { "ticks": 0, "scale": 25600 },
        })
    );
    let read: Project = serde_json::from_value(value).unwrap();
    let clip = &read.timelines[0].tracks[0].clips[1];
    assert_eq!(clip, &project.timelines[0].tracks[0].clips[1]);
    assert_eq!(
        clip.nested().map(|(t, r)| (t.as_str(), r.as_str())),
        Some(("t2", "V2"))
    );
    assert_eq!((clip.media(), clip.source_in()), (None, Some(place(0))));
    // What is read is written as it was.
    let again = serde_json::to_string(&read).unwrap();
    let once_more: Project = serde_json::from_str(&again).unwrap();
    assert_eq!(serde_json::to_string(&once_more).unwrap(), again);
}

#[test]
fn a_project_without_such_a_clip_is_written_as_it_was_before_there_were_any() {
    let sample = Project::sample();
    let text = serde_json::to_string(&sample).unwrap();
    assert_eq!(text.matches("nested").count(), 0);
    // The source of a clip of media, to the byte.
    let source = serde_json::to_string(&sample.timelines[0].tracks[0].clips[0].source).unwrap();
    assert_eq!(
        source,
        r#"{"kind":"media","media":"m1","in":{"ticks":0,"scale":15360}}"#
    );
}

#[test]
fn a_source_of_a_kind_that_is_not_known_or_with_a_field_too_many_is_not_read() {
    let read = |source: serde_json::Value| serde_json::from_value::<Source>(source);
    let good = json!({ "kind": "nested", "timeline": "t2", "track": "V2", "in": place(0) });
    assert_eq!(
        read(good).unwrap(),
        Source::Nested {
            timeline: "t2".into(),
            track: "V2".into(),
            source_in: place(0),
        }
    );
    let more =
        json!({ "kind": "nested", "timeline": "t2", "track": "V2", "in": place(0), "angle": 1 });
    assert!(read(more).is_err());
    let less = json!({ "kind": "nested", "timeline": "t2", "in": place(0) });
    assert!(read(less).is_err());
}

#[test]
fn a_clip_of_a_timeline_or_of_a_track_that_is_not_there_is_refused() {
    let mut project = project();
    let before = project.clone();
    assert_eq!(
        apply(&mut project, insert("t1", "V1", nested("c4", "t9", "V2"))),
        Err(OpError::Missing {
            what: "timeline",
            id: "t9".into()
        })
    );
    assert_eq!(
        apply(&mut project, insert("t1", "V1", nested("c4", "t2", "V9"))),
        Err(OpError::Missing {
            what: "track",
            id: "V9".into()
        })
    );
    assert_eq!(project, before);
}

#[test]
fn a_project_whose_clip_names_a_timeline_that_is_gone_is_not_read_and_the_clip_is_named() {
    let gone = invalid(&with_nested(), |project| {
        project.timelines[0].tracks[0].clips[1].source = Source::Nested {
            timeline: "t9".into(),
            track: "V2".into(),
            source_in: place(0),
        };
    });
    assert_eq!(
        gone,
        Invalid {
            what: "clip",
            id: "c4".into(),
            error: OpError::Missing {
                what: "timeline",
                id: "t9".into()
            },
        }
    );
    // And as JSON, by the name of the clip.
    let mut value = serde_json::to_value(with_nested()).unwrap();
    value["timelines"][0]["tracks"][0]["clips"][1]["source"]["track"] = "V9".into();
    let error = serde_json::from_value::<Project>(value)
        .unwrap_err()
        .to_string();
    assert!(error.contains("c4") && error.contains("V9"), "{error}");
}

#[test]
fn a_clip_on_a_track_of_picture_is_not_cut_from_a_track_of_sound_nor_the_other_way() {
    let mut project = project();
    assert_eq!(
        apply(&mut project, insert("t1", "V1", nested("c4", "t2", "A2"))),
        Err(OpError::WrongTrack {
            what: "clip of an audio track",
            kind: TrackKind::Video
        })
    );
    assert_eq!(
        apply(&mut project, insert("t1", "A1", nested("c4", "t2", "V2"))),
        Err(OpError::WrongTrack {
            what: "clip of a video track",
            kind: TrackKind::Audio
        })
    );
    apply(&mut project, insert("t1", "A1", nested("c4", "t2", "A2"))).unwrap();
}

#[test]
fn a_clip_does_not_begin_before_the_first_frame_of_the_other_timeline() {
    let mut project = project();
    let mut early = nested("c4", "t2", "V2");
    early.source = Source::Nested {
        timeline: "t2".into(),
        track: "V2".into(),
        source_in: place(-1),
    };
    assert_eq!(
        apply(&mut project, insert("t1", "V1", early.clone())),
        Err(OpError::OutOfRange { what: "source_in" })
    );
    // However short that timeline is now, a clip may go on past its end.
    early.source = Source::Nested {
        timeline: "t2".into(),
        track: "V2".into(),
        source_in: place(25600 * 3600),
    };
    apply(&mut project, insert("t1", "V1", early)).unwrap();
}

#[test]
fn a_multicam_clip_does_not_show_itself_for_it_holds_no_clip_of_a_timeline() {
    let mut project = project();
    assert_eq!(
        apply(&mut project, insert("t2", "V2", nested("c4", "t2", "V2"))),
        Err(OpError::OneLevel {
            clip: "c4".into(),
            timeline: "t2".into()
        })
    );
}

#[test]
fn a_timeline_is_not_shown_inside_itself_through_another_for_only_a_multicam_clip_is_cut_from() {
    let mut project = with_nested();
    let before = project.clone();
    // `t1` shows `t2` by `c4`: `t2` cannot show `t1`, by whichever track of it, for `t1` is
    // not a multicam clip.
    for (track, onto) in [("V1", "V2"), ("A1", "A2")] {
        assert_eq!(
            apply(&mut project, insert("t2", onto, nested("c5", "t1", track))),
            Err(OpError::OneLevel {
                clip: "c5".into(),
                timeline: "t1".into()
            }),
            "{track}"
        );
    }
    assert_eq!(project, before);
}

#[test]
fn a_project_whose_timelines_show_each_other_is_not_read_and_a_clip_of_the_ring_is_named() {
    let ring = invalid(&with_nested(), |project| {
        project.timelines[1].tracks[0]
            .clips
            .push(nested("c5", "t1", "V1").into());
    });
    assert_eq!(
        ring,
        Invalid {
            what: "clip",
            id: "c4".into(),
            error: OpError::Nested {
                clip: "c4".into(),
                timeline: "t1".into()
            },
        }
    );
}

#[test]
fn a_timeline_and_a_track_that_a_clip_is_cut_from_stay_until_the_clip_is_gone() {
    let mut project = with_nested();
    assert_eq!(
        apply(&mut project, Op::RemoveTimeline { id: "t2".into() }),
        Err(OpError::InUse {
            what: "timeline",
            id: "t2".into(),
            by: "c4".into()
        })
    );
    let track = |id: &str| Op::RemoveTrack {
        timeline: "t2".into(),
        id: id.into(),
    };
    assert_eq!(
        apply(&mut project, track("V2")),
        Err(OpError::InUse {
            what: "track",
            id: "V2".into(),
            by: "c4".into()
        })
    );
    // A track of it that no clip is cut from goes, and all of it once the clip is gone.
    apply(&mut project, track("A2")).unwrap();
    let gone = Op::RemoveClip {
        timeline: "t1".into(),
        id: "c4".into(),
    };
    apply(&mut project, gone).unwrap();
    apply(&mut project, Op::RemoveTimeline { id: "t2".into() }).unwrap();
}

#[test]
fn such_a_clip_gives_a_layer_of_what_the_other_timeline_shows_and_it_has_footage() {
    let project = with_nested();
    let timeline = &project.timelines[0];
    let clip = &timeline.tracks[0].clips[1];
    // Frame 120 is inside the clip, and inside nothing else of the track: its layer is a
    // picture of the other timeline (`tests/nested_picture.rs`).
    let layers = video_at(timeline, &project, 120);
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].clip, "c4");
    assert_eq!(video_at(timeline, &project, 50).len(), 1);
    // It is cut from what lasts as the other timeline does, 100 frames of 25 a second, and
    // has the size of that timeline for its picture.
    let other = &project.timelines[1];
    let found = footage(&project, clip).unwrap();
    assert_eq!(found.duration, place(100 * 1024));
    assert_eq!(
        found.picture.map(|picture| (picture.rate, picture.size)),
        Some((other.rate, (other.width, other.height)))
    );
    assert_eq!((found.sound, found.lasts()), (None, true));
    // Its markers are at places of the other timeline, as those of a clip of media are at
    // places of its media, and it is shown by the name of that timeline.
    assert!(!clip.marks_own_frames());
    assert_eq!(clip.name_in(&project), Some("Angles"));
}

/// Move the end of clip `c4` of `t1` by `delta` frames, and nothing else.
fn trim_end(project: &mut Project, delta: i64) -> Result<Expansion, EditError> {
    let trim = Edit::Trim {
        timeline: "t1".into(),
        clip: "c4".into(),
        edge: Edge::Out,
        delta,
        ripple: false,
        linked: false,
    };
    expand(project, trim)
}

#[test]
fn such_a_clip_is_trimmed_as_far_as_the_other_timeline_lasts_now_and_no_further() {
    let mut project = with_nested();
    let length = |project: &Project| project.timelines[0].tracks[0].clips[1].length;
    // It shows the frames 0 to 49 of the 100 that the other timeline lasts.
    trim_end(&mut project, 30).unwrap();
    assert_eq!(length(&project), 80);
    // Asked for more than there is, its end goes as far as there is, as that of a clip of
    // media does.
    trim_end(&mut project, 30).unwrap();
    assert_eq!(length(&project), 100);
    assert!(matches!(
        trim_end(&mut project, 1),
        Err(EditError::NoHandles { .. })
    ));
    assert_eq!(length(&project), 100);
    // The other timeline made longer, there is more of it to show.
    project.timelines[1].tracks[0].clips[0].length = 110;
    trim_end(&mut project, 30).unwrap();
    assert_eq!(length(&project), 110);
}

#[test]
fn such_a_clip_is_given_another_track_of_its_timeline_and_no_other_source() {
    let mut project = with_nested();
    let before = project.clone();
    let to = |source: serde_json::Value| -> Op {
        let op = json!({ "op": "set_clip", "timeline": "t1", "id": "c4", "source": source });
        serde_json::from_value(op).unwrap()
    };
    let of = |timeline: &str, track: &str| json!({ "kind": "nested", "timeline": timeline, "track": track, "in": place(1024) });
    // Another angle: another track of the same timeline, from another place in it.
    let back = apply(&mut project, to(of("t2", "V3"))).unwrap();
    let clip = &project.timelines[0].tracks[0].clips[1];
    assert_eq!(
        clip.nested().map(|(t, r)| (t.as_str(), r.as_str())),
        Some(("t2", "V3"))
    );
    assert_eq!(clip.source_in(), Some(place(1024)));
    apply(&mut project, back).unwrap();
    assert_eq!(project, before);
    // Not a track of another kind, another timeline, or media.
    assert_eq!(
        apply(&mut project, to(of("t2", "A2"))),
        Err(OpError::WrongTrack {
            what: "clip of an audio track",
            kind: TrackKind::Video
        })
    );
    let refused = OpError::Source { clip: "c4".into() };
    assert_eq!(
        apply(&mut project, to(of("t1", "V1"))),
        Err(refused.clone())
    );
    let media = json!({ "kind": "media", "media": "m1", "in": at(0) });
    assert_eq!(apply(&mut project, to(media)), Err(refused));
    assert_eq!(project, before);
}

#[test]
fn such_a_clip_begins_in_ticks_of_the_frames_of_the_other_timeline_in_1024_parts() {
    let mut project = project();
    let before = project.clone();
    // In ticks of a second in 15360, a frame of 25 a second is 614.4 ticks: refused.
    let mut seconds = nested("c4", "t2", "V2");
    *seconds.source_in_mut().unwrap() = at(0);
    assert_eq!(
        apply(&mut project, insert("t1", "V1", seconds)),
        Err(OpError::Scale {
            scale: 15360,
            media_scale: 25600
        })
    );
    assert_eq!(project, before);
    // In 25600 a second, a frame is 1024 ticks, and a place between two frames is a tick.
    let mut between = nested("c4", "t2", "V2");
    *between.source_in_mut().unwrap() = place(10 * 1024 + 512);
    apply(&mut project, insert("t1", "V1", between)).unwrap();
}

/// Set the rate of timeline `t2` to `rate`, and nothing else.
fn set_rate(rate: Rate) -> Op {
    Op::SetTimeline {
        id: "t2".into(),
        name: None,
        rate: Some(rate),
        width: None,
        height: None,
        sample_rate: None,
        start_timecode: None,
        multicam: None,
    }
}

#[test]
fn a_change_of_the_rate_of_a_timeline_keeps_the_clips_cut_from_it_at_its_frames_and_back() {
    let mut project = with_nested();
    // `c4` begins half way into frame 10 of `t2`, and has a marker over its frames 20 to 23.
    let clip = &mut project.timelines[0].tracks[0].clips[1];
    *clip.source_in_mut().unwrap() = place(10 * 1024 + 512);
    clip.markers.push(Marker {
        length: 4 * 1024,
        ..Marker::at("k1", 20 * 1024)
    });
    project.validate().unwrap();
    let before = project.clone();
    let back = apply(
        &mut project,
        set_rate(Rate {
            num: 30000,
            den: 1001,
        }),
    )
    .unwrap();
    // At 30000/1001 the scale is 30000 * 1024 a second, and a frame lasts 1001 * 1024 ticks
    // of it: the clip begins as far into frame 10, and the marker is over the same frames.
    let frame = 1001 * 1024;
    let clip = &project.timelines[0].tracks[0].clips[1];
    assert_eq!(
        clip.source_in(),
        Some(Time {
            ticks: 10 * frame + 512 * 1001,
            scale: 30000 * 1024
        })
    );
    assert_eq!(
        (clip.markers[0].at, clip.markers[0].length),
        (20 * frame, 4 * frame)
    );
    project.validate().unwrap();
    // Changed back, they are where they were, to the tick.
    apply(&mut project, back).unwrap();
    assert_eq!(project, before);
}
