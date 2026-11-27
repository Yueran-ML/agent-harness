//! What a clip that is cut from a track of another timeline (`Source::Nested`) shows: the
//! layers of that track at the frame of that timeline that its frame shows, put together on a
//! picture of that timeline's size (`resolve::Nested`), with the clip's own properties on top.

use columbina_model::resolve::{video_at, video_of_track_at, Content, Indexed, Layer, Nested};
use columbina_model::shared::shared;
use columbina_model::{
    apply, Alignment, Angle, Clip, CrossfadeLevel, Multicam, Op, Project, Rate, Source, SyncBy,
    Time, Timeline, Track, TrackKind, Transition, TransitionKind,
};

/// A place `ticks` into the media of the sample, in the ticks of its scale.
const fn at(ticks: i64) -> Time {
    Time {
        ticks,
        scale: 15360,
    }
}

/// The place of frame `frame` of a timeline of 25 frames a second, as a clip cut from a track
/// of it begins at: 1024 ticks a frame.
const fn frame(frame: i64) -> Time {
    Time {
        ticks: frame * 1024,
        scale: 25600,
    }
}

/// The sample, whose timeline `t1` has `V1`, with another timeline, `t2`, of 25 frames a
/// second and 1280 by 720, whose track `V2` holds `c3`, the sample's media from its start over
/// frames 0 to 99, and whose track `V3` holds `c5`, the same media from its second 1, over the
/// same frames; and, on `V1` of `t1` at frame 100 for 50 frames, `c4`, cut from `V2` of `t2`
/// from its frame `first`.
fn project(first: i64) -> Project {
    let mut project = Project::sample();
    let mut other = Timeline::new("t2", "Angles", Rate { num: 25, den: 1 });
    other.width = 1280;
    other.height = 720;
    other.tracks = shared(vec![
        Track::new("V2", TrackKind::Video).with_clips(vec![Clip::of_media(
            "c3",
            "m1",
            at(0),
            0,
            100,
        )]),
        Track::new("V3", TrackKind::Video).with_clips(vec![Clip::of_media(
            "c5",
            "m1",
            at(15360),
            0,
            100,
        )]),
    ]);
    // A multicam clip, whose angles are its tracks: a clip is cut from no other timeline.
    other.multicam = Some(Multicam {
        angles: other
            .tracks
            .iter()
            .enumerate()
            .map(|(at, track)| Angle {
                name: format!("Angle {}", at + 1),
                video: (track.kind == TrackKind::Video).then(|| track.id.clone()),
                audio: (track.kind == TrackKind::Audio).then(|| track.id.clone()),
            })
            .collect(),
        sync: SyncBy::Timecode,
        bin: None,
    });
    project.timelines.push(other.into());
    project.next_id = 20;
    let nested = Clip::of_nested("c4", "t2", "V2", frame(first), 100, 50);
    let insert = Op::InsertClip {
        timeline: "t1".into(),
        track: "V1".into(),
        clip: nested,
    };
    apply(&mut project, insert).unwrap();
    project
}

/// The picture that `c4` shows at frame `at` of `t1`, which must be one.
fn shown(project: &Project, at: i64) -> Nested {
    let layers = video_at(&project.timelines[0], project, at);
    let layer = layers
        .iter()
        .find(|layer| layer.clip == "c4")
        .unwrap_or_else(|| panic!("c4 is not seen at {at}"));
    match &layer.content {
        Content::Nested(nested) => (**nested).clone(),
        other => panic!("c4 shows {other:?} at {at}"),
    }
}

/// What track `track` of `t2` shows at its frame `at`, as that timeline itself shows it.
fn inside(project: &Project, track: usize, at: i64) -> Vec<Layer> {
    let other = &project.timelines[1];
    video_of_track_at(other, project, &other.tracks[track], at)
}

