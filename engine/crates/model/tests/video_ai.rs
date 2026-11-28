//! The operations and edits of the AI features of video, one by one: what each sets of media, of
//! a clip, of the project, its speakers, its people and its smart bins, of a track, of a Smooth
//! Cut and of the words of a subtitle; what it gives back as done and as its inverse, which takes
//! it back; what it refuses, by the name of what is wrong; that setting a thing to what it is
//! already makes no step; that the edits that cut subtitles take their words away; that the
//! grades of timelines, of groups and of photos hold nothing of the picture of a clip, while the
//! grade of a clip may; and that a project whose fields were all set and taken away again, or
//! that never had them, is written as it was.
//!
//! Numbers of this file that were worked out but never run (none was run before it was written):
//!
//! | test | value | worked out from |
//! |---|---|---|
//! | `a_ripple_delete_across_a_subtitle_with_words_is_taken_and_takes_its_words_away` | `q3` at 10 for 40 frames | `cut_cues`: 10 frames kept before the gap of 10, 30 after it |
//! | `an_insert_inside_a_subtitle_with_words_cuts_it_in_two_and_neither_part_keeps_the_words` | the parts at 10 for 20 and at 40 for 30 frames | `split_cues` at 30, then the second part moved on by the 10 frames put in |
//! | `the_edits_give_their_operations_the_words_of_subtitles_and_the_settings_of_a_smooth_cut` | the subtitles `q6` and `q7` | `next_id`, 6, as `cues_from` adds them in the order of their starts |
//! | every test of a smart bin | `f3`, `f4`, `f6` | `next_id` of the project that the bin is added to |

#![allow(
    clippy::needless_pass_by_value,
    clippy::too_many_lines,
    reason = "an operation is given as a client gives it; a chain of steps, or of refusals"
)]

use columbina_model::captions::CueWord;
use columbina_model::{
    apply, apply_done, expand, Change, Clip, Cue, Edit, Grade, Group, History, Invalid, Layer,
    LayerContent, Link, Media, Node, NodeKind, Op, OpError, Photo, Project, Rate, ReadError,
    Target, Time, Timeline, Track, TrackKind, TransactionError,
};
use serde_json::{json, Value};

/// A person of the project named Ada, a host: media may name her.
const ADA: &str = "pe-0a1b2c3d";

/// A person of the project not named yet: no media may name them.
const GUEST: &str = "pe-4e5f6a7b";

/// A speaker of the project named Host.
const HOST: &str = "sp-0a1b2c3d";

/// A speaker of the project not named yet.
const SECOND: &str = "sp-4e5f6a7b";

fn op(value: Value) -> Op {
    serde_json::from_value(value).unwrap()
}

fn edit(value: Value) -> Edit {
    serde_json::from_value(value).unwrap()
}

fn out(what: &'static str) -> OpError {
    OpError::OutOfRange { what }
}

fn missing(what: &'static str, id: &str) -> OpError {
    OpError::Missing {
        what,
        id: id.into(),
    }
}

/// A digest of 64 lowercase hexadecimal digits, all `digit`.
fn digest(digit: char) -> String {
    digit.to_string().repeat(64)
}

/// Apply `change`, which is not refused, and check that its inverse takes the project back to
/// what it was (but for `next_id`), that the inverse of the inverse is the operation as it was
/// done, that doing that again makes the same project, and that all three are read back as they
/// are written. Gives what was done and the inverse.
fn applied(project: &mut Project, change: Op) -> (Op, Op) {
    let before = project.clone();
    let text = format!("{change:?}");
    let (done, inverse) =
        apply_done(project, change.clone()).unwrap_or_else(|e| panic!("{text}: {e}"));
    let after = project.clone();
    let mut undone = after.clone();
    let again =
        apply(&mut undone, inverse.clone()).unwrap_or_else(|e| panic!("{text} undone: {e}"));
    let mut expected = before;
    expected.next_id = after.next_id;
    assert_eq!(undone, expected, "{text} undone by {inverse:?}");
    assert_eq!(again, done, "{text}: the inverse of its inverse");
    apply(&mut undone, done.clone()).unwrap_or_else(|e| panic!("{text} done again: {e}"));
    assert_eq!(undone, after, "{text} done again as {done:?}");
    for one in [&change, &done, &inverse] {
        let written = serde_json::to_string(one).unwrap();
        assert_eq!(
            &serde_json::from_str::<Op>(&written).unwrap(),
            one,
            "{written}"
        );
    }
    (done, inverse)
}

/// Apply `change`, which is refused, and check that it left the project as it was. Gives why.
fn refused(project: &Project, change: Op) -> OpError {
    let mut tried = project.clone();
    let text = format!("{change:?}");
    let Err(error) = apply(&mut tried, change) else {
        panic!("{text} is not refused")
    };
    assert_eq!(tried, *project, "{text} left the project changed");
    error
}

/// Check that `change`, alone in a transaction, makes no step: the history refuses it as empty,
/// and the project is as it was.
fn no_step(project: &Project, change: Op) {
    let mut history = History::new(project.clone());
    let text = format!("{change:?}");
    let refusal = history
        .change(vec![Change::Op(change)], "test", |change, _| change)
        .err();
    assert_eq!(refusal, Some(TransactionError::Empty), "{text}");
    assert!(!history.can_undo(), "{text}");
    assert_eq!(history.project(), project, "{text}");
}

