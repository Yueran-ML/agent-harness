//! A timeline that is a multicam clip (`columbina_model::multicam`): how it is written and
//! read, what its table of angles may name, and what is refused of it.

use columbina_model::{
    apply, expand, Angle, Bin, Clip, Edit, EditError, Invalid, Material, Multicam, Op, OpError,
    Project, Rate, SyncBy, Time, Timeline, Track, TrackKind,
};

/// A place `ticks` into a source, in the ticks of the sample.
const fn at(ticks: i64) -> Time {
    Time {
        ticks,
        scale: 15360,
    }
}

/// An angle `name` of the tracks `video` and `audio`.
fn angle(name: &str, video: Option<&str>, audio: Option<&str>) -> Angle {
    Angle {
        name: name.into(),
        video: video.map(Into::into),
        audio: audio.map(Into::into),
    }
}

/// A multicam clip `t2` of two angles, `Wide` on `V1` and `A1`, and `Close` on `V2` alone,
/// each track holding a clip of the sample's media, kept in bin `b9`.
fn container() -> Timeline {
    let mut timeline = Timeline::new("t2", "Multicam 1", Rate { num: 25, den: 1 });
    timeline.tracks = vec![
        Track::new("V1", TrackKind::Video).with_clips(vec![Clip::of_media(
            "c3",
            "m1",
            at(0),
            0,
            100,
        )]),
        Track::new("V2", TrackKind::Video).with_clips(vec![Clip::of_media(
            "c4",
            "m1",
            at(0),
            10,
            90,
        )]),
        Track::new("A1", TrackKind::Audio).with_clips(vec![Clip::of_media(
            "c5",
            "m1",
            at(0),
            0,
            100,
        )]),
    ];
    timeline.multicam = Some(Multicam {
        angles: vec![
            angle("Wide", Some("V1"), Some("A1")),
            angle("Close", Some("V2"), None),
        ],
        sync: SyncBy::Timecode,
        bin: Some("b9".into()),
    });
    timeline
}

/// The sample with bin `b9` and the multicam clip of [`container`] in it.
fn project() -> Project {
    let mut project = Project::sample();
    project.bins.push(Bin {
        id: "b9".into(),
        name: "Shoot".into(),
        parent: None,
    });
    project.next_id = 20;
    let add = Op::AddTimeline {
        timeline: container(),
        index: None,
    };
    apply(&mut project, add).unwrap();
    project
}

/// What is wrong with `project` once `change` was made in a copy of it, as it is read.
fn invalid(project: &Project, change: impl FnOnce(&mut Project)) -> Invalid {
    let mut changed = project.clone();
    change(&mut changed);
    changed.validate().unwrap_err()
}

#[test]
fn a_multicam_clip_is_written_with_its_angles_its_sync_and_its_bin_and_read_back_the_same() {
    let project = project();
    let value = serde_json::to_value(&project).unwrap();
    assert_eq!(
        value["timelines"][1]["multicam"],
        serde_json::json!({
            "angles": [
                {"name": "Wide", "video": "V1", "audio": "A1"},
                {"name": "Close", "video": "V2"},
            ],
            "sync": "timecode",
            "bin": "b9",
        })
    );
    let text = serde_json::to_string(&project).unwrap();
    let back: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(back, project);
}

#[test]
fn a_project_without_a_multicam_clip_is_written_as_it_was_before_there_were_any() {
    let sample = Project::sample();
    let text = serde_json::to_string(&sample).unwrap();
    assert_eq!(text.matches("multicam").count(), 0);
    let back: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(serde_json::to_string(&back).unwrap(), text);
}

#[test]
fn a_multicam_clip_with_a_field_too_many_or_a_sync_not_known_is_not_read() {
    let project = project();
    let mut value = serde_json::to_value(&project).unwrap();
    value["timelines"][1]["multicam"]["switch"] = serde_json::json!(true);
    assert!(serde_json::from_value::<Project>(value).is_err());
    let mut value = serde_json::to_value(&project).unwrap();
    value["timelines"][1]["multicam"]["sync"] = serde_json::json!("marker");
    assert!(serde_json::from_value::<Project>(value).is_err());
}