#[test]
fn a_clip_of_a_track_of_another_timeline_shows_what_that_track_shows_at_the_frame_it_maps_to() {
    let project = project(0);
    // Frame 120 of `t1` is frame 20 of `c4`, and so frame 20 of `t2`.
    let picture = shown(&project, 120);
    assert_eq!(
        (picture.timeline.as_str(), picture.track.as_str()),
        ("t2", "V2")
    );
    assert_eq!((picture.frame, picture.size), (20, (1280, 720)));
    assert_eq!(picture.layers, inside(&project, 0, 20));
    // The layer inside is of the clip of `t2`, by its own id, at the place of its media that
    // frame 20 of `t2` shows: 20 frames of 25 a second, in ticks of 15360.
    assert_eq!(picture.layers.len(), 1);
    assert_eq!(picture.layers[0].clip, "c3");
    assert_eq!(
        picture.layers[0].content,
        Content::Media {
            media: "m1".into(),
            tick: 20 * 15360 / 25
        }
    );
}

#[test]
fn where_such_a_clip_begins_in_the_other_timeline_and_where_it_lies_move_what_it_shows() {
    // Begun at frame 10 of `t2`, frame 120 of `t1` shows its frame 30.
    let later = project(10);
    assert_eq!(shown(&later, 120).frame, 30);
    assert_eq!(shown(&later, 120).layers, inside(&later, 0, 30));
    // Put 10 frames later on `t1`, the same frame of it shows frame 10 of `t2`.
    let mut moved = project(0);
    let move_clip = Op::MoveClip {
        timeline: "t1".into(),
        id: "c4".into(),
        track: "V1".into(),
        start: 110,
    };
    apply(&mut moved, move_clip).unwrap();
    assert_eq!(shown(&moved, 120).frame, 10);
    assert_eq!(shown(&moved, 120).layers, inside(&moved, 0, 10));
}

#[test]
fn another_angle_given_to_such_a_clip_shows_the_other_track_at_the_same_frame() {
    let mut project = project(0);
    let to = Source::Nested {
        timeline: "t2".into(),
        track: "V3".into(),
        source_in: frame(0),
    };
    let set: Op = serde_json::from_value(serde_json::json!({
        "op": "set_clip", "timeline": "t1", "id": "c4", "source": to,
    }))
    .unwrap();
    apply(&mut project, set).unwrap();
    let picture = shown(&project, 120);
    assert_eq!((picture.track.as_str(), picture.frame), ("V3", 20));
    assert_eq!(picture.layers[0].clip, "c5");
    // `c5` begins a second into the media: frame 20 of it is 45 frames into the media.
    assert_eq!(
        picture.layers[0].content,
        Content::Media {
            media: "m1".into(),
            tick: 15360 + 20 * 15360 / 25
        }
    );
}

#[test]
fn the_properties_of_the_clips_inside_arrive_inside_and_those_of_the_clip_itself_outside() {
    let mut project = project(0);
    // `c3` fades in over its first 10 frames, `c4` over its first 4.
    project.timelines[1].tracks[0].clips[0].fade_in = 10;
    project.timelines[0].tracks[0].clips[1].fade_in = 4;
    // Frame 102 of `t1` is frame 2 of `c4`, and frame 2 of `t2`.
    let layers = video_at(&project.timelines[0], &project, 102);
    let outer = layers.iter().find(|layer| layer.clip == "c4").unwrap();
    assert!((outer.opacity - 0.5).abs() < 1e-6, "{}", outer.opacity);
    let Content::Nested(picture) = &outer.content else {
        panic!("{:?}", outer.content);
    };
    assert_eq!(picture.layers[0].clip, "c3");
    assert!(
        (picture.layers[0].opacity - 0.2).abs() < 1e-6,
        "{}",
        picture.layers[0].opacity
    );
}

#[test]
fn a_transition_inside_the_other_timeline_is_shown_inside_the_picture() {
    let mut project = project(0);
    // `V2` of `t2` holds `c3` over frames 0 to 49 and `c6` over 50 to 99, with a dissolve of
    // 10 frames about the cut.
    let track = &mut project.timelines[1].tracks[0];
    track.clips[0].length = 50;
    track
        .clips
        .push(Clip::of_media("c6", "m1", at(15360 * 4), 50, 50).into());
    track.transitions.push(Transition {
        id: "x7".into(),
        kind: TransitionKind::Dissolve,
        left: "c3".into(),
        right: "c6".into(),
        length: 10,
        align: Alignment::Center,
        fade_in_level_db: CrossfadeLevel::Zero,
        fade_out_level_db: CrossfadeLevel::Zero,
        smooth: None,
    });
    project.validate().unwrap();
    // Frame 150 of `t1` is past `c4`; frame 148 is frame 48 of `t2`, in the dissolve.
    let picture = shown(&project, 148);
    let clips: Vec<&str> = picture
        .layers
        .iter()
        .map(|layer| layer.clip.as_str())
        .collect();
    assert_eq!(clips, ["c3", "c6"]);
    assert_eq!(picture.layers, inside(&project, 0, 48));
}