/// What reading `value` as a project is refused with by the checks of a project.
fn invalid(value: Value) -> Invalid {
    match Project::from_value(value) {
        Err(ReadError::Invalid(invalid)) => invalid,
        other => panic!("the project is not refused by its checks: {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------
// What the operations are given
// ---------------------------------------------------------------------------------------------

/// The words of "hello world" over 50 frames: "hello" over the first 20, "world" over the 30
/// after them.
fn hello_world() -> Value {
    json!([
        {"from": 0, "to": 5, "at": 0, "length": 20},
        {"from": 6, "to": 11, "at": 20, "length": 30},
    ])
}

/// The words of [`hello_world`], as a subtitle holds them.
fn words() -> Vec<CueWord> {
    serde_json::from_value(hello_world()).unwrap()
}

/// The speakers [`HOST`] and [`SECOND`], as `set_project_ai` gives them.
fn speakers() -> Value {
    json!([{"id": HOST, "name": "Host"}, {"id": SECOND}])
}

/// The people [`ADA`] and [`GUEST`], as `set_project_ai` gives them.
fn people() -> Value {
    json!([{"id": ADA, "name": "Ada", "role": "Host"}, {"id": GUEST}])
}

/// A transcript of m1 by Qwen3-ASR and its aligner, its words given speakers.
fn transcript() -> Value {
    json!({
        "digest": digest('a'),
        "language": "en",
        "engine": "qwen3_asr_06b/1+qwen3_aligner_06b/1",
        "of": digest('0'),
        "speakers": true,
    })
}

/// The class of a sound of dialogue, as `YAMNet` tells it.
fn sound_class() -> Value {
    json!({"category": "dialogue", "labels": ["Speech", "Conversation"], "model": "yamnet/1"})
}

/// Beats at 120 a minute, four to a bar.
fn beats() -> Value {
    json!({"digest": digest('b'), "bpm": 120.0, "meter": 4, "model": "beat_this/1"})
}

/// A Super Scale of twice the size, its Sharpness and Noise Reduction at Medium.
fn super_scale() -> Value {
    json!({"factor": 2, "sharpness": 0.5, "noise": 0.5})
}

/// The file that the Super Scale of m1 made.
fn scaled() -> Value {
    json!({
        "path": "C:/projects/talk/generated/m1-x2.mov",
        "width": 3840,
        "height": 2160,
        "codec": "prores",
        "digest_of_source": digest('0'),
        "settings": "c".repeat(32),
    })
}

/// The motion of a clip that Speed Warp draws, of large motion.
fn motion() -> Value {
    json!({"estimation": "speed_warp_better", "range": "large"})
}

/// The sound by models of a clip: Voice Isolation at 60.
fn voice_isolation() -> Value {
    json!({"voice_isolation": {"on": true, "amount": 60.0, "strong": false}})
}

/// Subtitle settings that are not the defaults.
fn settings() -> Value {
    json!({
        "max_line": 42,
        "min_duration_ms": 1000,
        "max_per_second": 20,
        "lines": 2,
        "gap_frames": 2,
        "language": "en",
    })
}

/// A style of subtitles within every bound, with an outline, a box and Word Highlight.
fn caption_style() -> Value {
    json!({
        "size": 0.05,
        "color": "#ffffffff",
        "highlight": "#ffcc00ff",
        "outline": {"color": "#000000ff", "width": 0.1},
        "background": {"color": "#00000080", "padding": 0.2, "radius": 0.1},
        "x": 0.5,
        "y": 0.9,
        "align": "center",
        "animation": "word_highlight",
    })
}

/// The settings of a Smooth Cut that are not those of a new one.
fn smooth() -> Value {
    json!({"mode": "faster", "speed_warp": false})
}

/// A smart bin with no id, of the media whose transcript says budget, or in which Ada is seen.
fn interviews() -> Value {
    json!({
        "id": "",
        "name": "Interviews",
        "rules": [
            {"field": "transcript", "test": "contains", "value": "budget"},
            {"field": "people", "test": "is", "value": "Ada"},
        ],
    })
}

/// A smart bin with no id, of the media longer than a minute, of any of its rules.
fn long_takes() -> Value {
    json!({
        "id": "",
        "name": "Long takes",
        "all": false,
        "rules": [{"field": "duration", "test": "above", "value": "60"}],
    })
}

// ---------------------------------------------------------------------------------------------
// The projects that they are given to
// ---------------------------------------------------------------------------------------------

/// The sample with a track of subtitles `S1` that shows `q3`, "hello world", over the frames 10
/// to 59 of `t1`, with the words of [`hello_world`] where `with_words`; `next_id` is 4.
fn with_subtitles(with_words: bool) -> Project {
    let mut project = Project::sample();
    let mut subtitles = Track::new("", TrackKind::Subtitle);
    subtitles.language = "en".into();
    let mut cue = json!({"id": "", "start": 10, "length": 50, "text": "hello world"});
    if with_words {
        cue["words"] = hello_world();
    }
    for change in [
        Op::AddTrack {
            timeline: "t1".into(),
            track: subtitles,
            index: None,
        },
        op(json!({"op": "add_cue", "timeline": "t1", "track": "S1", "cue": cue})),
    ] {
        apply(&mut project, change).unwrap();
    }
    project
}

/// [`with_subtitles`] with the words of its subtitle.
fn subtitled() -> Project {
    with_subtitles(true)
}

/// [`with_subtitles`] without words, and `c4` after `c1` on V1 (the frames 100 to 199, from 4
/// seconds into m1) with a dissolve `x5` of 10 frames about their cut: nothing of it is of the
/// AI features; `next_id` is 6.
fn plain() -> Project {
    let mut project = with_subtitles(false);
    let from = Time {
        ticks: 4 * 15360,
        scale: 15360,
    };
    for change in [
        Op::InsertClip {
            timeline: "t1".into(),
            track: "V1".into(),
            clip: Clip::of_media("", "m1", from, 100, 100),
        },
        op(json!({
            "op": "add_transition", "timeline": "t1", "track": "V1",
            "transition": {
                "id": "", "kind": "dissolve", "left": "c1", "right": "c4", "length": 10,
                "align": "center",
            },
        })),
    ] {
        apply(&mut project, change).unwrap();
    }
    project
}

/// The sample with the speakers of [`speakers`] and the people of [`people`].
fn with_people() -> Project {
    let mut project = Project::sample();
    let change = json!({"op": "set_project_ai", "speakers": speakers(), "people": people()});
    apply(&mut project, op(change)).unwrap();
    project
}

/// [`with_people`] with m1 naming Ada, who is seen in it.
fn seen() -> Project {
    let mut project = with_people();
    let change = json!({"op": "set_media_ai", "id": "m1", "people": [ADA]});
    apply(&mut project, op(change)).unwrap();
    project
}

/// [`subtitled`] with the speakers and the people of [`speakers`] and [`people`], m1 naming Ada,
/// the smart bin `f4`, a style of the subtitles of S1, A1 a track of dialogue, and the motion of
/// `c1`.
fn full() -> Project {
    let mut project = subtitled();
    for change in [
        json!({"op": "set_project_ai", "speakers": speakers(), "people": people()}),
        json!({"op": "set_media_ai", "id": "m1", "people": [ADA]}),
        json!({"op": "add_smart_bin", "bin": interviews()}),
        json!({"op": "set_track_ai", "timeline": "t1", "track": "S1", "caption_style": caption_style()}),
        json!({"op": "set_track_ai", "timeline": "t1", "track": "A1", "category": "dialogue"}),
        json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c1", "motion": motion()}),
    ] {
        apply(&mut project, op(change)).unwrap();
    }
    project
}

/// Media `id` copied from m1: a still of 600 by 400 pixels, with no sound.
fn still(id: &str) -> Media {
    let mut media = Media::clone(&Project::sample().media[0]);
    media.id = id.into();
    media.name = format!("{id}.jpg");
    media.path = format!("C:/photos/{id}.jpg");
    media.facts.audio = None;
    let video = media.facts.video.as_mut().expect("m1 has a picture");
    video.still = true;
    (video.width, video.height) = (600, 400);
    video.codec = "mjpeg".into();
    media
}

/// Media `id` copied from m1, of its sound alone.
fn sound_only(id: &str) -> Media {
    let mut media = Media::clone(&Project::sample().media[0]);
    media.id = id.into();
    media.name = format!("{id}.wav");
    media.path = format!("C:/media/{id}.wav");
    media.facts.video = None;
    media
}

/// The sample with the still m5 and `p10`, a photo of it that nothing is set of; `next_id` is
/// 20.
fn studio() -> Project {
    let mut project = Project::sample();
    project.media.push(still("m5").into());
    project.photos.push(Photo::new("p10", "m5").into());
    project.next_id = 20;
    project
}

/// A corrector `id` whose Motion Effects denoise the picture of its clip by `UltraNR`.
fn denoising_node(id: &str) -> Node {
    let mut node = Node::corrector(id);
    let NodeKind::Corrector(corrector) = &mut node.kind else {
        unreachable!("a corrector is made as one")
    };
    corrector.motion = Some(
        serde_json::from_value(json!({"spatial": {"mode": "ultra", "luma": 40.0, "chroma": 40.0}}))
            .unwrap(),
    );
    node
}

/// A grade of one corrector `nr`, between the source and the output, as [`denoising_node`]
/// makes it.
fn denoising() -> Grade {
    Grade {
        nodes: vec![denoising_node("nr")],
        links: vec![Link::rgb("source", "nr"), Link::rgb("nr", "output")],
    }
}

/// A grade of one corrector `mm`, between the source and the output, whose Magic Mask is of one
/// object clicked on once.
fn masked() -> Grade {
    let mut node = Node::corrector("mm");
    let NodeKind::Corrector(corrector) = &mut node.kind else {
        unreachable!("a corrector is made as one")
    };
    corrector.magic_mask = Some(
        serde_json::from_value(json!({
            "objects": [{"id": "o1", "clicks": [{"frame": 0, "x": 0.5, "y": 0.5, "add": true}]}],
        }))
        .unwrap(),
    );
    Grade {
        nodes: vec![node],
        links: vec![Link::rgb("source", "mm"), Link::rgb("mm", "output")],
    }
}

/// The subtitles of `t1`, of every track, in the order of their tracks and of their starts.
fn cues(project: &Project) -> Vec<Cue> {
    project.timelines[0]
        .tracks
        .iter()
        .flat_map(|track| track.cues.iter().cloned())
        .collect()
}

/// The subtitle `id` of `t1`.
fn cue(project: &Project, id: &str) -> Cue {
    cues(project)
        .into_iter()
        .find(|cue| cue.id == id)
        .unwrap_or_else(|| panic!("no subtitle {id}"))
}

/// The track `id` of `t1`, as it is written.
fn written_track(project: &Project, id: &str) -> Value {
    let track = project.timelines[0]
        .tracks
        .iter()
        .find(|track| track.id == id)
        .unwrap_or_else(|| panic!("no track {id}"));
    serde_json::to_value(track).unwrap()
}

/// The clip `id` of `t1`, as it is written.
fn written_clip(project: &Project, id: &str) -> Value {
    let clip = project.timelines[0]
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|clip| clip.id == id)
        .unwrap_or_else(|| panic!("no clip {id}"));
    serde_json::to_value(clip).unwrap()
}

/// The transition `id` of `t1`, as it is written.
fn written_transition(project: &Project, id: &str) -> Value {
    let transition = project.timelines[0]
        .tracks
        .iter()
        .flat_map(|track| &track.transitions)
        .find(|transition| transition.id == id)
        .unwrap_or_else(|| panic!("no transition {id}"));
    serde_json::to_value(transition).unwrap()
}

// ---------------------------------------------------------------------------------------------
// What media holds
// ---------------------------------------------------------------------------------------------

#[test]
fn set_media_ai_sets_each_part_that_it_is_given_and_its_inverse_gives_back_what_was_there() {
    let mut project = with_people();
    let all = json!({
        "op": "set_media_ai", "id": "m1", "transcript": transcript(), "people": [ADA],
        "sound": sound_class(), "beats": beats(), "super_scale": super_scale(),
        "scaled": scaled(),
    });
    let (done, inverse) = applied(&mut project, op(all.clone()));
    assert_eq!(done, op(all));
    assert_eq!(
        inverse,
        op(json!({
            "op": "set_media_ai", "id": "m1", "transcript": null, "people": [], "sound": null,
            "beats": null, "super_scale": null, "scaled": null,
        }))
    );
    assert_eq!(
        serde_json::to_value(&project.media[0].ai).unwrap(),
        json!({
            "transcript": transcript(), "people": [ADA], "sound": sound_class(),
            "beats": beats(), "super_scale": super_scale(), "scaled": scaled(),
        })
    );
    // What is left out stays as it is, and null takes a part away.
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "set_media_ai", "id": "m1", "transcript": null, "beats": null})),
    );
    assert_eq!(
        inverse,
        op(json!({
            "op": "set_media_ai", "id": "m1", "transcript": transcript(), "beats": beats(),
        }))
    );
    let written = serde_json::to_value(&project.media[0].ai).unwrap();
    assert_eq!(written["people"], json!([ADA]));
    assert_eq!(written.get("transcript"), None);
    assert_eq!(written.get("beats"), None);
    // Where the scaled file lies is the engine's to check: the model takes any absolute path.
    let elsewhere = json!({"op": "set_media_ai", "id": "m1", "scaled": {
        "path": "D:/elsewhere/m1.mov", "width": 3840, "height": 2160, "codec": "prores",
        "digest_of_source": digest('0'), "settings": "d".repeat(32),
    }});
    applied(&mut project, op(elsewhere));
}

