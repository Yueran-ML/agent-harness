//! The keys of the render cache: the same from one run to the next, changed by everything that
//! decides a pixel, and by nothing else.
//!
//! Selecting is not here: what is selected is not in the project at all, so it cannot be in a
//! key that is made of the project.

use columbina_cache::key::Memo;
use columbina_cache::{
    key_of_value, Beside, Engine, Key, Keys, Outside, CACHE_VERSION, CLIP_AFTER_SOURCE, CLIP_NEVER,
    GROUP_NEVER, MEDIA_NEVER, TRANSITION_NEVER,
};
use columbina_model::grade::Group;
use columbina_model::project::{Clip, Project, Timeline, Track, TrackKind, Transition};
use columbina_model::shared::shared;
use columbina_model::super_scale::in_force_all;
use columbina_model::{Rate, Science, Shared, Time};
use serde_json::{json, Map, Value};

/// A frame of the sample's clip `c1`, which lies over the frames 0 to 99 of its timeline.
const FRAME: i64 = 10;

fn keys_with(project: &Project, engine: Engine, outside: &Outside) -> Keys {
    Keys::of(project, &project.timelines[0], engine, outside)
}

fn keys(project: &Project) -> Keys {
    keys_with(project, Engine::of_this_build(false), &Outside::default())
}

/// The key of the source side of `c1` at [`FRAME`], and the key of the span there.
fn pair(project: &Project) -> (Key, Key) {
    let keys = keys(project);
    (
        keys.clip_frame("c1", FRAME).unwrap(),
        keys.span_frame(FRAME),
    )
}

fn c1(project: &mut Project) -> &mut Clip {
    &mut project.timelines[0].tracks[0].clips[0]
}

/// `clip` with the field at `pointer` of what is written of it set to `to`; a field that is
/// not written (it is left out where it has nothing to say) is added.
fn set(clip: &mut Clip, pointer: &str, to: Value) {
    let mut written = serde_json::to_value(&*clip).unwrap();
    if let Some(at) = written.pointer_mut(pointer) {
        *at = to;
    } else {
        let name = pointer.trim_start_matches('/').to_owned();
        written.as_object_mut().unwrap().insert(name, to);
    }
    *clip = serde_json::from_value(written).unwrap();
}

#[test]
fn the_key_of_a_value_is_the_one_that_was_worked_out_by_hand() {
    // Worked out apart from this code (Python's hashlib over the canonical form that `key`
    // tells of): were it to change, every cache that there is would be lost without a word.
    let value = json!({ "b": [1, 2.5, "x", null, true], "a": -3 });

    let key = key_of_value("columbina.cache.test", &value);

    assert_eq!(key.hex(), "c3770c957d32178e46351397c4525ea2");
}

#[test]
fn a_key_is_the_same_whatever_order_the_names_of_an_object_were_written_in() {
    let mut one = Map::new();
    one.insert("x".to_owned(), json!(1));
    one.insert("opacity".to_owned(), json!(0.5));
    let mut other = Map::new();
    other.insert("opacity".to_owned(), json!(0.5));
    other.insert("x".to_owned(), json!(1));

    assert_eq!(
        key_of_value("d", &Value::Object(one)),
        key_of_value("d", &Value::Object(other))
    );
}

#[test]
fn two_values_that_are_written_alike_and_are_not_the_same_have_two_keys() {
    let table = [
        (json!(1), json!(1.0)),
        (json!("1"), json!(1)),
        (json!([1, 2]), json!([[1], 2])),
        (json!({ "a": null }), json!({})),
        (json!(["ab", "c"]), json!(["a", "bc"])),
        (json!(false), json!(null)),
    ];
    for (one, other) in table {
        assert_ne!(
            key_of_value("d", &one),
            key_of_value("d", &other),
            "{one} and {other}"
        );
    }
    assert_ne!(key_of_value("d", &json!(1)), key_of_value("e", &json!(1)));
}

#[test]
fn a_key_is_read_back_from_its_hexadecimal_and_from_no_other_text() {
    let key = key_of_value("d", &json!(7));

    assert_eq!(Key::from_hex(&key.hex()), Some(key));
    assert_eq!(key.hex().len(), 32);
    assert_eq!(Key::from_hex(&"g".repeat(32)), None);
    assert_eq!(Key::from_hex("ABCDEF0123456789ABCDEF0123456789"), None);
    assert_eq!(Key::from_hex("abc"), None);
    assert_eq!(format!("{key}"), key.hex());
}

#[test]
fn the_keys_of_a_project_are_the_same_made_twice_and_of_the_project_read_back_from_its_text() {
    let project = Project::sample();
    let text = serde_json::to_string_pretty(&project).unwrap();
    let read: Project = serde_json::from_str(&text).unwrap();

    assert_eq!(pair(&project), pair(&Project::sample()));
    assert_eq!(pair(&project), pair(&read));
}

