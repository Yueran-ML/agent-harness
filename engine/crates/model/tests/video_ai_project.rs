//! What the features of the Neural Engine give the things of a project: an `ai` of media, of a
//! clip and of the project, the style of the subtitles of a track of subtitles, the category of
//! a track of sound, the words of a subtitle and the settings of a Smooth Cut. Each is written
//! only where it is there, so that a project without them is written to the byte as before; each
//! is read back as it was written; each is refused where it does not belong; and a clip of
//! `UltraNR` is routed by the render cache as a clip of Optical Flow is.
//!
//! Guessed bounds of this file (none was run before it was written):
//!
//! | test | bound | guess |
//! |---|---|---|
//! | (none) | every number here is a value of a setting or a place, not a count | - |

use columbina_model::project::ReadError;
use columbina_model::render_cache::{held, held_with, CacheMode};
use columbina_model::{
    apply, Clip, Grade, Invalid, Media, Op, OpError, Project, Shared, Time, Track, TrackKind,
    Transition,
};
use serde_json::{json, Value};

/// A project as the engine wrote it before it knew any of the features of the Neural Engine (it
/// was written before markers, by `serde_json::to_string_pretty`, as the store writes
/// `project.json`), with clips, transitions, subtitles, media and photos.
const WRITTEN_BEFORE: &str = include_str!("data/schema6-before-markers.json");

/// A digest of 64 lowercase hexadecimal digits, all `digit`.
fn digest(digit: char) -> String {
    digit.to_string().repeat(64)
}

/// What reading `value` as a project is refused with, by the checks of the project.
fn invalid(value: Value) -> Invalid {
    match Project::from_value(value) {
        Err(ReadError::Invalid(invalid)) => invalid,
        other => panic!("the project is not refused as invalid: {other:?}"),
    }
}

/// The text that reading `value` as a project is refused with, where it is not read at all.
fn unread(value: Value) -> String {
    match Project::from_value(value) {
        Err(ReadError::Json(error)) => error.to_string(),
        other => panic!("the project is not refused as unread: {other:?}"),
    }
}

/// The sample as it is written, with the clip `c3` after `c1` on `V1` (over the frames 100 to
/// 199, from 4 seconds into `m1`), so that a transition may lie at their cut.
fn with_two_clips() -> Value {
    let mut value = serde_json::to_value(Project::sample()).unwrap();
    let from = Time {
        ticks: 4 * 15360,
        scale: 15360,
    };
    let c3 = Clip::of_media("c3", "m1", from, 100, 100);
    let clips = value["timelines"][0]["tracks"][0]["clips"]
        .as_array_mut()
        .unwrap();
    clips.push(serde_json::to_value(&c3).unwrap());
    value
}

/// A transition of `kind` between `c1` and `c3` of [`with_two_clips`], 10 frames about the cut,
/// with the settings of a Smooth Cut `smooth` where they are some.
fn transition(kind: &str, smooth: Option<Value>) -> Value {
    let mut transition = json!({
        "id": "x5",
        "kind": kind,
        "left": "c1",
        "right": "c3",
        "length": 10,
        "align": "center",
    });
    if let Some(smooth) = smooth {
        transition["smooth"] = smooth;
    }
    transition
}

/// A style of subtitles within every bound, with an outline, a box and Word Highlight.
fn caption_style() -> Value {
    json!({
        "size": 0.05,
        "color": "#ffffffff",
        "highlight": "#ffcc00ff",
        "outline": { "color": "#000000ff", "width": 0.1 },
        "background": { "color": "#00000080", "padding": 0.2, "radius": 0.1 },
        "x": 0.5,
        "y": 0.9,
        "align": "center",
        "animation": "word_highlight",
    })
}

/// What the project holds of the features: two speakers, two people (one named), a smart bin,
/// the settings of subtitles, Speaker Detection, the automatic bins, the frame interpolation and
/// the Super Scale of the output, none of them as a new project has them.
fn project_ai() -> Value {
    json!({
        "speakers": [{ "id": "sp-0a1b2c3d", "name": "Ana" }, { "id": "sp-4e5f6a7b" }],
        "voices": digest('a'),
        "people": [
            { "id": "pe-0a1b2c3d", "name": "Ana", "role": "Host" },
            { "id": "pe-4e5f6a7b" },
        ],
        "faces": digest('b'),
        "smart_bins": [{
            "id": "f9",
            "name": "With Ana",
            "rules": [{ "field": "people", "test": "is", "value": "Ana" }],
        }],
        "subtitles": {
            "max_line": 42,
            "min_duration_ms": 1000,
            "max_per_second": 20,
            "lines": 2,
            "gap_frames": 2,
            "language": "en",
        },
        "speaker_detection": true,
        "auto_bins": { "people": true, "sound": true },
        "frame_interpolation": { "motion": "speed_warp_better", "range": "large" },
        "output_super_scale": { "mode": "auto", "sharpness": 0.5, "noise": 0.5 },
    })
}