#[test]
fn set_media_ai_refuses_what_is_not_there_people_not_named_or_named_twice_and_parts_out_of_their_bounds(
) {
    let mut project = with_people();
    project.media.push(still("m5").into());
    project.media.push(sound_only("m6").into());
    project.next_id = 10;
    let set = |media: &str, part: &str, value: Value| {
        let mut change = json!({"op": "set_media_ai", "id": media});
        change[part] = value;
        change
    };
    let mut unhashed = transcript();
    unhashed["digest"] = json!("x");
    let relative = json!({
        "path": "generated/m1-x2.mov", "width": 3840, "height": 2160, "codec": "prores",
        "digest_of_source": digest('0'), "settings": "c".repeat(32),
    });
    for (change, error) in [
        (set("m9", "people", json!([])), missing("media", "m9")),
        (
            set("m1", "people", json!(["pe-ffffffff"])),
            missing("person", "pe-ffffffff"),
        ),
        (set("m1", "people", json!([GUEST])), out("people")),
        (set("m1", "people", json!([ADA, ADA])), out("people")),
        (set("m1", "transcript", unhashed), out("transcript")),
        (
            set(
                "m1",
                "sound",
                json!({"category": "music", "labels": ["a", "b", "c", "d", "e", "f"], "model": "yamnet/1"}),
            ),
            out("sound_class"),
        ),
        (
            set(
                "m1",
                "beats",
                json!({"digest": digest('b'), "bpm": 10.0, "meter": 4, "model": "dsp/1"}),
            ),
            out("beats"),
        ),
        (
            set(
                "m1",
                "super_scale",
                json!({"factor": 5, "sharpness": 0.5, "noise": 0.5}),
            ),
            out("super_scale"),
        ),
        (
            set(
                "m1",
                "super_scale",
                json!({"factor": 2, "sharpness": 0.3, "noise": 0.5}),
            ),
            out("super_scale"),
        ),
        (set("m5", "super_scale", super_scale()), out("super_scale")),
        (set("m6", "super_scale", super_scale()), out("super_scale")),
        (set("m1", "scaled", relative), out("scaled")),
    ] {
        let text = change.to_string();
        assert_eq!(refused(&project, op(change)), error, "{text}");
    }
    // Enhanced takes any Sharpness and Noise Reduction from 0 to 1.
    let enhanced = json!({"factor": 3, "enhanced": true, "sharpness": 0.3, "noise": 0.7});
    applied(&mut project, op(set("m1", "super_scale", enhanced)));
}

// ---------------------------------------------------------------------------------------------
// What a clip sets
// ---------------------------------------------------------------------------------------------

#[test]
fn set_clip_ai_sets_the_motion_of_a_clip_of_picture_and_the_sound_of_a_clip_by_models() {
    let mut project = Project::sample();
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c1", "motion": motion()})),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c1", "motion": null}))
    );
    assert_eq!(
        written_clip(&project, "c1")["ai"],
        json!({"motion": motion()})
    );
    let (_, inverse) = applied(
        &mut project,
        op(json!({
            "op": "set_clip_ai", "timeline": "t1", "clip": "c2", "sound": voice_isolation(),
        })),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c2", "sound": null}))
    );
    assert_eq!(
        written_clip(&project, "c2")["ai"],
        json!({"sound": voice_isolation()})
    );
    // A clip that sets nothing of them any more is written without them.
    applied(
        &mut project,
        op(json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c1", "motion": null})),
    );
    assert_eq!(written_clip(&project, "c1").get("ai"), None);
}

#[test]
fn set_clip_ai_refuses_motion_on_a_clip_of_sound_sound_out_of_its_bounds_and_a_clip_not_there() {
    let project = Project::sample();
    for (change, error) in [
        (
            json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c2", "motion": motion()}),
            out("motion"),
        ),
        (
            json!({
                "op": "set_clip_ai", "timeline": "t1", "clip": "c2",
                "sound": {"voice_isolation": {"amount": 200.0}},
            }),
            out("sound_ai"),
        ),
        (
            json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c9", "motion": null}),
            missing("clip", "c9"),
        ),
        (
            json!({"op": "set_clip_ai", "timeline": "t9", "clip": "c1", "motion": null}),
            missing("timeline", "t9"),
        ),
    ] {
        let text = change.to_string();
        assert_eq!(refused(&project, op(change)), error, "{text}");
    }
}