#[test]
fn each_frame_of_a_clip_and_of_a_span_has_a_key_of_its_own() {
    let keys = keys(&Project::sample());

    assert_ne!(keys.clip_frame("c1", 10), keys.clip_frame("c1", 11));
    assert_ne!(keys.span_frame(10), keys.span_frame(11));
    assert_ne!(keys.clip_frame("c1", 10), Some(keys.span_frame(10)));
    assert_eq!(keys.clip_frame("c1", 100), None, "past its last frame");
    assert_eq!(keys.clip_frame("c1", -1), None);
    assert_eq!(keys.clip_frame("c2", 10), None, "a clip of sound");
    assert_eq!(keys.frames_of_clip("c1"), Some((0, 100)));
    assert_eq!(keys.clips().collect::<Vec<_>>(), ["c1"]);
}

#[test]
fn each_setting_of_a_clip_that_decides_pixels_changes_the_key_of_the_span_and_those_before_its_grade_the_key_of_its_source_side_too(
) {
    // What is set, to what, and whether the picture of the source side changes with it (else
    // only the layer on the picture of the timeline).
    let table = [
        ("/length", json!(90), true),
        ("/source/in/ticks", json!(15360), true),
        ("/source/media", json!("m2"), true),
        ("/speed", json!({ "num": 2, "den": 1 }), true),
        ("/reverse", json!(true), true),
        ("/retime_process", json!("frame_blend"), true),
        ("/transform/x", json!(0.25), false),
        ("/transform/y", json!(-0.25), false),
        ("/transform/scale", json!(0.5), false),
        ("/transform/rotation", json!(30.0), false),
        ("/transform/opacity", json!(0.5), false),
        ("/crop/left", json!(0.1), false),
        ("/crop/softness", json!(0.2), false),
        ("/composite", json!("add"), false),
        ("/fade_in", json!(5), false),
        ("/fade_out", json!(5), false),
    ];
    let (source, span) = pair(&Project::sample());
    for (pointer, to, source_changes) in table {
        let mut project = Project::sample();
        set(c1(&mut project), pointer, to);

        let (source_now, span_now) = pair(&project);

        assert_ne!(span_now, span, "{pointer}");
        assert_eq!(source_now != source, source_changes, "{pointer}");
    }
}

#[test]
fn the_grade_of_a_clip_and_its_group_change_the_key_of_the_span_and_not_that_of_its_source_side() {
    let (source, span) = pair(&Project::sample());

    let mut graded = Project::sample();
    c1(&mut graded).grade.links.clear();
    assert_eq!(pair(&graded).0, source);
    assert_ne!(pair(&graded).1, span);

    let mut grouped = Project::sample();
    grouped.groups.push(Group::new("k1", "Day"));
    c1(&mut grouped).group = Some("k1".into());
    let in_group = pair(&grouped);
    assert_eq!(in_group.0, source);
    assert_ne!(in_group.1, span);

    // The name of the group decides nothing; its grades do.
    grouped.groups[0].name = "Night".into();
    assert_eq!(pair(&grouped), in_group);
    grouped.groups[0].pre.links.clear();
    assert_eq!(pair(&grouped).0, source);
    assert_ne!(pair(&grouped).1, in_group.1);
}

#[test]
fn what_decides_no_pixel_of_a_clip_leaves_its_keys_as_they_were() {
    let table = [
        ("/name", json!("Interview")),
        ("/link", json!("c9")),
        ("/gain_db", json!(-6.0)),
        ("/pan", json!(0.5)),
        ("/pitch_correction", json!(true)),
        // The marks of the render cache say whether it is cached, not what it is, of a clip
        // that is not drawn through an intermediate picture of its source (RC16, `held.rs`).
        (
            "/cache",
            json!({"fusion_output": "on", "color_output": true}),
        ),
    ];
    let before = pair(&Project::sample());
    for (pointer, to) in table {
        let mut project = Project::sample();
        set(c1(&mut project), pointer, to);

        assert_eq!(pair(&project), before, "{pointer}");
    }

    // What a clip is known by is not in the key of the span either.
    // Nor are the settings of the cache of the project, where they draw no clip otherwise.
    let mut set_up = Project::sample();
    set_up.cache.mode = columbina_model::CacheMode::User;
    set_up.cache.format = columbina_model::CacheFormat::Lossy;
    assert_eq!(pair(&set_up), before);

    let mut renamed = Project::sample();
    c1(&mut renamed).id = "c7".into();
    let keys = keys(&renamed);
    assert_eq!(keys.span_frame(FRAME), before.1);
    assert_eq!(keys.clip_frame("c7", FRAME), Some(before.0));
}

#[test]
fn a_clip_that_is_moved_keeps_the_keys_of_its_frames_and_the_span_goes_with_it() {
    let before = keys(&Project::sample());
    let mut project = Project::sample();
    c1(&mut project).start = 40;

    let after = keys(&project);

    for k in [0, 1, 50, 99] {
        assert_eq!(
            after.clip_frame("c1", 40 + k),
            before.clip_frame("c1", k),
            "at {k}"
        );
        assert_eq!(after.span_frame(40 + k), before.span_frame(k), "at {k}");
    }
    // Where it was there is now nothing, which is not what was there.
    assert_ne!(after.span_frame(0), before.span_frame(0));
    assert_eq!(
        after.span_frame(0),
        after.span_frame(1),
        "nothing is nothing"
    );
}