/// What `m1` holds of the features: a transcript, the person `pe-0a1b2c3d`, the class of its
/// sound, its beats, its Super Scale and the file that Super Scale made of it.
fn media_ai() -> Value {
    json!({
        "transcript": {
            "digest": digest('c'),
            "language": "en",
            "engine": "whisper_turbo/1",
            "of": digest('0'),
            "speakers": true,
        },
        "people": ["pe-0a1b2c3d"],
        "sound": { "category": "dialogue", "labels": ["Speech"], "model": "yamnet/1" },
        "beats": { "digest": digest('d'), "bpm": 120.0, "meter": 4, "model": "beat_this/1" },
        "super_scale": { "factor": 2, "sharpness": 0.5, "noise": 0.5 },
        "scaled": {
            "path": "C:/projects/talk/generated/m1-x2.mov",
            "width": 3840,
            "height": 2160,
            "codec": "prores",
            "digest_of_source": digest('0'),
            "settings": "e".repeat(32),
        },
    })
}

/// The sample with every field that the features give: what [`project_ai`] and [`media_ai`]
/// hold, the motion of `c1` and the sound of `c2` by models, a category of `A1`, a track of
/// subtitles `S1` with a style and a subtitle with its words, and a Smooth Cut with its settings
/// between `c1` and `c3`.
fn with_every_field() -> Value {
    let mut value = with_two_clips();
    value["next_id"] = json!(100);
    value["ai"] = project_ai();
    value["media"][0]["ai"] = media_ai();
    let tracks = &mut value["timelines"][0]["tracks"];
    tracks[0]["clips"][0]["ai"] = json!({
        "motion": { "estimation": "speed_warp_better", "range": "large" },
    });
    tracks[1]["clips"][0]["ai"] = json!({
        "sound": { "voice_isolation": { "on": true, "amount": 60.0, "strong": false } },
    });
    tracks[0]["transitions"] = json!([transition(
        "smooth_cut",
        Some(json!({ "mode": "faster", "speed_warp": false })),
    )]);
    tracks[1]["category"] = json!("dialogue");
    let mut subtitles = serde_json::to_value(Track::new("S1", TrackKind::Subtitle)).unwrap();
    subtitles["language"] = json!("en");
    subtitles["cues"] = json!([{
        "id": "q4",
        "start": 10,
        "length": 50,
        "text": "Hello world",
        "words": [
            { "from": 0, "to": 5, "at": 0, "length": 20 },
            { "from": 6, "to": 11, "at": 20, "length": 30 },
        ],
    }]);
    subtitles["caption_style"] = caption_style();
    tracks.as_array_mut().unwrap().push(subtitles);
    value
}

#[test]
fn a_project_that_an_engine_without_the_features_wrote_is_written_back_byte_for_byte() {
    let text = WRITTEN_BEFORE.replace("\r\n", "\n");
    let project = Project::from_value(serde_json::from_str(&text).unwrap()).unwrap();

    let mut again = serde_json::to_string_pretty(&project).unwrap();
    again.push('\n');

    assert_eq!(again, text);
    // It has the things that gained a field, none of which has it.
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(written.get("ai"), None);
    let tracks: Vec<&Value> = written["timelines"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|timeline| timeline["tracks"].as_array().unwrap())
        .collect();
    for kind in ["video", "audio", "subtitle"] {
        let of_kind = tracks.iter().filter(|track| track["kind"] == kind).count();
        assert_ne!(of_kind, 0, "{kind}");
    }
    for track in &tracks {
        assert_eq!(track.get("caption_style"), None, "{}", track["id"]);
        assert_eq!(track.get("category"), None, "{}", track["id"]);
        for clip in track
            .get("clips")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            assert_eq!(clip.get("ai"), None, "{}", clip["id"]);
        }
        for cue in track
            .get("cues")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            assert_eq!(cue.get("words"), None, "{}", cue["id"]);
        }
        let transitions = track.get("transitions").and_then(Value::as_array);
        for transition in transitions.into_iter().flatten() {
            assert_eq!(transition.get("smooth"), None, "{}", transition["id"]);
        }
    }
    let cues = tracks
        .iter()
        .filter_map(|track| track.get("cues").and_then(Value::as_array))
        .map(Vec::len)
        .sum::<usize>();
    assert_ne!(cues, 0);
    for media in written["media"].as_array().unwrap() {
        assert_eq!(media.get("ai"), None, "{}", media["id"]);
    }
}