// ---------------------------------------------------------------------------------------------
// What the project holds: speakers, people and its settings
// ---------------------------------------------------------------------------------------------

#[test]
fn set_project_ai_sets_each_part_whole_and_its_inverse_gives_back_what_the_project_held() {
    let mut project = Project::sample();
    let all = json!({
        "speakers": speakers(),
        "voices": digest('c'),
        "people": people(),
        "faces": digest('d'),
        "subtitles": settings(),
        "speaker_detection": true,
        "auto_bins": {"people": true, "sound": true},
        "frame_interpolation": {"motion": "enhanced_better", "range": "large"},
        "output_super_scale": {"mode": "auto", "sharpness": 0.5, "noise": 0.5},
    });
    let mut change = all.clone();
    change["op"] = json!("set_project_ai");
    let (_, inverse) = applied(&mut project, op(change));
    assert_eq!(serde_json::to_value(&project.ai).unwrap(), all);
    assert_eq!(
        inverse,
        op(json!({
            "op": "set_project_ai", "speakers": [], "voices": null, "people": [], "faces": null,
            "subtitles": {
                "max_line": 60, "min_duration_ms": 3000, "max_per_second": 30, "lines": 1,
                "gap_frames": 0,
            },
            "speaker_detection": false, "auto_bins": {}, "frame_interpolation": {},
            "output_super_scale": null,
        }))
    );
    // A list is set whole: the speakers given are all that the project then has.
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "set_project_ai", "speakers": [{"id": SECOND, "name": "Guest"}]})),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_project_ai", "speakers": speakers()}))
    );
    assert_eq!(
        serde_json::to_value(&project.ai).unwrap()["speakers"],
        json!([{"id": SECOND, "name": "Guest"}])
    );
}

#[test]
fn set_project_ai_refuses_an_id_twice_or_of_a_dollar_and_parts_out_of_their_bounds() {
    let project = seen();
    for (change, error) in [
        (
            json!({"op": "set_project_ai", "speakers": [{"id": HOST}, {"id": HOST, "name": "Again"}]}),
            OpError::Taken {
                what: "speaker",
                id: HOST.into(),
            },
        ),
        (
            json!({"op": "set_project_ai", "speakers": [{"id": "$x"}]}),
            OpError::Dollar { id: "$x".into() },
        ),
        (
            json!({"op": "set_project_ai", "speakers": [{"id": "s".repeat(65)}]}),
            out("speaker"),
        ),
        (
            json!({"op": "set_project_ai", "people": [{"id": ADA, "name": "Ada"}, {"id": ADA, "name": "Ada"}]}),
            OpError::Taken {
                what: "person",
                id: ADA.into(),
            },
        ),
        (
            json!({"op": "set_project_ai", "voices": "abc"}),
            out("voices"),
        ),
        (
            json!({"op": "set_project_ai", "faces": "A".repeat(64)}),
            out("faces"),
        ),
        (
            json!({"op": "set_project_ai", "subtitles": {"lines": 3}}),
            out("subtitle_settings"),
        ),
        (
            json!({"op": "set_project_ai", "output_super_scale": {"mode": "x2", "sharpness": 0.3, "noise": 0.5}}),
            out("super_scale"),
        ),
    ] {
        let text = change.to_string();
        assert_eq!(refused(&project, op(change)), error, "{text}");
    }
}

#[test]
fn a_person_that_media_names_is_neither_taken_away_nor_left_unnamed() {
    let mut project = seen();
    let in_use = OpError::InUse {
        what: "person",
        id: ADA.into(),
        by: "m1".into(),
    };
    for change in [
        json!({"op": "set_project_ai", "people": [{"id": GUEST}]}),
        json!({"op": "set_project_ai", "people": [{"id": ADA}, {"id": GUEST}]}),
        json!({"op": "set_person", "id": ADA, "name": ""}),
    ] {
        let text = change.to_string();
        assert_eq!(refused(&project, op(change)), in_use, "{text}");
    }
    // Her role may change, and the people whom no media names may go.
    applied(
        &mut project,
        op(json!({"op": "set_person", "id": ADA, "role": "Lead"})),
    );
    applied(
        &mut project,
        op(json!({"op": "set_project_ai", "people": [{"id": ADA, "name": "Ada"}]})),
    );
    // Once no media names her, she may go too.
    applied(
        &mut project,
        op(json!({"op": "set_media_ai", "id": "m1", "people": []})),
    );
    applied(
        &mut project,
        op(json!({"op": "set_project_ai", "people": []})),
    );
    assert_eq!(
        serde_json::to_value(&project.ai).unwrap().get("people"),
        None
    );
}

#[test]
fn set_speaker_names_a_speaker_and_set_person_names_a_person_or_sets_their_role() {
    let mut project = with_people();
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "set_speaker", "id": SECOND, "name": "Guest"})),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_speaker", "id": SECOND, "name": ""}))
    );
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "set_person", "id": GUEST, "name": "Grace", "role": "Guest"})),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_person", "id": GUEST, "name": "", "role": ""}))
    );
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "set_person", "id": ADA, "role": "Lead"})),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_person", "id": ADA, "role": "Host"}))
    );
    let written = serde_json::to_value(&project.ai).unwrap();
    assert_eq!(
        written["people"],
        json!([
            {"id": ADA, "name": "Ada", "role": "Lead"},
            {"id": GUEST, "name": "Grace", "role": "Guest"},
        ])
    );
    assert_eq!(
        written["speakers"],
        json!([{"id": HOST, "name": "Host"}, {"id": SECOND, "name": "Guest"}])
    );
    for (change, error) in [
        (
            json!({"op": "set_speaker", "id": "sp-ffffffff", "name": "Nobody"}),
            missing("speaker", "sp-ffffffff"),
        ),
        (
            json!({"op": "set_speaker", "id": HOST, "name": "x".repeat(101)}),
            out("speaker"),
        ),
        (
            json!({"op": "set_person", "id": "pe-ffffffff", "name": "Nobody"}),
            missing("person", "pe-ffffffff"),
        ),
        (
            json!({"op": "set_person", "id": GUEST, "role": "x".repeat(101)}),
            out("person"),
        ),
    ] {
        let text = change.to_string();
        assert_eq!(refused(&project, op(change)), error, "{text}");
    }
}

// ---------------------------------------------------------------------------------------------
// Smart bins
// ---------------------------------------------------------------------------------------------

#[test]
fn add_smart_bin_gives_a_bin_without_an_id_f_and_the_next_number_and_is_done_with_it() {
    let mut project = Project::sample();
    assert_eq!(project.next_id, 3);
    let (done, inverse) = applied(
        &mut project,
        op(json!({"op": "add_smart_bin", "bin": interviews()})),
    );
    let mut made = interviews();
    made["id"] = json!("f3");
    assert_eq!(
        done,
        op(json!({"op": "add_smart_bin", "bin": made, "index": 0}))
    );
    assert_eq!(inverse, op(json!({"op": "remove_smart_bin", "id": "f3"})));
    assert_eq!(project.next_id, 4);
    // One put first is given the next number, and one with an id of its own keeps it.
    let (done, _) = applied(
        &mut project,
        op(json!({"op": "add_smart_bin", "bin": long_takes(), "index": 0})),
    );
    let mut made = long_takes();
    made["id"] = json!("f4");
    assert_eq!(
        done,
        op(json!({"op": "add_smart_bin", "bin": made, "index": 0}))
    );
    let mut picks = interviews();
    picks["id"] = json!("picks");
    let (done, _) = applied(
        &mut project,
        op(json!({"op": "add_smart_bin", "bin": picks})),
    );
    assert_eq!(
        done,
        op(json!({"op": "add_smart_bin", "bin": picks, "index": 2}))
    );
    let ids: Vec<&str> = project
        .ai
        .smart_bins
        .iter()
        .map(|bin| bin.id.as_str())
        .collect();
    assert_eq!(ids, ["f4", "f3", "picks"]);
    assert_eq!(project.next_id, 5);
}