#[test]
fn what_the_file_of_media_is_changes_the_keys_and_what_it_is_called_does_not() {
    type Edit = fn(&mut Project);
    let deciding: [(&str, Edit); 6] = [
        ("size", |p| p.media[0].identity.size += 1),
        ("modified", |p| p.media[0].identity.modified_us += 1),
        ("digest", |p| p.media[0].identity.digest = "1".repeat(64)),
        ("width", |p| {
            p.media[0].facts.video.as_mut().unwrap().width = 1280;
        }),
        ("rotation", |p| {
            p.media[0].facts.video.as_mut().unwrap().rotation = 90;
        }),
        ("mirror", |p| {
            p.media[0].facts.video.as_mut().unwrap().mirror = true;
        }),
    ];
    let leaving: [(&str, Edit); 6] = [
        ("slate", |p| p.media[0].slate.camera = Some("A".into())),
        ("name", |p| p.media[0].name = "b-roll.mp4".into()),
        ("path", |p| p.media[0].path = "D:/elsewhere/talk.mp4".into()),
        ("bin", |p| p.media[0].bin = Some("b1".into())),
        ("reel", |p| p.media[0].facts.reel = Some("A001".into())),
        ("sound", |p| p.media[0].facts.audio = None),
    ];
    let before = pair(&Project::sample());
    for (what, edit) in deciding {
        let mut project = Project::sample();
        edit(&mut project);
        let now = pair(&project);
        assert_ne!(now.0, before.0, "{what}");
        assert_ne!(now.1, before.1, "{what}");
    }
    for (what, edit) in leaving {
        let mut project = Project::sample();
        edit(&mut project);
        assert_eq!(pair(&project), before, "{what}");
    }
}

#[test]
fn the_size_the_rate_and_the_colours_of_a_timeline_change_every_key_and_what_is_drawn_after_the_span_changes_none(
) {
    type Edit = fn(&mut Project);
    let deciding: [(&str, Edit); 5] = [
        ("width", |p| p.timelines[0].width += 2),
        ("height", |p| p.timelines[0].height += 2),
        ("rate", |p| p.timelines[0].rate.num = 30),
        ("rate, below", |p| p.timelines[0].rate.den = 2),
        ("colour science", |p| p.color.science = Science::YrgbManaged),
    ];
    let leaving: [(&str, Edit); 5] = [
        ("name", |p| p.timelines[0].name = "Cut 2".into()),
        ("grade of the timeline", |p| {
            p.timelines[0].grade.links.clear();
        }),
        ("sample rate", |p| p.timelines[0].sample_rate = 44100),
        ("name of a track", |p| {
            p.timelines[0].tracks[0].name = "Main".into();
        }),
        ("lock of a track", |p| {
            p.timelines[0].tracks[0].locked = true;
        }),
    ];
    let before = pair(&Project::sample());
    for (what, edit) in deciding {
        let mut project = Project::sample();
        edit(&mut project);
        let now = pair(&project);
        assert_ne!(now.0, before.0, "{what}");
        assert_ne!(now.1, before.1, "{what}");
    }
    for (what, edit) in leaving {
        let mut project = Project::sample();
        edit(&mut project);
        assert_eq!(pair(&project), before, "{what}");
    }
}

#[test]
fn the_engine_and_what_is_outside_the_project_change_the_keys() {
    let project = Project::sample();
    let build = Engine::of_this_build(false);
    let of = |engine: Engine, outside: &Outside| {
        let keys = keys_with(&project, engine, outside);
        (
            keys.clip_frame("c1", FRAME).unwrap(),
            keys.span_frame(FRAME),
        )
    };
    let beside = |beside: Beside| {
        let mut outside = Outside::default();
        outside.clips.insert("c1".into(), beside);
        outside
    };
    let before = of(build, &Outside::default());
    let mut lut = Outside::default();
    lut.luts.insert("C:/luts/film.cube".into(), "ab".repeat(32));
    let table = [
        (
            "version",
            of(
                Engine {
                    version: CACHE_VERSION + 1,
                    software: false,
                },
                &Outside::default(),
            ),
        ),
        (
            "adapter",
            of(Engine::of_this_build(true), &Outside::default()),
        ),
        ("LUT file", of(build, &lut)),
        (
            "tier",
            of(
                build,
                &beside(Beside {
                    tier: 1,
                    ..Beside::default()
                }),
            ),
        ),
        (
            "RAW settings",
            of(
                build,
                &beside(Beside {
                    raw: Some(json!({ "iso": 800 })),
                    ..Beside::default()
                }),
            ),
        ),
        (
            "size drawn at",
            of(
                build,
                &beside(Beside {
                    drawn: Some((960, 540)),
                    ..Beside::default()
                }),
            ),
        ),
    ];
    for (what, now) in table {
        assert_ne!(now.0, before.0, "{what}");
        assert_ne!(now.1, before.1, "{what}");
    }
    // What is beside another clip is not beside this one.
    let mut other = Outside::default();
    other.clips.insert(
        "c2".into(),
        Beside {
            tier: 1,
            ..Beside::default()
        },
    );
    assert_eq!(of(build, &other), before);
}