#[test]
fn such_a_clip_over_a_frame_where_the_track_holds_nothing_shows_a_black_picture_of_no_layer() {
    let mut project = project(0);
    project.timelines[1].tracks[0].clips[0].length = 10;
    let picture = shown(&project, 120);
    assert_eq!(picture.frame, 20);
    assert_eq!(picture.layers, [] as [Layer; 0]);
    // And so where the track is off.
    project.timelines[1].tracks[0].clips[0].length = 100;
    project.timelines[1].tracks[0].enabled = false;
    assert_eq!(shown(&project, 120).layers, [] as [Layer; 0]);
}

/// A project of `count` timelines past the sample's, `n1` to `n{count}`, of 25 frames a
/// second, where `V1` of `t1` holds `c1` cut from track `W1` of `n1`, and `W{k}` of `n{k}`
/// holds `d{k}`, cut from `W{k+1}` of `n{k+1}`; the last holds the sample's media.
fn chain(count: usize) -> Project {
    let mut project = Project::sample();
    for k in 1..=count {
        let mut timeline = Timeline::new(
            format!("n{k}"),
            format!("Nest {k}"),
            Rate { num: 25, den: 1 },
        );
        let held = if k == count {
            Clip::of_media(format!("d{k}"), "m1", at(0), 0, 100)
        } else {
            Clip::of_nested(
                format!("d{k}"),
                format!("n{}", k + 1),
                format!("W{}", k + 1),
                frame(0),
                0,
                100,
            )
        };
        timeline.tracks = vec![Track::new(format!("W{k}"), TrackKind::Video)
            .with_clips(vec![held])
            .into()];
        project.timelines.push(timeline.into());
    }
    *project.timelines[0].tracks[0].clips[0] = Clip::of_nested("c1", "n1", "W1", frame(0), 0, 100);
    project
}

/// How many pictures of other timelines lie one in another at frame 0 of `t1` of `project`,
/// and whether the deepest has a layer of media.
fn depth_of(project: &Project) -> (usize, bool) {
    let mut layers = video_at(&project.timelines[0], project, 0);
    let mut depth = 0;
    loop {
        let Some(layer) = layers.first() else {
            return (depth, false);
        };
        match &layer.content {
            Content::Nested(picture) => {
                let next = picture.layers.clone();
                depth += 1;
                layers = next;
            }
            Content::Media { .. } => return (depth, true),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_clip_is_followed_into_other_timelines_no_deeper_than_the_bound_and_shows_black_below() {
    let deepest = usize::from(columbina_model::footage::DEEPEST);
    // As deep as the bound: the media at the bottom is shown.
    assert_eq!(depth_of(&chain(deepest)), (deepest, true));
    // One deeper: the deepest picture that is followed is black, of no layer.
    assert_eq!(depth_of(&chain(deepest + 1)), (deepest + 1, false));
    assert_eq!(depth_of(&chain(deepest + 3)), (deepest + 1, false));
}

#[test]
fn the_index_of_a_timeline_shows_such_a_clip_as_the_timeline_itself_does() {
    let mut project = project(10);
    project.timelines[1].tracks[0].clips[0].fade_in = 10;
    let timeline = &project.timelines[0];
    let indexed = Indexed::of(timeline);
    for at in [0, 99, 100, 101, 120, 149, 150] {
        assert_eq!(
            indexed.video_at(&project, at),
            video_at(timeline, &project, at),
            "at {at}"
        );
        for (place, track) in timeline.tracks.iter().enumerate() {
            assert_eq!(
                indexed.video_of_track_at(&project, place, at),
                video_of_track_at(timeline, &project, track, at),
                "{} at {at}",
                track.id
            );
        }
    }
    let chained = chain(usize::from(columbina_model::footage::DEEPEST) + 1);
    let timeline = &chained.timelines[0];
    assert_eq!(
        Indexed::of(timeline).video_at(&chained, 0),
        video_at(timeline, &chained, 0)
    );
}