#[test]
fn add_smart_bin_refuses_an_id_that_another_has_or_that_the_engine_has_not_made_and_a_place_past_the_end(
) {
    let mut project = Project::sample();
    apply(
        &mut project,
        op(json!({"op": "add_smart_bin", "bin": interviews()})),
    )
    .unwrap();
    let with_id = |id: &str| {
        let mut bin = interviews();
        bin["id"] = json!(id);
        json!({"op": "add_smart_bin", "bin": bin})
    };
    let mut nameless = interviews();
    nameless["name"] = json!("");
    let mut ruleless = interviews();
    ruleless["rules"] = json!([]);
    for (change, error) in [
        (
            with_id("f3"),
            OpError::Taken {
                what: "smart_bin",
                id: "f3".into(),
            },
        ),
        (with_id("f9"), OpError::Reserved { id: "f9".into() }),
        (with_id("$bin"), OpError::Dollar { id: "$bin".into() }),
        (
            json!({"op": "add_smart_bin", "bin": interviews(), "index": 2}),
            OpError::OutOfList { at: 2, len: 1 },
        ),
        (
            json!({"op": "add_smart_bin", "bin": nameless}),
            out("smart_bin"),
        ),
        (
            json!({"op": "add_smart_bin", "bin": ruleless}),
            out("smart_bin"),
        ),
    ] {
        let text = change.to_string();
        assert_eq!(refused(&project, op(change)), error, "{text}");
    }
    // An id of the engine's below `next_id` that no smart bin holds is kept: the engine never
    // makes that number again.
    let (done, _) = applied(&mut project, op(with_id("f1")));
    let Op::AddSmartBin { bin, .. } = done else {
        panic!("{done:?}")
    };
    assert_eq!(bin.id, "f1");
}

#[test]
fn remove_smart_bin_takes_a_bin_away_and_its_inverse_puts_it_back_whole_where_it_was() {
    let mut project = Project::sample();
    for bin in [interviews(), long_takes()] {
        apply(&mut project, op(json!({"op": "add_smart_bin", "bin": bin}))).unwrap();
    }
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "remove_smart_bin", "id": "f3"})),
    );
    let mut made = interviews();
    made["id"] = json!("f3");
    assert_eq!(
        inverse,
        op(json!({"op": "add_smart_bin", "bin": made, "index": 0}))
    );
    let ids: Vec<&str> = project
        .ai
        .smart_bins
        .iter()
        .map(|bin| bin.id.as_str())
        .collect();
    assert_eq!(ids, ["f4"]);
    assert_eq!(
        refused(&project, op(json!({"op": "remove_smart_bin", "id": "f3"}))),
        missing("smart_bin", "f3")
    );
}

#[test]
fn set_smart_bin_sets_its_name_whether_every_rule_or_any_must_hold_and_its_rules() {
    let mut project = Project::sample();
    apply(
        &mut project,
        op(json!({"op": "add_smart_bin", "bin": interviews()})),
    )
    .unwrap();
    let rules = json!([{"field": "duration", "test": "above", "value": "60"}]);
    let (_, inverse) = applied(
        &mut project,
        op(json!({
            "op": "set_smart_bin", "id": "f3", "name": "Talks", "all": false, "rules": rules,
        })),
    );
    let old_rules = interviews()["rules"].clone();
    assert_eq!(
        inverse,
        op(json!({
            "op": "set_smart_bin", "id": "f3", "name": "Interviews", "all": true,
            "rules": old_rules,
        }))
    );
    assert_eq!(
        serde_json::to_value(&project.ai).unwrap()["smart_bins"],
        json!([{"id": "f3", "name": "Talks", "all": false, "rules": rules}])
    );
    for (change, error) in [
        (
            json!({"op": "set_smart_bin", "id": "f9", "name": "None"}),
            missing("smart_bin", "f9"),
        ),
        (
            json!({"op": "set_smart_bin", "id": "f3", "name": ""}),
            out("smart_bin"),
        ),
        (
            json!({"op": "set_smart_bin", "id": "f3", "rules": []}),
            out("smart_bin"),
        ),
    ] {
        let text = change.to_string();
        assert_eq!(refused(&project, op(change)), error, "{text}");
    }
}

#[test]
fn a_project_read_with_a_smart_bin_that_the_engine_made_gives_later_ids_numbers_above_it() {
    let mut value = serde_json::to_value(Project::sample()).unwrap();
    let mut bin = interviews();
    bin["id"] = json!("f50");
    value["ai"] = json!({"smart_bins": [bin]});
    let project = Project::from_value(value.clone()).unwrap();
    assert_eq!(project.next_id, 51);
    // Two smart bins of one id are not read.
    value["ai"] = json!({"smart_bins": [bin, bin]});
    assert_eq!(
        invalid(value),
        Invalid {
            what: "project",
            id: String::new(),
            error: OpError::Taken {
                what: "smart_bin",
                id: "f50".into(),
            },
        }
    );
}

// ---------------------------------------------------------------------------------------------
// What a track sets
// ---------------------------------------------------------------------------------------------

#[test]
fn set_track_ai_sets_the_style_of_a_track_of_subtitles_and_the_category_of_a_track_of_sound() {
    let mut project = subtitled();
    let (_, inverse) = applied(
        &mut project,
        op(json!({
            "op": "set_track_ai", "timeline": "t1", "track": "S1",
            "caption_style": caption_style(),
        })),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_track_ai", "timeline": "t1", "track": "S1", "caption_style": null}))
    );
    assert_eq!(
        written_track(&project, "S1")["caption_style"],
        caption_style()
    );
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "set_track_ai", "timeline": "t1", "track": "A1", "category": "dialogue"})),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_track_ai", "timeline": "t1", "track": "A1", "category": null}))
    );
    assert_eq!(written_track(&project, "A1")["category"], json!("dialogue"));
    // A track of plain subtitles again is written without a style.
    applied(
        &mut project,
        op(json!({"op": "set_track_ai", "timeline": "t1", "track": "S1", "caption_style": null})),
    );
    assert_eq!(written_track(&project, "S1").get("caption_style"), None);
}

#[test]
fn set_track_ai_refuses_either_part_on_a_track_of_another_kind_even_as_null_and_a_style_out_of_its_bounds(
) {
    let project = subtitled();
    let set = |track: &str, part: &str, value: Value| {
        let mut change = json!({"op": "set_track_ai", "timeline": "t1", "track": track});
        change[part] = value;
        change
    };
    let mut large = caption_style();
    large["size"] = json!(0.5);
    for (change, error) in [
        (set("A1", "caption_style", caption_style()), out("track_ai")),
        (set("V1", "caption_style", Value::Null), out("track_ai")),
        (set("S1", "category", json!("music")), out("track_ai")),
        (set("V1", "category", Value::Null), out("track_ai")),
        (set("S1", "caption_style", large), out("caption_style")),
        (
            set("S9", "category", json!("music")),
            missing("track", "S9"),
        ),
    ] {
        let text = change.to_string();
        assert_eq!(refused(&project, op(change)), error, "{text}");
    }
}

// ---------------------------------------------------------------------------------------------
// Changes of nothing
// ---------------------------------------------------------------------------------------------