#[test]
fn the_table_of_angles_names_tracks_of_the_timeline_of_their_kinds_each_once() {
    let project = project();
    let table = |angles: Vec<Angle>| {
        move |project: &mut Project| {
            if let Some(multicam) = &mut project.timelines[1].multicam {
                multicam.angles = angles;
            }
        }
    };
    let cases = [
        (
            vec![angle("Wide", Some("V9"), None)],
            OpError::Missing {
                what: "track",
                id: "V9".into(),
            },
        ),
        (
            vec![angle("Wide", Some("A1"), None)],
            OpError::WrongKind {
                track: "A1".into(),
                kind: TrackKind::Audio,
            },
        ),
        (
            vec![
                angle("Wide", Some("V1"), None),
                angle("Again", Some("V1"), None),
            ],
            OpError::Taken {
                what: "track",
                id: "V1".into(),
            },
        ),
        (
            vec![angle("Wide", None, None)],
            OpError::OutOfRange { what: "angle" },
        ),
        (
            vec![angle("", Some("V1"), None)],
            OpError::OutOfRange { what: "angle_name" },
        ),
        (vec![], OpError::OutOfRange { what: "angles" }),
    ];
    for (angles, error) in cases {
        let wrong = invalid(&project, table(angles));
        assert_eq!(
            wrong,
            Invalid {
                what: "timeline",
                id: "t2".into(),
                error,
            }
        );
    }
    let gone = invalid(&project, |project| {
        project.bins.retain(|bin| bin.id != "b9");
    });
    assert_eq!(
        gone.error,
        OpError::Missing {
            what: "bin",
            id: "b9".into()
        }
    );
}

#[test]
fn a_multicam_clip_holds_no_clip_of_another_timeline_and_one_is_cut_from_no_plain_timeline() {
    let project = project();
    // Into the multicam clip: a clip of its own angle, which would be a second level.
    let mut changed = project.clone();
    let inner = Clip::of_nested("c9", "t2", "V1", at(0), 200, 10);
    let into = Op::InsertClip {
        timeline: "t2".into(),
        track: "V2".into(),
        clip: inner,
    };
    assert_eq!(
        apply(&mut changed, into),
        Err(OpError::OneLevel {
            clip: "c9".into(),
            timeline: "t2".into()
        })
    );
    // From a timeline that is not a multicam clip.
    let plain = Clip::of_nested("c9", "t1", "V1", at(0), 200, 10);
    let onto = Op::InsertClip {
        timeline: "t2".into(),
        track: "V2".into(),
        clip: plain,
    };
    assert_eq!(
        apply(&mut changed, onto),
        Err(OpError::OneLevel {
            clip: "c9".into(),
            timeline: "t1".into()
        })
    );
    assert_eq!(changed, project);
    // A multicam clip that is added with such a clip in it is refused as a whole.
    let mut holding = container();
    holding.id = "t3".into();
    holding.multicam.as_mut().unwrap().bin = None;
    for track in &mut holding.tracks {
        for clip in &mut track.clips {
            clip.id = String::new();
        }
    }
    holding.tracks[1]
        .clips
        .push(Clip::of_nested("", "t2", "V1", at(0), 200, 10));
    let mut added = project.clone();
    let refused = apply(
        &mut added,
        Op::AddTimeline {
            timeline: holding,
            index: None,
        },
    );
    assert!(
        matches!(refused, Err(OpError::OneLevel { .. })),
        "{refused:?}"
    );
}

#[test]
fn the_track_of_an_angle_and_the_bin_of_a_multicam_clip_stay_while_it_names_them() {
    let mut project = project();
    let before = project.clone();
    let track = Op::RemoveTrack {
        timeline: "t2".into(),
        id: "V2".into(),
    };
    assert_eq!(
        apply(&mut project, track.clone()),
        Err(OpError::InUse {
            what: "track",
            id: "V2".into(),
            by: "t2".into()
        })
    );
    assert_eq!(
        apply(&mut project, Op::RemoveBin { id: "b9".into() }),
        Err(OpError::NotEmpty {
            bin: "b9".into(),
            holds: "t2".into()
        })
    );
    assert_eq!(project, before);
    // The angle is taken out of the table, then its track goes; each is undone.
    let mut multicam = project.timelines[1].multicam.clone().unwrap();
    multicam.angles.pop();
    let set = Op::SetTimeline {
        id: "t2".into(),
        name: None,
        rate: None,
        width: None,
        height: None,
        sample_rate: None,
        start_timecode: None,
        multicam: Some(multicam),
    };
    let back = apply(&mut project, set).unwrap();
    let again = apply(&mut project, track).unwrap();
    apply(&mut project, again).unwrap();
    apply(&mut project, back).unwrap();
    assert_eq!(project, before);
}