#[test]
fn the_sample_that_sets_none_of_the_features_is_written_with_none_of_their_fields() {
    let project = Project::sample();
    let written = serde_json::to_value(&project).unwrap();
    let text = serde_json::to_string_pretty(&project).unwrap();

    assert_eq!(written.get("ai"), None);
    assert_eq!(written["media"][0].get("ai"), None);
    for track in written["timelines"][0]["tracks"].as_array().unwrap() {
        assert_eq!(track["clips"][0].get("ai"), None);
        assert_eq!(track.get("category"), None);
    }
    assert!(!text.contains("\"ai\""), "{text}");
    // And it is read back as it was.
    assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), project);
}

#[test]
fn a_project_with_every_field_of_the_features_is_read_and_written_back_the_same() {
    let value = with_every_field();

    let project = Project::from_value(value.clone()).unwrap();
    let written = serde_json::to_value(&project).unwrap();

    // Read again, it is the same project, and it is written again the same.
    let again = Project::from_value(written.clone()).unwrap();
    assert_eq!(again, project);
    assert_eq!(serde_json::to_value(&again).unwrap(), written);
    // Each field is written where it was, as it was given.
    assert_eq!(written["ai"], project_ai());
    assert_eq!(written["media"][0]["ai"], media_ai());
    let tracks = &written["timelines"][0]["tracks"];
    assert_eq!(
        tracks[0]["clips"][0]["ai"],
        value["timelines"][0]["tracks"][0]["clips"][0]["ai"]
    );
    let isolation = &tracks[1]["clips"][0]["ai"]["sound"]["voice_isolation"];
    assert_eq!(isolation["amount"], json!(60.0));
    assert_eq!(tracks[0]["transitions"][0]["kind"], json!("smooth_cut"));
    assert_eq!(
        tracks[0]["transitions"][0]["smooth"],
        json!({ "mode": "faster", "speed_warp": false })
    );
    assert_eq!(tracks[1]["category"], json!("dialogue"));
    assert_eq!(tracks[2]["caption_style"], caption_style());
    assert_eq!(
        tracks[2]["cues"][0]["words"],
        value["timelines"][0]["tracks"][2]["cues"][0]["words"]
    );
}

#[test]
fn the_style_of_a_track_of_subtitles_is_written_after_its_subtitles_and_the_category_of_a_track_of_sound_after_its_lanes(
) {
    let project = Project::from_value(with_every_field()).unwrap();
    let tracks = &project.timelines[0].tracks;

    let sound = serde_json::to_string(&*tracks[1]).unwrap();
    let subtitles = serde_json::to_string(&*tracks[2]).unwrap();

    let at = |text: &str, name: &str| text.find(&format!("\"{name}\":")).unwrap();
    assert!(at(&sound, "lanes") < at(&sound, "category"), "{sound}");
    assert!(
        at(&subtitles, "cues") < at(&subtitles, "caption_style"),
        "{subtitles}"
    );
    // A track of picture is written with neither.
    let picture = serde_json::to_string(&*tracks[0]).unwrap();
    assert!(
        !picture.contains("caption_style") && !picture.contains("category"),
        "{picture}"
    );
}

#[test]
fn the_style_of_subtitles_and_the_category_are_refused_on_a_track_of_another_kind_where_it_is_read()
{
    let read = |value: Value| serde_json::from_value::<Track>(value);
    let of = |kind: TrackKind| serde_json::to_value(Track::new("T1", kind)).unwrap();
    let table = [
        (TrackKind::Video, "caption_style", caption_style()),
        (TrackKind::Audio, "caption_style", caption_style()),
        (TrackKind::Video, "category", json!("dialogue")),
        (TrackKind::Subtitle, "category", json!("music")),
    ];
    for (kind, field, set) in table {
        let mut value = of(kind);
        value[field] = set;

        let error = read(value).unwrap_err().to_string();

        assert!(
            error.contains(&format!("track has no `{field}`")),
            "{kind:?}, {field}: {error}"
        );
    }
    // Of its own kind, each is read.
    let mut subtitles = of(TrackKind::Subtitle);
    subtitles["caption_style"] = caption_style();
    assert!(read(subtitles).unwrap().caption_style.is_some());
    let mut sound = of(TrackKind::Audio);
    sound["category"] = json!("effects");
    assert!(read(sound).unwrap().category.is_some());
    // And a project that holds one where it does not belong is not read.
    let mut value = serde_json::to_value(Project::sample()).unwrap();
    value["timelines"][0]["tracks"][0]["category"] = json!("music");
    let error = unread(value);
    assert!(error.contains("a video track has no `category`"), "{error}");
}