#[test]
fn the_set_operations_of_the_ai_features_that_change_nothing_make_no_step() {
    let project = full();
    for change in [
        json!({"op": "set_media_ai", "id": "m1"}),
        json!({"op": "set_media_ai", "id": "m1", "people": [ADA], "transcript": null}),
        json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c1", "motion": motion()}),
        json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c2", "sound": null}),
        json!({"op": "set_project_ai"}),
        json!({"op": "set_project_ai", "speakers": speakers(), "voices": null, "speaker_detection": false}),
        json!({"op": "set_speaker", "id": HOST, "name": "Host"}),
        json!({"op": "set_person", "id": ADA, "name": "Ada", "role": "Host"}),
        json!({"op": "set_person", "id": GUEST}),
        json!({"op": "set_smart_bin", "id": "f4", "all": true}),
        json!({"op": "set_smart_bin", "id": "f4"}),
        json!({"op": "set_track_ai", "timeline": "t1", "track": "S1", "caption_style": caption_style()}),
        json!({"op": "set_track_ai", "timeline": "t1", "track": "A1", "category": "dialogue"}),
        json!({"op": "set_track_ai", "timeline": "t1", "track": "V1"}),
    ] {
        no_step(&project, op(change));
    }
    // One that changes something is a step.
    let mut history = History::new(project);
    let change = op(json!({"op": "set_person", "id": ADA, "role": "Lead"}));
    history
        .change(vec![Change::Op(change)], "test", |change, _| change)
        .unwrap();
    assert!(history.can_undo());
}

// ---------------------------------------------------------------------------------------------
// Smooth Cuts
// ---------------------------------------------------------------------------------------------

#[test]
fn set_transition_makes_a_smooth_cut_with_its_settings_and_null_takes_them_away() {
    let mut project = plain();
    let (_, inverse) = applied(
        &mut project,
        op(json!({
            "op": "set_transition", "timeline": "t1", "id": "x5", "kind": "smooth_cut",
            "smooth": smooth(),
        })),
    );
    assert_eq!(
        inverse,
        op(json!({
            "op": "set_transition", "timeline": "t1", "id": "x5", "kind": "dissolve",
            "smooth": null,
        }))
    );
    let written = written_transition(&project, "x5");
    assert_eq!(written["kind"], json!("smooth_cut"));
    assert_eq!(written["smooth"], smooth());
    // Without settings of its own, a Smooth Cut reads those of a new one.
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "set_transition", "timeline": "t1", "id": "x5", "smooth": null})),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_transition", "timeline": "t1", "id": "x5", "smooth": smooth()}))
    );
    let written = written_transition(&project, "x5");
    assert_eq!(written["kind"], json!("smooth_cut"));
    assert_eq!(written.get("smooth"), None);
}

#[test]
fn the_settings_of_a_smooth_cut_are_refused_on_a_transition_of_another_kind() {
    let mut project = plain();
    let dissolve =
        json!({"op": "set_transition", "timeline": "t1", "id": "x5", "smooth": smooth()});
    assert_eq!(refused(&project, op(dissolve)), out("smooth"));
    applied(
        &mut project,
        op(json!({
            "op": "set_transition", "timeline": "t1", "id": "x5", "kind": "smooth_cut",
            "smooth": smooth(),
        })),
    );
    // A Smooth Cut made a dissolve again gives up its settings with it.
    let kept = json!({"op": "set_transition", "timeline": "t1", "id": "x5", "kind": "dissolve"});
    assert_eq!(refused(&project, op(kept)), out("smooth"));
    applied(
        &mut project,
        op(json!({
            "op": "set_transition", "timeline": "t1", "id": "x5", "kind": "dissolve",
            "smooth": null,
        })),
    );
}

// ---------------------------------------------------------------------------------------------
// The words of subtitles
// ---------------------------------------------------------------------------------------------

#[test]
fn add_cue_keeps_the_words_of_a_subtitle_and_refuses_words_that_are_not_within_it() {
    let again = |words: Value| {
        json!({
            "op": "add_cue", "timeline": "t1", "track": "S1",
            "cue": {"id": "", "start": 70, "length": 20, "text": "again", "words": words},
        })
    };
    let said = json!([{"from": 0, "to": 5, "at": 0, "length": 20}]);
    let mut project = subtitled();
    let (done, inverse) = applied(&mut project, op(again(said.clone())));
    assert_eq!(
        done,
        op(json!({
            "op": "add_cue", "timeline": "t1", "track": "S1",
            "cue": {"id": "q4", "start": 70, "length": 20, "text": "again", "words": said},
        }))
    );
    assert_eq!(
        inverse,
        op(json!({"op": "remove_cue", "timeline": "t1", "id": "q4"}))
    );
    assert_eq!(
        serde_json::to_value(cue(&project, "q4").words).unwrap(),
        said
    );
    let fresh = subtitled();
    for words in [
        // Past the end of the text, of 5 characters.
        json!([{"from": 0, "to": 6, "at": 0, "length": 20}]),
        // Past the end of the subtitle, of 20 frames.
        json!([{"from": 0, "to": 5, "at": 10, "length": 11}]),
        // Over the word before it.
        json!([{"from": 0, "to": 3, "at": 0, "length": 5}, {"from": 2, "to": 5, "at": 5, "length": 5}]),
        // Of no character.
        json!([{"from": 2, "to": 2, "at": 0, "length": 5}]),
        // Before the first frame of the subtitle.
        json!([{"from": 0, "to": 5, "at": -1, "length": 5}]),
    ] {
        let text = words.to_string();
        assert_eq!(refused(&fresh, op(again(words))), out("words"), "{text}");
    }
}

#[test]
fn set_cue_of_the_text_the_start_or_the_length_without_words_takes_them_away_and_its_inverse_gives_them_back(
) {
    for (change, back) in [
        (
            json!({"op": "set_cue", "timeline": "t1", "id": "q3", "text": "hello there"}),
            json!({
                "op": "set_cue", "timeline": "t1", "id": "q3", "text": "hello world",
                "words": hello_world(),
            }),
        ),
        (
            json!({"op": "set_cue", "timeline": "t1", "id": "q3", "start": 70}),
            json!({
                "op": "set_cue", "timeline": "t1", "id": "q3", "start": 10,
                "words": hello_world(),
            }),
        ),
        // "world" would end after the 40 frames: the words go, so it is not refused.
        (
            json!({"op": "set_cue", "timeline": "t1", "id": "q3", "length": 40}),
            json!({
                "op": "set_cue", "timeline": "t1", "id": "q3", "length": 50,
                "words": hello_world(),
            }),
        ),
    ] {
        let mut project = subtitled();
        let text = change.to_string();
        let (done, inverse) = applied(&mut project, op(change.clone()));
        assert_eq!(done, op(change), "{text}");
        assert_eq!(inverse, op(back), "{text}");
        assert_eq!(cue(&project, "q3").words, [] as [CueWord; 0], "{text}");
    }
}