#[test]
fn a_timeline_that_is_not_a_multicam_clip_is_not_made_one_by_its_settings() {
    let mut project = project();
    let before = project.clone();
    let made = Op::SetTimeline {
        id: "t1".into(),
        name: None,
        rate: None,
        width: None,
        height: None,
        sample_rate: None,
        start_timecode: None,
        multicam: Some(Multicam {
            angles: vec![angle("Wide", Some("V1"), None)],
            sync: SyncBy::Timecode,
            bin: None,
        }),
    };
    assert_eq!(
        apply(&mut project, made),
        Err(OpError::OutOfRange { what: "multicam" })
    );
    assert_eq!(project, before);
}

/// An insert at the first frame of `t1` of the multicam clip `t2` of [`project`], of angle
/// `angle`.
fn insert_of(timeline: &str, angle: Option<usize>) -> Edit {
    Edit::Insert {
        timeline: "t1".into(),
        source: Material::Nested {
            timeline: timeline.into(),
            angle,
            audio_angle: None,
            from: None,
            to: None,
            length: None,
        },
        at: 0,
        video_track: None,
        audio_track: None,
    }
}

/// What is said of a clip that is cut from a track of another timeline: the track, where it
/// begins there, how long it lasts and its link.
type Cut = (String, Option<Time>, i64, Option<String>);

/// The clips of timeline `t1` that are cut from a track of another timeline.
fn cut_from_tracks(project: &Project) -> Vec<Cut> {
    let clips = project.timelines[0].tracks.iter().flat_map(|t| &t.clips);
    clips
        .filter_map(|clip| {
            let (_, track) = clip.nested()?;
            Some((
                track.clone(),
                clip.source_in(),
                clip.length,
                clip.link.clone(),
            ))
        })
        .collect()
}

#[test]
fn a_multicam_clip_is_put_on_a_timeline_as_media_is_its_picture_and_its_sound_from_one_angle() {
    let mut project = project();
    let before = project.clone();
    let done = expand(&mut project, insert_of("t2", None)).unwrap();
    let made = cut_from_tracks(&project);
    // The first angle, `Wide`: its picture from `V1`, its sound from `A1`, linked, for all of
    // the 100 frames of the multicam clip, from its first, in ticks of 25 a second.
    let begins = Some(Time {
        ticks: 0,
        scale: 25,
    });
    let tracks: Vec<(&str, Option<Time>, i64)> = made
        .iter()
        .map(|(track, begins, length, _)| (track.as_str(), *begins, *length))
        .collect();
    assert_eq!(tracks, [("V1", begins, 100), ("A1", begins, 100)]);
    assert_eq!(made[0].3, made[1].3);
    assert_ne!(made[0].3, None);
    for op in done.inverse.into_iter().rev() {
        apply(&mut project, op).unwrap();
    }
    assert_eq!(project, before);
    // The second angle, `Close`, has picture alone.
    expand(&mut project, insert_of("t2", Some(1))).unwrap();
    let made = cut_from_tracks(&project);
    let tracks: Vec<&str> = made.iter().map(|(track, ..)| track.as_str()).collect();
    assert_eq!(tracks, ["V2"]);
}

#[test]
fn an_angle_that_is_not_there_and_a_timeline_that_is_not_a_multicam_clip_are_not_put() {
    let mut project = project();
    let before = project.clone();
    assert_eq!(
        expand(&mut project, insert_of("t2", Some(5))),
        Err(EditError::Op(OpError::OutOfRange { what: "angle" }))
    );
    assert_eq!(
        expand(&mut project, insert_of("t1", None)),
        Err(EditError::Op(OpError::OneLevel {
            clip: String::new(),
            timeline: "t1".into()
        }))
    );
    assert_eq!(project, before);
}