#[test]
fn a_layer_above_changes_the_span_where_it_lies_and_nowhere_else_and_a_track_or_a_clip_that_is_off_is_not_there(
) {
    let before = keys(&Project::sample());
    let above = |edit: fn(&mut Track)| {
        let mut project = Project::sample();
        let source_in = Time {
            ticks: 0,
            scale: 15360,
        };
        let clip = Clip::of_media("c3", "m1", source_in, 20, 10);
        let mut track = Track::new("V2", TrackKind::Video).with_clips(vec![clip]);
        edit(&mut track);
        project.timelines[0].tracks.push(Shared::new(track));
        keys(&project)
    };

    let with = above(|_| {});
    assert_eq!(with.span_frame(10), before.span_frame(10));
    assert_eq!(with.span_frame(30), before.span_frame(30));
    assert_ne!(with.span_frame(25), before.span_frame(25));
    assert_eq!(with.clip_frame("c1", 25), before.clip_frame("c1", 25));

    let track_off = above(|track| track.enabled = false);
    assert_eq!(track_off.span_frame(25), before.span_frame(25));
    assert_eq!(track_off.clip("c3"), None);

    let clip_off = above(|track| track.clips[0].enabled = false);
    assert_eq!(clip_off.span_frame(25), before.span_frame(25));
    assert_eq!(clip_off.clip_frame("c3", 25), None);
}

#[test]
fn two_clips_of_the_same_source_and_settings_share_the_keys_of_their_frames() {
    let mut project = Project::sample();
    let source_in = Time {
        ticks: 0,
        scale: 15360,
    };
    let copy = Clip::of_media("c3", "m1", source_in, 200, 100);
    project.timelines[0].tracks[0].clips.push(Shared::new(copy));

    let keys = keys(&project);

    assert_eq!(keys.clip_frame("c3", 207), keys.clip_frame("c1", 7));
    assert_eq!(keys.span_frame(207), keys.span_frame(7));
}

/// The sample with a second clip, `c3`, after `c1` on its track (the frames 100 to 199), and a
/// transition of `kind` that lasts `length` frames about their cut.
fn with_transition(kind: &str, length: i64) -> Project {
    let mut project = Project::sample();
    let source_in = Time {
        ticks: 0,
        scale: 15360,
    };
    let transition: Transition = serde_json::from_value(json!({
        "id": "x1",
        "kind": kind,
        "left": "c1",
        "right": "c3",
        "length": length,
        "align": "center",
    }))
    .unwrap();
    let track = &mut project.timelines[0].tracks[0];
    track
        .clips
        .push(Shared::new(Clip::of_media("c3", "m1", source_in, 100, 100)));
    track.transitions.push(transition);
    project
}

#[test]
fn a_transition_changes_the_span_about_its_cut_and_nowhere_else_and_what_it_is_known_by_changes_nothing(
) {
    let mut cut = with_transition("dissolve", 10);
    cut.timelines[0].tracks[0].transitions.clear();
    let cut = keys(&cut);
    let dissolve = keys(&with_transition("dissolve", 10));

    for frame in [95, 100, 104] {
        assert_ne!(
            dissolve.span_frame(frame),
            cut.span_frame(frame),
            "at {frame}"
        );
    }
    for frame in [50, 150] {
        assert_eq!(
            dissolve.span_frame(frame),
            cut.span_frame(frame),
            "at {frame}"
        );
    }
    // The picture of the source side of each clip is what it was.
    assert_eq!(dissolve.clip_frame("c1", 95), cut.clip_frame("c1", 95));
    assert_eq!(dissolve.clip_frame("c3", 104), cut.clip_frame("c3", 104));

    let dip = keys(&with_transition("dip_black", 10));
    assert_ne!(dip.span_frame(100), dissolve.span_frame(100));
    let longer = keys(&with_transition("dissolve", 12));
    assert_ne!(longer.span_frame(100), dissolve.span_frame(100));

    let mut renamed = with_transition("dissolve", 10);
    renamed.timelines[0].tracks[0].transitions[0].id = "x9".into();
    assert_eq!(keys(&renamed).span_frame(100), dissolve.span_frame(100));
}

#[test]
fn every_field_that_is_named_as_deciding_no_pixel_is_a_field_that_is_written() {
    // A name in these lists that no field has any more takes nothing out of a key: the field
    // that was renamed is then in the keys again, which is safe and is not what was meant.
    let mut clip = Project::sample().timelines[0].tracks[0].clips[0].clone();
    clip.name = Some("Interview".into());
    clip.cache.color_output = true;
    set(&mut clip, "/ai", clip_ai_of_sound());
    let written = serde_json::to_value(&clip).unwrap();
    // Written only where it has something to say.
    let left_out = ["markers"];
    for name in CLIP_NEVER.iter().chain(CLIP_AFTER_SOURCE) {
        let pointer = format!("/{}", name.replace('.', "/"));
        assert!(
            written.pointer(&pointer).is_some() || left_out.contains(name),
            "{name} of a clip"
        );
    }

    let media = serde_json::to_value(&*with_media_ai(media_ai_of_no_pixel()).media[0]).unwrap();
    let left_out = [
        "slate",
        "read_by",
        "proxy",
        "audio_config",
        "facts.timecode",
        "facts.reel",
        "facts.time_reference",
    ];
    for path in MEDIA_NEVER {
        let pointer = format!("/{}", path.replace('.', "/"));
        assert!(
            media.pointer(&pointer).is_some() || left_out.contains(path),
            "{path} of media"
        );
    }

    let group = serde_json::to_value(Group::new("k1", "Day")).unwrap();
    for name in GROUP_NEVER {
        assert!(group.get(*name).is_some(), "{name} of a group");
    }

    let project = with_transition("dissolve", 10);
    let transition = serde_json::to_value(&project.timelines[0].tracks[0].transitions[0]).unwrap();
    for name in TRANSITION_NEVER {
        assert!(transition.get(*name).is_some(), "{name} of a transition");
    }
}