#[test]
fn set_cue_with_words_sets_them_and_a_subtitle_without_words_is_given_back_without_them() {
    let mut project = subtitled();
    let fitted = json!([
        {"from": 0, "to": 5, "at": 0, "length": 20},
        {"from": 6, "to": 11, "at": 20, "length": 20},
    ]);
    let (_, inverse) = applied(
        &mut project,
        op(json!({
            "op": "set_cue", "timeline": "t1", "id": "q3", "length": 40, "words": fitted,
        })),
    );
    assert_eq!(
        inverse,
        op(json!({
            "op": "set_cue", "timeline": "t1", "id": "q3", "length": 50,
            "words": hello_world(),
        }))
    );
    assert_eq!(
        serde_json::to_value(cue(&project, "q3").words).unwrap(),
        fitted
    );
    // Words given alone are set alone, and none takes them away.
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "set_cue", "timeline": "t1", "id": "q3", "words": []})),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_cue", "timeline": "t1", "id": "q3", "words": fitted}))
    );
    let (_, inverse) = applied(
        &mut project,
        op(json!({"op": "set_cue", "timeline": "t1", "id": "q3", "text": "hi"})),
    );
    assert_eq!(
        inverse,
        op(json!({"op": "set_cue", "timeline": "t1", "id": "q3", "text": "hello world"}))
    );
    // A place given with an empty list of words is done as one given with none.
    let mut project = subtitled();
    let (done, inverse) = applied(
        &mut project,
        op(json!({"op": "set_cue", "timeline": "t1", "id": "q3", "start": 70, "words": []})),
    );
    assert_eq!(
        done,
        op(json!({"op": "set_cue", "timeline": "t1", "id": "q3", "start": 70}))
    );
    assert_eq!(
        inverse,
        op(json!({
            "op": "set_cue", "timeline": "t1", "id": "q3", "start": 10,
            "words": hello_world(),
        }))
    );
    let fresh = subtitled();
    for change in [
        json!({"op": "set_cue", "timeline": "t1", "id": "q3", "words": [{"from": 0, "to": 12, "at": 0, "length": 10}]}),
        json!({"op": "set_cue", "timeline": "t1", "id": "q3", "words": [{"from": 0, "to": 5, "at": 40, "length": 20}]}),
        json!({"op": "set_cue", "timeline": "t1", "id": "q3", "length": 40, "words": hello_world()}),
    ] {
        let text = change.to_string();
        assert_eq!(refused(&fresh, op(change)), out("words"), "{text}");
    }
}

#[test]
fn a_ripple_delete_across_a_subtitle_with_words_is_taken_and_takes_its_words_away() {
    let before = subtitled();
    let mut history = History::new(before.clone());
    history
        .edit(
            vec![edit(json!({
                "edit": "ripple_delete_range", "timeline": "t1", "from": 20, "to": 30,
            }))],
            "test",
        )
        .unwrap();
    let after = history.project().clone();
    let shortened = cue(&after, "q3");
    assert_eq!((shortened.start, shortened.length), (10, 40));
    assert_eq!(shortened.words, [] as [CueWord; 0]);
    history.undo("test").unwrap().unwrap();
    assert_eq!(
        history.project(),
        &Project {
            next_id: after.next_id,
            ..before
        }
    );
}

#[test]
fn an_insert_inside_a_subtitle_with_words_cuts_it_in_two_and_neither_part_keeps_the_words() {
    let mut history = History::new(subtitled());
    history
        .edit(
            vec![edit(json!({
                "edit": "insert", "timeline": "t1", "at": 30,
                "source": {"kind": "color", "color": "#000000ff", "length": 10},
            }))],
            "test",
        )
        .unwrap();
    let parts: Vec<(i64, i64, String, usize)> = cues(history.project())
        .into_iter()
        .map(|cue| (cue.start, cue.length, cue.text, cue.words.len()))
        .collect();
    assert_eq!(
        parts,
        [
            (10, 20, "hello world".to_owned(), 0),
            (40, 30, "hello world".to_owned(), 0),
        ]
    );
    assert_eq!(cue(history.project(), "q3").start, 10);
}

#[test]
fn a_blade_across_a_subtitle_splits_its_words_and_undo_restores_them() {
    let before = subtitled();
    let mut history = History::new(before.clone());
    history
        .edit(
            vec![edit(json!({"edit": "blade", "timeline": "t1", "at": 30}))],
            "test",
        )
        .unwrap();
    assert!(history.can_undo());
    let after = history.project().clone();
    let parts = cues(&after);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].id, "q3");
    assert_ne!(parts[0].id, parts[1].id);
    assert_eq!(
        (parts[0].start, parts[0].length, parts[0].text.as_str()),
        (10, 20, "hello")
    );
    assert_eq!(
        (parts[1].start, parts[1].length, parts[1].text.as_str()),
        (30, 30, "world")
    );
    assert_eq!(
        parts[0].words,
        [CueWord {
            from: 0,
            to: 5,
            at: 0,
            length: 20
        }]
    );
    assert_eq!(
        parts[1].words,
        [CueWord {
            from: 0,
            to: 5,
            at: 0,
            length: 30
        }]
    );
    history.undo("test").unwrap().unwrap();
    assert_eq!(
        history.project(),
        &Project {
            next_id: after.next_id,
            ..before
        }
    );
    history.redo("test").unwrap().unwrap();
    assert_eq!(history.project(), &after);
}

#[test]
fn the_edits_give_their_operations_the_words_of_subtitles_and_the_settings_of_a_smooth_cut() {
    let mut project = plain();
    let expansion = expand(
        &mut project,
        edit(json!({"edit": "set_cue", "timeline": "t1", "id": "q3", "words": hello_world()})),
    )
    .unwrap();
    assert_eq!(
        expansion.done,
        [op(json!({
            "op": "set_cue", "timeline": "t1", "id": "q3", "words": hello_world(),
        }))]
    );
    assert_eq!(cue(&project, "q3").words, words());
    let expansion = expand(
        &mut project,
        edit(json!({
            "edit": "set_transition", "timeline": "t1", "id": "x5", "kind": "smooth_cut",
            "smooth": smooth(),
        })),
    )
    .unwrap();
    assert_eq!(
        expansion.done,
        [op(json!({
            "op": "set_transition", "timeline": "t1", "id": "x5", "kind": "smooth_cut",
            "smooth": smooth(),
        }))]
    );
    assert_eq!(written_transition(&project, "x5")["smooth"], smooth());
    let from_transcript = edit(json!({
        "edit": "cues_from", "timeline": "t1", "track": "S1",
        "items": [
            {"start": 60, "length": 20, "text": "again"},
            {"start": 0, "length": 50, "text": "hello world", "words": hello_world()},
        ],
    }));
    // An item without words is written without them.
    assert_eq!(
        serde_json::to_value(&from_transcript).unwrap()["items"][0].get("words"),
        None
    );
    expand(&mut project, from_transcript).unwrap();
    assert_eq!(
        serde_json::to_value(cues(&project)).unwrap(),
        json!([
            {"id": "q6", "start": 0, "length": 50, "text": "hello world", "words": hello_world()},
            {"id": "q7", "start": 60, "length": 20, "text": "again"},
        ])
    );
}

// ---------------------------------------------------------------------------------------------
// Grades that hold nothing of the picture of a clip
// ---------------------------------------------------------------------------------------------

#[test]
fn the_grade_of_a_timeline_or_of_a_group_is_refused_what_is_of_the_picture_of_a_clip() {
    let mut project = Project::sample();
    apply(
        &mut project,
        Op::AddGroup {
            group: Group::new("", "Interview"),
            index: None,
        },
    )
    .unwrap();
    let timeline = || Target::Timeline {
        timeline: "t1".into(),
    };
    for grade in [denoising(), masked()] {
        for target in [
            timeline(),
            Target::PreClip { group: "k3".into() },
            Target::PostClip { group: "k3".into() },
        ] {
            let text = format!("{target:?}");
            let change = Op::SetGrade {
                grade: target,
                value: grade.clone(),
            };
            assert_eq!(refused(&project, change), out("clip_only"), "{text}");
        }
    }
    let node = Op::AddNode {
        grade: timeline(),
        node: denoising_node(""),
        index: None,
        links: vec![Link::rgb("source", ""), Link::rgb("", "output")],
    };
    assert_eq!(refused(&project, node), out("clip_only"));
    let mut second = Timeline::new("", "Second", Rate { num: 25, den: 1 });
    second.grade = denoising();
    let added = Op::AddTimeline {
        timeline: second,
        index: None,
    };
    assert_eq!(refused(&project, added), out("clip_only"));
    let mut before = Group::new("", "Before");
    before.pre = denoising();
    let mut after = Group::new("", "After");
    after.post = masked();
    for group in [before, after] {
        let text = group.name.clone();
        let change = Op::AddGroup { group, index: None };
        assert_eq!(refused(&project, change), out("clip_only"), "{text}");
    }
}