#[test]
fn a_track_that_an_operation_adds_with_a_field_of_another_kind_is_refused_as_track_ai() {
    let style = || {
        serde_json::from_value::<columbina_model::captions::CaptionStyle>(caption_style()).unwrap()
    };
    let category = || {
        serde_json::from_value::<columbina_model::audio::sound_ai::TrackCategory>(json!("dialogue"))
            .unwrap()
    };
    let add = |track: Track| Op::AddTrack {
        timeline: "t1".into(),
        track,
        index: None,
    };
    let refused = [
        Track {
            caption_style: Some(style()),
            ..Track::new("", TrackKind::Video)
        },
        Track {
            caption_style: Some(style()),
            ..Track::new("", TrackKind::Audio)
        },
        Track {
            category: Some(category()),
            ..Track::new("", TrackKind::Subtitle)
        },
        Track {
            category: Some(category()),
            ..Track::new("", TrackKind::Video)
        },
    ];
    for track in refused {
        let kind = track.kind;
        let mut project = Project::sample();
        let before = project.clone();

        let error = apply(&mut project, add(track)).unwrap_err();

        assert_eq!(error, OpError::OutOfRange { what: "track_ai" }, "{kind:?}");
        assert_eq!(project, before);
    }
    // Each on a track of its own kind is added.
    let mut project = Project::sample();
    let subtitles = Track {
        caption_style: Some(style()),
        ..Track::new("", TrackKind::Subtitle)
    };
    apply(&mut project, add(subtitles)).unwrap();
    let sound = Track {
        category: Some(category()),
        ..Track::new("", TrackKind::Audio)
    };
    apply(&mut project, add(sound)).unwrap();
    let tracks = &project.timelines[0].tracks;
    assert_eq!(tracks.len(), 4);
    assert!(tracks
        .iter()
        .any(|track| track.caption_style == Some(style())));
    assert!(tracks
        .iter()
        .any(|track| track.category == Some(category())));
}

#[test]
fn the_settings_of_a_smooth_cut_are_refused_on_a_transition_of_another_kind() {
    let settings = json!({ "mode": "better", "speed_warp": true });
    let mut value = with_two_clips();
    value["timelines"][0]["tracks"][0]["transitions"] =
        json!([transition("dissolve", Some(settings.clone()))]);

    let refused = invalid(value);

    assert_eq!(
        refused,
        Invalid {
            what: "track",
            id: "V1".into(),
            error: OpError::OutOfRange { what: "smooth" },
        }
    );
    // A Smooth Cut takes them, and one without them is a Smooth Cut as well.
    for smooth in [Some(settings), None] {
        let mut value = with_two_clips();
        value["timelines"][0]["tracks"][0]["transitions"] =
            json!([transition("smooth_cut", smooth.clone())]);
        let read = Project::from_value(value).unwrap();
        let written = serde_json::to_value(&read.timelines[0].tracks[0].transitions[0]).unwrap();
        assert_eq!(written.get("smooth"), smooth.as_ref(), "{smooth:?}");
    }
}

#[test]
fn an_operation_refuses_the_settings_of_a_smooth_cut_on_a_dissolve_and_a_smooth_cut_on_a_track_of_sound(
) {
    let project = Project::from_value(with_two_clips()).unwrap();
    // Each with no id, for the engine to give it one.
    let add = |track: &str, mut value: Value| {
        value["id"] = json!("");
        Op::AddTransition {
            timeline: "t1".into(),
            track: track.into(),
            transition: serde_json::from_value::<Transition>(value).unwrap(),
        }
    };
    let settings = json!({ "mode": "faster", "speed_warp": false });
    let dissolve = add("V1", transition("dissolve", Some(settings.clone())));
    let error = apply(&mut project.clone(), dissolve).unwrap_err();
    assert_eq!(error, OpError::OutOfRange { what: "smooth" });

    // Only on a track of picture, as a dissolve.
    let mut sound = project.clone();
    let from = Time {
        ticks: 4 * 15360,
        scale: 15360,
    };
    let c4 = Clip::of_media("c4", "m1", from, 100, 100);
    sound.timelines[0].tracks[1].clips.push(Shared::new(c4));
    let mut between = transition("smooth_cut", None);
    between["left"] = json!("c2");
    between["right"] = json!("c4");
    let error = apply(&mut sound, add("A1", between)).unwrap_err();
    assert_eq!(
        error,
        OpError::WrongTrack {
            what: "smooth_cut",
            kind: TrackKind::Audio,
        }
    );

    // On a track of picture, with its settings or without, it is added.
    for smooth in [Some(settings), None] {
        let mut added = project.clone();
        apply(&mut added, add("V1", transition("smooth_cut", smooth))).unwrap();
        assert_eq!(added.timelines[0].tracks[0].transitions.len(), 1);
    }
}