#[test]
fn a_field_of_a_clip_that_no_list_names_is_in_its_keys() {
    // What a field that the model gains tomorrow will do: nothing names it, so it is hashed.
    // The stabilizer and the speed points are such fields today.
    let before = pair(&Project::sample());
    let mut project = Project::sample();
    set(c1(&mut project), "/retime_process", json!("optical_flow"));

    let now = pair(&project);

    assert_ne!(now.0, before.0);
    assert_ne!(now.1, before.1);
}

/// A place `ticks` into the sample's media.
const fn at(ticks: i64) -> Time {
    Time {
        ticks,
        scale: 15360,
    }
}

/// A place `ticks` into a timeline of 25 frames a second, as a clip cut from a track of it
/// begins at: in ticks of its frames in 1024 parts, 25600 a second.
const fn frames(ticks: i64) -> Time {
    Time {
        ticks,
        scale: 25600,
    }
}

/// The sample with another timeline, `t2`, whose track `V2` holds the clips `c5`, over its
/// frames 0 to 49, and `c6`, over 50 to 99, and whose track `V3` holds the clip `c7`; and,
/// on a second track of picture of the sample's timeline, the clip `c4`, which is cut from
/// `V2` of `t2` and lies over the frames 0 to 49.
fn with_nested() -> Project {
    let mut project = Project::sample();
    let mut other = Timeline::new("t2", "Angles", Rate { num: 25, den: 1 });
    other.tracks = shared(vec![
        Track::new("V2", TrackKind::Video).with_clips(vec![
            Clip::of_media("c5", "m1", at(0), 0, 50),
            Clip::of_media("c6", "m1", at(0), 50, 50),
        ]),
        Track::new("V3", TrackKind::Video).with_clips(vec![Clip::of_media(
            "c7",
            "m1",
            at(15360),
            0,
            100,
        )]),
    ]);
    project.timelines.push(Shared::new(other));
    let nested = Clip::of_nested("c4", "t2", "V2", frames(0), 0, 50);
    let above = Track::new("V9", TrackKind::Video).with_clips(vec![nested]);
    project.timelines[0].tracks.push(Shared::new(above));
    project
}

/// The two digests of `c4` of [`with_nested`] once `edit` was made in it, the key of the
/// span at [`FRAME`], which `c4` lies over, and the key of the source side of `c1` there.
fn nested_after(edit: fn(&mut Project)) -> (Key, Key, Key, Key) {
    let mut project = with_nested();
    edit(&mut project);
    let keys = keys(&project);
    let digest = keys.clip("c4").unwrap();
    (
        digest.source(),
        digest.whole(),
        keys.span_frame(FRAME),
        keys.clip_frame("c1", FRAME).unwrap(),
    )
}

#[test]
fn an_edit_inside_the_other_timeline_changes_the_keys_of_the_clip_that_is_cut_from_it() {
    type Edit = fn(&mut Project);
    let before = nested_after(|_| {});
    assert_eq!(nested_after(|_| {}), before);
    // What is done to the track that the clip is cut from, each by what it is.
    let table: [(&str, Edit); 9] = [
        ("a clip of it is graded", |project| {
            project.timelines[1].tracks[0].clips[0].grade.links.clear();
        }),
        ("a clip of it begins elsewhere in its media", |project| {
            set(
                &mut project.timelines[1].tracks[0].clips[0],
                "/source/in/ticks",
                json!(15360),
            );
        }),
        ("a clip of it is made shorter", |project| {
            project.timelines[1].tracks[0].clips[0].length = 40;
        }),
        ("a clip of it is moved", |project| {
            project.timelines[1].tracks[0].clips[1].start = 60;
        }),
        ("a clip of it is turned off", |project| {
            project.timelines[1].tracks[0].clips[0].enabled = false;
        }),
        ("a clip of it is taken away", |project| {
            project.timelines[1].tracks[0].clips.pop();
        }),
        ("it is turned off", |project| {
            project.timelines[1].tracks[0].enabled = false;
        }),
        ("its timeline is of another rate", |project| {
            project.timelines[1].rate = Rate { num: 30, den: 1 };
        }),
        ("the media of its clips is another file", |project| {
            project.media[0].identity.size += 1;
        }),
    ];
    for (what, edit) in table {
        let now = nested_after(edit);
        assert_ne!(now.0, before.0, "{what}: the source side");
        assert_ne!(now.1, before.1, "{what}: the layer");
        assert_ne!(now.2, before.2, "{what}: the span");
    }
    // A clip of media beside it keeps its keys, but for the last, which changes its media.
    let graded = nested_after(|project| {
        project.timelines[1].tracks[0].clips[0].grade.links.clear();
    });
    assert_eq!(graded.3, before.3);
}