#[test]
fn a_project_read_with_such_a_grade_of_a_timeline_or_of_a_group_is_refused() {
    let mut value = serde_json::to_value(Project::sample()).unwrap();
    value["timelines"][0]["grade"] = serde_json::to_value(denoising()).unwrap();
    assert_eq!(
        invalid(value),
        Invalid {
            what: "timeline",
            id: "t1".into(),
            error: out("clip_only"),
        }
    );
    let mut group = Group::new("k3", "Interview");
    group.post = denoising();
    let mut value = serde_json::to_value(Project::sample()).unwrap();
    value["groups"] = json!([group]);
    assert_eq!(
        invalid(value),
        Invalid {
            what: "group",
            id: "k3".into(),
            error: out("clip_only"),
        }
    );
}

#[test]
fn the_grade_of_a_photo_or_of_its_adjustment_layer_is_refused_what_is_of_the_picture_of_a_clip() {
    let mut project = studio();
    let photo = Target::Photo {
        photo: "p10".into(),
    };
    for grade in [denoising(), masked()] {
        let change = Op::SetGrade {
            grade: photo.clone(),
            value: grade,
        };
        assert_eq!(refused(&project, change), out("photo"));
    }
    let node = Op::AddNode {
        grade: photo,
        node: denoising_node(""),
        index: None,
        links: vec![Link::rgb("source", ""), Link::rgb("", "output")],
    };
    assert_eq!(refused(&project, node), out("photo"));
    let layer = Layer::new(
        "",
        LayerContent::Adjust {
            grade: Grade::default(),
        },
    );
    let (done, _) = apply_done(
        &mut project,
        Op::AddLayer {
            photo: "p10".into(),
            layer,
            index: None,
        },
    )
    .unwrap();
    let Op::AddLayer { layer, .. } = done else {
        panic!("{done:?}")
    };
    let adjusting = Op::SetGrade {
        grade: Target::Layer {
            photo: "p10".into(),
            layer: layer.id,
        },
        value: denoising(),
    };
    assert_eq!(refused(&project, adjusting), out("photo"));
    // A photo read with such a grade is refused too.
    let mut read = studio();
    read.photos[0]
        .current_mut()
        .expect("a new photo has its version")
        .grade = denoising();
    assert_eq!(
        invalid(serde_json::to_value(read).unwrap()),
        Invalid {
            what: "photo",
            id: "p10".into(),
            error: out("photo"),
        }
    );
}

#[test]
fn the_grade_of_a_clip_may_hold_motion_effects_and_a_magic_mask() {
    let mut project = Project::sample();
    let c1 = Target::Clip {
        timeline: "t1".into(),
        clip: "c1".into(),
    };
    applied(
        &mut project,
        Op::SetGrade {
            grade: c1.clone(),
            value: denoising(),
        },
    );
    applied(
        &mut project,
        Op::SetGrade {
            grade: c1,
            value: masked(),
        },
    );
    // And a project read with them is read as it was written.
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(Project::from_value(written).unwrap(), project);
}

// ---------------------------------------------------------------------------------------------
// Every field
// ---------------------------------------------------------------------------------------------

/// The operations that set every field of the AI features of [`plain`], each to something that
/// is not as nothing.
fn every_field() -> Vec<Value> {
    vec![
        json!({
            "op": "set_project_ai", "speakers": speakers(), "voices": digest('c'),
            "people": people(), "faces": digest('d'), "subtitles": settings(),
            "speaker_detection": true, "auto_bins": {"people": true, "sound": true},
            "frame_interpolation": {"motion": "enhanced_better", "range": "large"},
            "output_super_scale": {"mode": "auto", "sharpness": 0.5, "noise": 0.5},
        }),
        json!({
            "op": "set_media_ai", "id": "m1", "transcript": transcript(), "people": [ADA],
            "sound": sound_class(), "beats": beats(), "super_scale": super_scale(),
            "scaled": scaled(),
        }),
        json!({"op": "set_clip_ai", "timeline": "t1", "clip": "c1", "motion": motion()}),
        json!({
            "op": "set_clip_ai", "timeline": "t1", "clip": "c2", "sound": voice_isolation(),
        }),
        json!({
            "op": "set_track_ai", "timeline": "t1", "track": "S1",
            "caption_style": caption_style(),
        }),
        json!({"op": "set_track_ai", "timeline": "t1", "track": "A1", "category": "dialogue"}),
        json!({
            "op": "set_transition", "timeline": "t1", "id": "x5", "kind": "smooth_cut",
            "smooth": smooth(),
        }),
        json!({"op": "set_cue", "timeline": "t1", "id": "q3", "words": hello_world()}),
        json!({"op": "add_smart_bin", "bin": interviews()}),
    ]
}

#[test]
fn a_project_whose_every_field_was_set_and_taken_away_again_is_written_as_it_was() {
    let before = plain();
    let mut project = before.clone();
    let mut inverses = vec![];
    for change in every_field() {
        let text = change.to_string();
        inverses.push(apply(&mut project, op(change)).unwrap_or_else(|e| panic!("{text}: {e}")));
    }
    for inverse in inverses.into_iter().rev() {
        apply(&mut project, inverse).unwrap();
    }
    // The smart bin took a number of `next_id`; nothing else is left of them, no empty object
    // either.
    let expected = Project {
        next_id: project.next_id,
        ..before
    };
    assert_eq!(
        serde_json::to_string(&project).unwrap(),
        serde_json::to_string(&expected).unwrap()
    );
}

#[test]
fn a_project_with_every_field_that_the_operations_set_is_read_and_written_back_the_same() {
    let mut project = plain();
    for change in every_field() {
        let text = change.to_string();
        apply(&mut project, op(change)).unwrap_or_else(|e| panic!("{text}: {e}"));
    }
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(written["ai"]["smart_bins"][0]["id"], json!("f6"));
    assert_eq!(written["media"][0]["ai"]["people"], json!([ADA]));
    assert_eq!(
        written_clip(&project, "c1")["ai"],
        json!({"motion": motion()})
    );
    assert_eq!(
        written_clip(&project, "c2")["ai"],
        json!({"sound": voice_isolation()})
    );
    assert_eq!(
        written_track(&project, "S1")["caption_style"],
        caption_style()
    );
    assert_eq!(written_track(&project, "A1")["category"], json!("dialogue"));
    assert_eq!(written_transition(&project, "x5")["smooth"], smooth());
    assert_eq!(
        serde_json::to_value(cue(&project, "q3").words).unwrap(),
        hello_world()
    );
    let read = Project::from_value(written.clone()).unwrap();
    assert_eq!(read, project);
    assert_eq!(serde_json::to_value(&read).unwrap(), written);
}

#[test]
fn a_project_that_uses_none_of_the_features_is_written_without_them_and_read_back_to_the_byte() {
    let written = serde_json::to_string(&plain()).unwrap();
    for field in ["ai", "words", "smooth", "caption_style", "category"] {
        let key = format!("\"{field}\":");
        assert!(!written.contains(key.as_str()), "{key} in {written}");
    }
    let read = Project::from_value(serde_json::from_str(&written).unwrap()).unwrap();
    assert_eq!(serde_json::to_string(&read).unwrap(), written);
}