#[test]
fn media_that_names_a_person_whom_the_project_has_not_or_has_not_named_is_refused() {
    // `pe-0a1b2c3d` is named Ana; `pe-4e5f6a7b` is not named.
    let with_people = |people: Value| {
        let mut value = serde_json::to_value(Project::sample()).unwrap();
        value["next_id"] = json!(100);
        value["ai"] = project_ai();
        value["media"][0]["ai"] = json!({ "people": people });
        value
    };
    let refused = [
        (
            json!(["pe-99999999"]),
            OpError::Missing {
                what: "person",
                id: "pe-99999999".into(),
            },
        ),
        (
            json!(["pe-4e5f6a7b"]),
            OpError::OutOfRange { what: "people" },
        ),
        (
            json!(["pe-0a1b2c3d", "pe-0a1b2c3d"]),
            OpError::OutOfRange { what: "people" },
        ),
    ];
    for (people, error) in refused {
        let refusal = invalid(with_people(people.clone()));
        assert_eq!(
            refusal,
            Invalid {
                what: "media",
                id: "m1".into(),
                error,
            },
            "{people}"
        );
    }
    let read = Project::from_value(with_people(json!(["pe-0a1b2c3d"]))).unwrap();
    assert_eq!(read.media[0].ai.people, ["pe-0a1b2c3d"]);

    // Media that an operation adds is checked so too.
    let mut project = Project::from_value(with_people(json!([]))).unwrap();
    let mut stranger = Media::clone(&project.media[0]);
    stranger.id = String::new();
    stranger.ai.people = vec!["pe-99999999".into()];
    let error = apply(
        &mut project,
        Op::AddMedia {
            media: stranger,
            index: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        error,
        OpError::Missing {
            what: "person",
            id: "pe-99999999".into(),
        }
    );
}

/// The grade of a clip whose one corrector, `n1`, is fed by the source and gives the output,
/// with `motion` in it as it is written, and enabled or not.
fn graded(motion: Option<Value>, enabled: bool) -> Grade {
    let mut node = serde_json::to_value(columbina_model::Node::corrector("n1")).unwrap();
    node["enabled"] = json!(enabled);
    if let Some(motion) = motion {
        node["params"]["motion"] = motion;
    }
    serde_json::from_value(json!({
        "nodes": [node],
        "links": [
            { "from": "source", "to": "n1", "kind": "rgb", "input": 0 },
            { "from": "n1", "to": "output", "kind": "rgb", "input": 0 },
        ],
    }))
    .unwrap()
}

/// `UltraNR` as it is written: the Spatial NR of Motion Effects in its Ultra mode.
fn ultra_nr() -> Value {
    json!({ "spatial": { "mode": "ultra", "luma": 30.0, "chroma": 30.0 } })
}

/// The sample, its clip `c1` graded by `grade`.
fn with_grade(grade: Grade) -> Project {
    let mut project = Project::sample();
    project.timelines[0].tracks[0].clips[0].grade = grade;
    project
}

#[test]
fn a_clip_with_ultra_nr_on_the_node_that_its_source_goes_into_is_held_as_a_clip_of_optical_flow_is()
{
    let denoised = with_grade(graded(Some(ultra_nr()), true));
    let clip: &Clip = &denoised.timelines[0].tracks[0].clips[0];
    let media: &Media = &denoised.media[0];

    assert!(held(&denoised, clip));
    assert!(held_with(denoised.cache, clip, media));

    // Not where the cache is off, nor where the node is off, nor of a corrector without it.
    let mut off = denoised.clone();
    off.cache.mode = CacheMode::Off;
    assert!(!held(&off, &off.timelines[0].tracks[0].clips[0]));
    for plain in [
        with_grade(graded(Some(ultra_nr()), false)),
        with_grade(graded(None, true)),
    ] {
        assert!(!held(&plain, &plain.timelines[0].tracks[0].clips[0]));
    }
}