#[test]
fn what_another_track_of_the_other_timeline_holds_changes_no_key_of_the_clip() {
    let before = nested_after(|_| {});
    let other_track = nested_after(|project| {
        project.timelines[1].tracks[1].clips[0].length = 40;
        project.timelines[1].tracks[1].enabled = false;
        project.timelines[1].name = "Cameras".into();
    });
    assert_eq!(other_track, before);
}

#[test]
fn a_clip_that_is_given_another_track_of_the_other_timeline_has_other_keys() {
    let before = nested_after(|_| {});
    let switched = nested_after(|project| {
        set(
            &mut project.timelines[0].tracks[2].clips[0],
            "/source/track",
            json!("V3"),
        );
    });
    assert_ne!(switched.0, before.0);
    assert_ne!(switched.2, before.2);
    assert_eq!(switched.3, before.3);
}

#[test]
fn a_transition_inside_the_other_timeline_changes_the_keys_of_the_clip_that_is_cut_from_it() {
    let before = nested_after(|_| {});
    let joined = nested_after(|project| {
        let transition =
            with_transition("dissolve", 10).timelines[0].tracks[0].transitions[0].clone();
        let track = &mut project.timelines[1].tracks[0];
        track.transitions.push(Transition {
            left: "c5".into(),
            right: "c6".into(),
            ..transition
        });
    });
    assert_ne!(joined.0, before.0);
    assert_ne!(joined.2, before.2);
}

#[test]
fn timelines_that_show_each_other_have_keys_all_the_same_and_the_same_made_twice() {
    // Such a project is not read. Its keys are made all the same, and the making of them
    // ends: a track is followed into what it shows no deeper than a bound.
    let ring = || {
        let mut project = with_nested();
        let back = Clip::of_nested("c8", "t1", "V9", frames(0), 100, 50);
        project.timelines[1].tracks[0].clips.push(Shared::new(back));
        project
    };
    let one = keys(&ring());
    let other = keys(&ring());
    assert_eq!(one.clip("c4"), other.clip("c4"));
    assert_ne!(one.clip("c4"), keys(&with_nested()).clip("c4"));
}

#[test]
fn what_is_beside_a_clip_inside_another_timeline_is_in_the_keys_of_the_clip_cut_from_its_track() {
    // `c5` lies on `V2` of `t2`, which `c4` is cut from: the tier and the RAW settings that
    // `c5` is read with, asked by its own id, decide the pictures of `c4`.
    let project = with_nested();
    let before = keys(&project).clip("c4").unwrap();
    let inside = |beside: Beside| {
        let mut outside = Outside::default();
        outside.clips.insert("c5".into(), beside);
        keys_with(&project, Engine::of_this_build(false), &outside)
            .clip("c4")
            .unwrap()
    };
    let raw = inside(Beside {
        raw: Some(json!({ "iso": 800 })),
        ..Beside::default()
    });
    let tier = inside(Beside {
        tier: 1,
        ..Beside::default()
    });
    for now in [raw, tier] {
        assert_ne!(now.source(), before.source());
        assert_ne!(now.whole(), before.whole());
    }
    // What is beside `c7`, on a track of `t2` that `c4` is not cut from, is not.
    let mut outside = Outside::default();
    outside.clips.insert(
        "c7".into(),
        Beside {
            tier: 1,
            ..Beside::default()
        },
    );
    let elsewhere = keys_with(&project, Engine::of_this_build(false), &outside);
    assert_eq!(elsewhere.clip("c4"), Some(before));
}

/// The sample, its media holding `ai` as it is written.
fn with_media_ai(ai: Value) -> Project {
    let mut project = Project::sample();
    let mut written = serde_json::to_value(&*project.media[0]).unwrap();
    written["ai"] = ai;
    project.media[0] = Shared::new(serde_json::from_value(written).unwrap());
    project
}

/// Every field of what media holds of the features of the Neural Engine that decides no pixel
/// of it, as it is written: its transcript, its people, the class of its sound, its beats and
/// the file that Super Scale made of it.
fn media_ai_of_no_pixel() -> Value {
    json!({
        "transcript": {
            "digest": "c".repeat(64),
            "language": "en",
            "engine": "whisper_turbo/1",
            "of": "0".repeat(64),
        },
        "people": ["pe-0a1b2c3d"],
        "sound": { "category": "dialogue", "model": "yamnet/1" },
        "beats": { "digest": "d".repeat(64), "bpm": 120.0, "meter": 4, "model": "beat_this/1" },
        "scaled": {
            "path": "C:/projects/talk/generated/m1-x2.mov",
            "width": 3840,
            "height": 2160,
            "codec": "prores",
            "digest_of_source": "0".repeat(64),
            "settings": "e".repeat(32),
        },
    })
}

/// What a clip sets of the features that decides no pixel of it, as it is written: its sound
/// by models.
fn clip_ai_of_sound() -> Value {
    json!({ "sound": { "voice_isolation": { "on": true, "amount": 60.0, "strong": false } } })
}

/// A Super Scale of media as it is written: twice the size, Medium.
fn super_scale() -> Value {
    json!({ "factor": 2, "sharpness": 0.5, "noise": 0.5 })
}

#[test]
fn what_the_features_find_of_media_or_set_of_the_sound_of_a_clip_changes_no_key_either_way() {
    let before = pair(&Project::sample());
    let fields = media_ai_of_no_pixel();
    // Each field alone, as the one field of the `ai` of the media, and all of them.
    for (name, field) in fields.as_object().unwrap() {
        let mut alone = Map::new();
        alone.insert(name.clone(), field.clone());
        assert_eq!(pair(&with_media_ai(Value::Object(alone))), before, "{name}");
    }
    assert_eq!(pair(&with_media_ai(fields.clone())), before, "all of them");
    let mut sounding = Project::sample();
    set(c1(&mut sounding), "/ai", clip_ai_of_sound());
    assert_eq!(pair(&sounding), before, "the sound of the clip by models");
    // Beside what decides pixels, they change nothing either.
    let own = pair(&with_media_ai(json!({ "super_scale": super_scale() })));
    let mut beside = fields;
    beside["super_scale"] = super_scale();
    assert_eq!(pair(&with_media_ai(beside)), own, "beside a Super Scale");

    // No `ai`, then one of a transcript alone, then none again: the same keys each time, made
    // from what was made before as they are made from nothing.
    let plain = Project::sample();
    let transcribed = with_media_ai(json!({ "transcript": media_ai_of_no_pixel()["transcript"] }));
    let mut memo = Memo::default();
    for (what, project) in [
        ("none", &plain),
        ("a transcript alone", &transcribed),
        ("none again", &plain),
    ] {
        let kept = Keys::of_memo(
            project,
            &project.timelines[0],
            Engine::of_this_build(false),
            &Outside::default(),
            &mut memo,
        );
        let now = (
            kept.clip_frame("c1", FRAME).unwrap(),
            kept.span_frame(FRAME),
        );
        assert_eq!(now, before, "{what}");
    }
}

#[test]
fn the_super_scale_of_media_and_the_motion_of_a_clip_change_the_keys_of_its_source_side() {
    let before = pair(&Project::sample());
    let scaled = pair(&with_media_ai(json!({ "super_scale": super_scale() })));
    let motion = json!({ "estimation": "speed_warp_better", "range": "large" });
    let mut moving = Project::sample();
    set(c1(&mut moving), "/ai", json!({ "motion": motion }));
    let moved = pair(&moving);

    for (what, now) in [("a Super Scale", scaled), ("motion", moved)] {
        assert_ne!(now.0, before.0, "{what}: the source side");
        assert_ne!(now.1, before.1, "{what}: the span");
    }
    // The sound of the clip by models beside its motion adds nothing.
    let mut both = Project::sample();
    let sound = clip_ai_of_sound()["sound"].clone();
    set(
        c1(&mut both),
        "/ai",
        json!({ "motion": motion, "sound": sound }),
    );
    assert_eq!(pair(&both), moved);
}

#[test]
fn a_smooth_cut_and_its_settings_change_the_span_about_its_cut_as_a_transition_of_another_kind_does(
) {
    let dissolve = keys(&with_transition("dissolve", 10));
    let smooth = keys(&with_transition("smooth_cut", 10));
    let mut faster = with_transition("smooth_cut", 10);
    let settings = json!({ "mode": "faster", "speed_warp": false });
    faster.timelines[0].tracks[0].transitions[0].smooth =
        Some(serde_json::from_value(settings).unwrap());
    let faster = keys(&faster);

    assert_ne!(smooth.span_frame(100), dissolve.span_frame(100));
    assert_ne!(faster.span_frame(100), smooth.span_frame(100));
    // Away from the cut, and on the source side of each clip, nothing changes.
    assert_eq!(smooth.span_frame(50), dissolve.span_frame(50));
    assert_eq!(smooth.clip_frame("c1", 95), dissolve.clip_frame("c1", 95));
    assert_eq!(faster.clip_frame("c3", 104), dissolve.clip_frame("c3", 104));
}

/// The grade of a clip whose one corrector, `n1`, is fed by the source and gives the output, as
/// it is written: with `UltraNR` of the thresholds `luma` and `chroma` in it where they are some.
fn graded(nr: Option<(f64, f64)>) -> Value {
    let mut node = serde_json::to_value(columbina_model::Node::corrector("n1")).unwrap();
    if let Some((luma, chroma)) = nr {
        node["params"]["motion"] = json!({
            "spatial": { "mode": "ultra", "luma": luma, "chroma": chroma },
        });
    }
    json!({
        "nodes": [node],
        "links": [
            { "from": "source", "to": "n1", "kind": "rgb", "input": 0 },
            { "from": "n1", "to": "output", "kind": "rgb", "input": 0 },
        ],
    })
}

#[test]
fn ultra_nr_on_the_node_that_the_source_goes_into_is_in_the_key_of_the_source_side_and_the_rest_of_the_grade_is_not(
) {
    let with = |nr: Option<(f64, f64)>| {
        let mut project = Project::sample();
        set(c1(&mut project), "/grade", graded(nr));
        pair(&project)
    };
    let before = pair(&Project::sample());
    let plain = with(None);
    let denoised = with(Some((30.0, 30.0)));
    let more = with(Some((60.0, 60.0)));

    // A corrector that changes nothing is a grade as any other: of the span alone.
    assert_eq!(plain.0, before.0);
    assert_ne!(plain.1, before.1);
    // UltraNR is done to the source.
    assert_ne!(denoised.0, plain.0);
    assert_ne!(denoised.1, plain.1);
    // Both are drawn through an intermediate picture of their source (RC16): what tells them
    // apart is UltraNR as it is written.
    assert_ne!(more.0, denoised.0);
}

#[test]
fn the_keys_of_a_clip_follow_the_super_scale_in_force_for_its_media_that_a_larger_timeline_decides_in_auto_mode(
) {
    // Output Scaling's Super Scale on Auto (video AI spec §3.6): `m1`, of 1920 by 1080, is not
    // at most half as large as the timeline of the sample, and is half as large as a timeline of
    // 3840 by 2160 that shows it too, the largest that does, which it fills at twice its size.
    // Which factor Auto takes is `in_force_all`'s, tested where its rule is written: what the
    // keys have of it is what it gives, found once for the keys of a timeline. So the keys of
    // `c1` change where what it gives of `m1` changes, and only there.
    let mut auto = Project::sample();
    auto.ai = serde_json::from_value(json!({
        "output_super_scale": { "mode": "auto", "sharpness": 0.5, "noise": 0.5 },
    }))
    .unwrap();
    let mut larger = auto.clone();
    let mut uhd = Timeline::new("t2", "UHD", Rate { num: 25, den: 1 });
    uhd.width = 3840;
    uhd.height = 2160;
    let shown = Clip::of_media("c9", "m1", at(0), 0, 50);
    uhd.tracks = shared(vec![
        Track::new("V1", TrackKind::Video).with_clips(vec![shown])
    ]);
    larger.timelines.push(Shared::new(uhd));

    let alone = pair(&auto);
    let beside = pair(&larger);

    let found = (in_force_all(&auto), in_force_all(&larger));
    let changed = found.0 != found.1;
    assert_eq!(beside.0 != alone.0, changed, "the source side: {found:?}");
    assert_eq!(beside.1 != alone.1, changed, "the span: {found:?}");
    // And the keys made from what was made before follow it, as those made from nothing do.
    let mut memo = Memo::default();
    for (what, project, expected) in [("alone", &auto, alone), ("beside", &larger, beside)] {
        let kept = Keys::of_memo(
            project,
            &project.timelines[0],
            Engine::of_this_build(false),
            &Outside::default(),
            &mut memo,
        );
        let now = (
            kept.clip_frame("c1", FRAME).unwrap(),
            kept.span_frame(FRAME),
        );
        assert_eq!(now, expected, "{what}");
    }
}

#[test]
fn the_frame_interpolation_and_the_super_scale_of_the_output_change_every_key_and_the_rest_of_what_the_project_holds_none(
) {
    let before = keys(&Project::sample());
    let deciding = [
        json!({ "frame_interpolation": { "motion": "speed_warp_faster" } }),
        json!({ "frame_interpolation": { "range": "large" } }),
        json!({ "output_super_scale": { "mode": "x2", "sharpness": 0.5, "noise": 0.5 } }),
    ];
    let leaving = [
        json!({ "speakers": [{ "id": "sp-0a1b2c3d", "name": "Ana" }] }),
        json!({ "people": [{ "id": "pe-0a1b2c3d", "name": "Ana" }] }),
        json!({ "voices": "a".repeat(64), "faces": "b".repeat(64) }),
        json!({ "smart_bins": [{
            "id": "f9",
            "name": "With Ana",
            "rules": [{ "field": "people", "test": "is", "value": "Ana" }],
        }] }),
        json!({ "subtitles": { "max_line": 42 } }),
        json!({ "speaker_detection": true }),
        json!({ "auto_bins": { "people": true } }),
    ];
    let of = |ai: &Value| {
        let mut project = Project::sample();
        project.ai = serde_json::from_value(ai.clone()).unwrap();
        keys(&project)
    };
    for ai in &deciding {
        let now = of(ai);
        assert_ne!(now.settings(), before.settings(), "{ai}");
        assert_ne!(
            now.clip_frame("c1", FRAME),
            before.clip_frame("c1", FRAME),
            "{ai}"
        );
        assert_ne!(now.span_frame(FRAME), before.span_frame(FRAME), "{ai}");
    }
    for ai in &leaving {
        let now = of(ai);
        assert_eq!(now.settings(), before.settings(), "{ai}");
        assert_eq!(
            now.clip_frame("c1", FRAME),
            before.clip_frame("c1", FRAME),
            "{ai}"
        );
        assert_eq!(now.span_frame(FRAME), before.span_frame(FRAME), "{ai}");
    }
}

#[test]
fn the_style_of_a_track_of_subtitles_and_the_category_of_a_track_of_sound_change_no_key() {
    let before = pair(&Project::sample());
    let mut project = Project::sample();
    project.timelines[0].tracks[1].category = Some(serde_json::from_value(json!("music")).unwrap());
    let mut subtitles = Track::new("S1", TrackKind::Subtitle);
    subtitles.caption_style = Some(
        serde_json::from_value(json!({
            "size": 0.05,
            "color": "#ffffffff",
            "highlight": "#ffcc00ff",
            "x": 0.5,
            "y": 0.9,
            "align": "center",
            "animation": "karaoke",
        }))
        .unwrap(),
    );
    project.timelines[0].tracks.push(Shared::new(subtitles));

    assert_eq!(pair(&project), before);
}
