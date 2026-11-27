//! Examples of every operation, as the engine applies them: the project before, the operation as
//! it was given, the operation as it was done and the one that takes it back, and the project
//! after. They are kept in `tests/data/ops-examples.json`, one to a line, for the copies of the
//! project that the clients keep to be checked against the engine.
//!
//! The file is written anew when `COLUMBINA_WRITE_EXAMPLES=1` is set; otherwise it is checked to
//! be as the engine applies the operations now.

use std::path::Path;

use columbina_model::fusion::{self, Composition, Input};
use columbina_model::grade::{Interp, Key, Kind, Link, Node, Param, Port, Pos, Target};
use columbina_model::shared::shared;
use columbina_model::{
    apply, apply_done, Alignment, Bin, Clip, Cue, Grade, Group, Marker, MarkerColor, Op, Placed,
    Project, Proxy, Rate, Rgba, Source, Speed, TextAlign, Time, TitleStyle, Track, TrackKind,
    Transition, TransitionKind,
};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/ops-examples.json");

/// A time of m1, which counts ticks of 1/15360 of a second.
fn at(seconds: i64) -> Time {
    Time {
        ticks: seconds * 15360,
        scale: 15360,
    }
}

fn title(text: &str) -> Source {
    Source::Title {
        text: text.into(),
        style: TitleStyle {
            font: String::new(),
            size: 96.0.into(),
            color: Rgba([255, 255, 255, 255]),
            x: 0.5.into(),
            y: 0.5.into(),
            align: TextAlign::Center,
            stroke: None,
            shadow: None,
            background: None,
            spans: Vec::new(),
        },
    }
}

fn set_clip(id: &str) -> Op {
    Op::SetClip {
        timeline: "t1".into(),
        id: id.into(),
        enabled: None,
        speed: None,
        reverse: None,
        link: None,
        transform: None,
        crop: None,
        composite: None,
        retime_process: None,
        gain_db: None,
        pan: None,
        fade_in: None,
        fade_out: None,
        audio_fade_in: None,
        audio_fade_out: None,
        eq: None,
        effects: None,
        pitch_correction: None,
        pitch: None,
        channels: None,
        source: None,
        name: None,
    }
}

/// `set_clip` of c2 to a gain that rises from -12 dB to 0 dB, easing in, over a second of m1.
fn keyed_gain() -> Op {
    use columbina_model::{AudioKey, AudioParam, KeyInterp};
    let mut op = set_clip("c2");
    if let Op::SetClip { gain_db, .. } = &mut op {
        *gain_db = Some(AudioParam::Keys(vec![
            AudioKey {
                at: at(1),
                value: -12.0,
                interp: KeyInterp::Linear,
            },
            AudioKey {
                at: at(2),
                value: 0.0,
                interp: KeyInterp::EaseIn,
            },
        ]));
    }
    op
}

/// `add_track` of a 5.1 track of sound, muted and solo-safe, whose strip is at -6 dB with a Gain
/// in an insert and a Ducker that A1 drives, with a clip of m1 whose channels are named.
fn sound_track() -> Op {
    use columbina_model::audio::fx::{Ducker, GainFx};
    use columbina_model::{
        ChannelMap, ChannelSource, ChannelSources, Effect, Insert, SourceRef, TrackFormat,
    };
    let mut clip = Clip::of_media("", "m1", at(1), 0, 30);
    clip.channels = Some(
        (0..6)
            .map(|channel| ChannelMap {
                remix: None,
                // L and R from stream 1, C their mean, and the rest silent.
                source: ChannelSources(match channel {
                    0 | 1 => vec![ChannelSource { stream: 1, channel }],
                    2 => (0..2)
                        .map(|channel| ChannelSource { stream: 1, channel })
                        .collect(),
                    _ => vec![],
                }),
                enabled: true,
                mute: false,
                level_db: 0.0,
            })
            .collect(),
    );
    let mut track = Track::new("", TrackKind::Audio).with_clips(vec![clip]);
    track.audio.format = TrackFormat::FiveOne;
    track.audio.channels = 6;
    track.audio.mute = true;
    track.audio.solo_safe = true;
    track.audio.strip.fader_db = -6.0;
    track.audio.strip.inserts = vec![Insert {
        id: String::new(),
        on: true,
        effect: Effect::Gain(GainFx { gain_db: 3.0 }),
    }];
    track.audio.strip.track_fx = Some(Ducker {
        on: true,
        sources: vec![SourceRef::Track("A1".into())],
        amount_db: 12.0,
        ..Ducker::default()
    });
    Op::AddTrack {
        timeline: "t1".into(),
        track,
        index: None,
    }
}

/// The project that the examples start from: the sample, with a track of subtitles S1 holding
/// q3, bin b4, c5 on V1 right after c1 with dissolve x6 between them, c1 and c2 linked in g7, and
/// a title c8 on V2.
fn base() -> Project {
    let mut project = Project::sample();
    let mut subtitles = Track::new("", TrackKind::Subtitle);
    subtitles.language = "zh".into();
    subtitles.cues = vec![Cue {
        id: String::new(),
        start: 0,
        length: 50,
        text: "你好".into(),
        words: Vec::new(),
    }];
    let mut link_c1 = set_clip("c1");
    if let Op::SetClip { link, .. } = &mut link_c1 {
        *link = Some(Some(String::new()));
    }
    let mut link_c2 = set_clip("c2");
    if let Op::SetClip { link, .. } = &mut link_c2 {
        *link = Some(Some("g7".into()));
    }
    let ops = vec![
        Op::AddTrack {
            timeline: "t1".into(),
            track: subtitles,
            index: None,
        },
        Op::AddBin {
            bin: Bin {
                id: String::new(),
                name: "Rushes".into(),
                parent: None,
            },
            index: None,
        },
        Op::InsertClip {
            timeline: "t1".into(),
            track: "V1".into(),
            clip: Clip::of_media("", "m1", at(4), 100, 50),
        },
        Op::AddTransition {
            timeline: "t1".into(),
            track: "V1".into(),
            transition: Transition {
                id: String::new(),
                kind: TransitionKind::Dissolve,
                left: "c1".into(),
                right: "c5".into(),
                length: 10,
                align: Alignment::Center,
                fade_in_level_db: columbina_model::CrossfadeLevel::Zero,
                fade_out_level_db: columbina_model::CrossfadeLevel::Zero,
                smooth: None,
            },
        },
        link_c1,
        link_c2,
        Op::AddTrack {
            timeline: "t1".into(),
            track: Track::new("", TrackKind::Video).with_clips(vec![Clip::new(
                "",
                title("Hello"),
                0,
                50,
            )]),
            index: Some(1),
        },
    ];
    for op in ops {
        apply(&mut project, op).unwrap();
    }
    project
}

/// The examples, each a name, the operations that make the project before it of the base, and
/// the operation.
#[allow(clippy::too_many_lines)]
fn examples() -> Vec<(&'static str, Vec<Op>, Op)> {
    let mut media = columbina_model::Media::clone(&Project::sample().media[0]);
    media.id = String::new();
    media.name = "b-roll.mov".into();
    media.path = "C:/media/b-roll.mov".into();
    let mut still = media.clone();
    still.name = "picture.png".into();
    still.path = "C:/media/picture.png".into();
    still.facts.audio = None;
    let mut fast = set_clip("c2");
    if let Op::SetClip {
        enabled,
        speed,
        reverse,
        transform,
        gain_db,
        pan,
        fade_in,
        fade_out,
        ..
    } = &mut fast
    {
        *enabled = Some(false);
        *speed = Some(Speed { num: 3, den: 2 });
        *reverse = Some(true);
        *transform = Some(
            Placed {
                x: 0.25,
                y: -0.125,
                scale: 1.5,
                rotation: 90.0,
                opacity: 0.5,
            }
            .into(),
        );
        *gain_db = Some((-6.0).into());
        *pan = Some((-0.5).into());
        (*fade_in, *fade_out) = (Some(10), Some(5));
    }
    let mut unlinked = set_clip("c1");
    if let Op::SetClip { link, .. } = &mut unlinked {
        *link = Some(None);
    }
    let mut new_group = set_clip("c5");
    if let Op::SetClip { link, .. } = &mut new_group {
        *link = Some(Some(String::new()));
    }
    let mut retitled = set_clip("c8");
    if let Op::SetClip { source, .. } = &mut retitled {
        *source = Some(title("Goodbye"));
    }
    let mut colour = Clip::new(
        "",
        Source::Color {
            color: Rgba([0, 0, 0, 255]),
        },
        60,
        20,
    );
    colour.link = Some(String::new());
    let mut timeline = columbina_model::Timeline::new("", "Second", Rate { num: 30, den: 1 });
    timeline.tracks =
        shared(vec![Track::new("", TrackKind::Audio)
            .with_clips(vec![Clip::of_media("", "m1", at(1), 0, 30)])]);
    // A timeline shows one track of subtitles at a time: S2 is added hidden while S1 is shown,
    // and S1 is hidden before S2 is shown.
    let mut english = Track::new("", TrackKind::Subtitle);
    english.name = "English".into();
    english.language = "en".into();
    english.enabled = false;
    let add_english = Op::AddTrack {
        timeline: "t1".into(),
        track: english,
        index: None,
    };
    let show = |id: &str, enabled: bool| Op::SetTrack {
        timeline: "t1".into(),
        id: id.into(),
        name: None,
        color: None,
        enabled: Some(enabled),
        locked: None,
        language: None,
        mute: None,
        solo: None,
        solo_safe: None,
    };
    let add_bin = |parent: Option<&str>| Op::AddBin {
        bin: Bin {
            id: String::new(),
            name: "Selects".into(),
            parent: parent.map(Into::into),
        },
        index: None,
    };
    // Speed points of c2, the sound on A1: 40 frames forward, a picture held for 20, and 60
    // frames backward at half the speed.
    let held = || {
        written_op(serde_json::json!({
            "op": "set_retime", "timeline": "t1", "id": "c2",
            "retime": { "points": [
                { "frame": 0, "speed": { "num": 1, "den": 1 } },
                { "frame": 40, "speed": { "num": 0, "den": 1 } },
                { "frame": 60, "speed": { "num": -1, "den": 2 } },
            ] },
            "length": 120,
        }))
    };
    let mut all = vec![
        (
            "add_media",
            vec![],
            Op::AddMedia {
                media: media.clone(),
                index: None,
            },
        ),
        (
            "remove_media",
            vec![Op::AddMedia {
                media,
                index: Some(0),
            }],
            Op::RemoveMedia { id: "m9".into() },
        ),
        (
            "add_timeline",
            vec![],
            Op::AddTimeline {
                timeline,
                index: Some(0),
            },
        ),
        (
            "remove_timeline",
            vec![],
            Op::RemoveTimeline { id: "t1".into() },
        ),
        (
            "add_track",
            vec![],
            Op::AddTrack {
                timeline: "t1".into(),
                track: Track::new("", TrackKind::Audio).with_clips(vec![Clip::of_media(
                    "",
                    "m1",
                    at(2),
                    10,
                    20,
                )]),
                index: None,
            },
        ),
        (
            "add_track of subtitles, hidden while S1 is shown",
            vec![],
            add_english.clone(),
        ),
        (
            "move_track",
            vec![],
            Op::MoveTrack {
                timeline: "t1".into(),
                id: "A1".into(),
                index: 0,
            },
        ),
        (
            "remove_track",
            vec![],
            Op::RemoveTrack {
                timeline: "t1".into(),
                id: "V1".into(),
            },
        ),
        (
            "insert_clip of media",
            vec![],
            Op::InsertClip {
                timeline: "t1".into(),
                track: "A1".into(),
                clip: Clip::of_media("", "m1", at(5), 120, 25),
            },
        ),
        (
            "insert_clip of a title",
            vec![],
            Op::InsertClip {
                timeline: "t1".into(),
                track: "V2".into(),
                clip: Clip::new("", title("Chapter 2"), 100, 40),
            },
        ),
        (
            "insert_clip of a colour in a new group",
            vec![],
            Op::InsertClip {
                timeline: "t1".into(),
                track: "V2".into(),
                clip: colour,
            },
        ),
        (
            "remove_clip",
            vec![],
            Op::RemoveClip {
                timeline: "t1".into(),
                id: "c8".into(),
            },
        ),
        (
            "move_clip",
            vec![],
            Op::MoveClip {
                timeline: "t1".into(),
                id: "c8".into(),
                track: "V2".into(),
                start: 200,
            },
        ),
        (
            "shift_clips with an internal transition",
            vec![],
            Op::ShiftClips {
                timeline: "t1".into(),
                track: "V1".into(),
                clips: vec!["c1".into(), "c5".into()],
                by: 20,
            },
        ),
        (
            "trim_clip of media",
            vec![],
            Op::TrimClip {
                timeline: "t1".into(),
                id: "c2".into(),
                source_in: Some(Time {
                    ticks: 614,
                    scale: 15360,
                }),
                start: 1,
                length: 90,
            },
        ),
        (
            "trim_clip of a title",
            vec![],
            Op::TrimClip {
                timeline: "t1".into(),
                id: "c8".into(),
                source_in: None,
                start: 10,
                length: 30,
            },
        ),
        (
            "set_proxy",
            vec![],
            Op::SetProxy {
                media: "m1".into(),
                proxy: Some(Proxy {
                    path: "C:/work/.columbina/studio/cache/proxies/m1-0123456789ab.mov".into(),
                    width: 1920,
                    height: 1080,
                    codec: "hevc".into(),
                    digest_of_source: "0".repeat(64),
                }),
            },
        ),
        (
            "set_timeline",
            vec![],
            Op::SetTimeline {
                id: "t1".into(),
                name: Some("Final".into()),
                rate: Some(Rate { num: 50, den: 1 }),
                width: Some(3840),
                height: Some(2160),
                sample_rate: Some(96000),
                start_timecode: None,
                multicam: None,
            },
        ),
        (
            "set_track",
            vec![],
            Op::SetTrack {
                timeline: "t1".into(),
                id: "S1".into(),
                name: Some("Chinese".into()),
                color: Some(Some(Rgba([90, 160, 224, 255]))),
                enabled: Some(false),
                locked: Some(true),
                language: Some("zh-Hans".into()),
                mute: None,
                solo: None,
                solo_safe: None,
            },
        ),
        (
            "set_track shows S2 once S1 is hidden",
            vec![add_english, show("S1", false)],
            show("S2", true),
        ),
        ("set_clip", vec![], fast),
        ("set_clip out of its group", vec![], unlinked),
        ("set_clip in a new group", vec![], new_group),
        ("set_clip of a title", vec![], retitled),
        ("set_clip of a gain of keyframes", vec![], keyed_gain()),
        (
            "add_track of sound, 5.1, muted, with a strip",
            vec![],
            sound_track(),
        ),
        ("add_bin", vec![], add_bin(Some("b4"))),
        (
            "remove_bin",
            vec![add_bin(None)],
            Op::RemoveBin { id: "b9".into() },
        ),
        (
            "set_bin",
            vec![add_bin(None)],
            Op::SetBin {
                id: "b9".into(),
                name: Some("Day 1".into()),
                parent: Some(Some("b4".into())),
            },
        ),
        (
            "set_media",
            vec![],
            Op::SetMedia {
                still: None,
                width: None,
                height: None,
                rotation: None,
                mirror: None,
                id: "m1".into(),
                name: Some("Talk".into()),
                bin: Some(Some("b4".into())),
                mark_in: Some(Some(at(1))),
                mark_out: Some(Some(at(8))),
            },
        ),
        (
            "set_color_settings to Resolve Color Management, Custom",
            vec![],
            Op::SetColorSettings {
                settings: serde_json::json!({
                    "science": "yrgb_managed",
                    "preset": "custom",
                    "timeline": "DaVinci Wide Gamut/DaVinci Intermediate",
                    "working_luminance": "custom",
                    "custom_luminance": 600,
                    "output_drt": "davinci",
                }),
            },
        ),
        (
            "set_color_settings of a LUT of the project",
            vec![],
            Op::SetColorSettings {
                settings: serde_json::json!({
                    "lut_interpolation": "tetrahedral",
                    "output_lut": { "3d": "Film/Kodak 2383.cube" },
                }),
            },
        ),
        (
            "set_color_settings to ACEScct",
            vec![],
            Op::SetColorSettings {
                settings: serde_json::json!({
                    "science": "acescct",
                    "aces_version": "1.3",
                    "idt": "Apple Log",
                    "odt": "P3-D65 ST2084 (1000 nits)",
                }),
            },
        ),
        (
            "set_media_audio",
            vec![],
            serde_json::from_value(serde_json::json!({
                "op": "set_media_audio", "id": "m1", "config": [
                    {"name":"Left", "format":"mono", "channels":[{"source":{"stream":1,"channel":0}}]},
                    {"name":"Right", "format":"mono", "channels":[{"source":{"stream":1,"channel":1},"mute":true,"level_db":-3}]}
                ]
            })).unwrap(),
        ),
        (
            "set_media_slate",
            vec![],
            written_op(serde_json::json!({
                "op": "set_media_slate", "id": "m1",
                "camera": "A", "angle": "Wide", "scene": "12", "shot": "4b", "take": "3",
            })),
        ),
        (
            "set_media_slate that takes a field away and leaves the others",
            vec![written_op(serde_json::json!({
                "op": "set_media_slate", "id": "m1",
                "camera": "A", "angle": "Wide", "scene": "12", "shot": "4b", "take": "3",
            }))],
            written_op(serde_json::json!({
                "op": "set_media_slate", "id": "m1", "camera": null, "take": "4",
            })),
        ),
        (
            "set_media_color",
            vec![],
            Op::SetMediaColor {
                id: "m1".into(),
                input: Some(Some("DJI D-Gamut/D-Log".into())),
                levels: Some(columbina_model::Levels::Full),
                lut: None,
                inverse_drt: None,
            },
        ),
        (
            "set_media_color back to the project's default",
            vec![Op::SetMediaColor {
                id: "m1".into(),
                input: Some(Some("bypass".into())),
                levels: None,
                lut: None,
                inverse_drt: None,
            }],
            Op::SetMediaColor {
                id: "m1".into(),
                input: Some(None),
                levels: None,
                lut: None,
                inverse_drt: None,
            },
        ),
        (
            "set_media_color of a source clip's LUTs and Inverse DRT",
            vec![],
            Op::SetMediaColor {
                id: "m1".into(),
                input: None,
                levels: None,
                lut: Some(columbina_model::color_management::LutPair {
                    one: Some("Shapers/log.cube".into()),
                    three: Some("Film/Look.cube".into()),
                }),
                inverse_drt: Some(false),
            },
        ),
        (
            "set_media_streams, as the engine reads them of media of an older project",
            vec![],
            Op::SetMediaStreams {
                id: "m1".into(),
                layout: Some("5.1(side)".into()),
                streams: Some(vec![
                    columbina_model::AudioStream {
                        index: 1,
                        channels: 6,
                        layout: Some("5.1(side)".into()),
                    },
                    columbina_model::AudioStream {
                        index: 2,
                        channels: 1,
                        layout: None,
                    },
                ]),
            },
        ),
        (
            "set_media still classification",
            vec![Op::AddMedia {
                media: still,
                index: None,
            }],
            Op::SetMedia {
                still: Some(true),
                width: None,
                height: None,
                rotation: None,
                mirror: None,
                id: "m9".into(),
                name: None,
                bin: None,
                mark_in: None,
                mark_out: None,
            },
        ),
        (
            "set_media of a still's picture, as its file is read again",
            vec![still_media("old.heic", 512, 512, 0)],
            Op::SetMedia {
                still: None,
                width: Some(4032),
                height: Some(3024),
                rotation: Some(270),
                mirror: Some(true),
                id: "m9".into(),
                name: None,
                bin: None,
                mark_in: None,
                mark_out: None,
            },
        ),
        (
            "add_transition",
            vec![Op::InsertClip {
                timeline: "t1".into(),
                track: "V2".into(),
                clip: Clip::new("", title("Next"), 50, 30),
            }],
            Op::AddTransition {
                timeline: "t1".into(),
                track: "V2".into(),
                transition: Transition {
                    id: String::new(),
                    kind: TransitionKind::DipBlack,
                    left: "c8".into(),
                    right: "c9".into(),
                    length: 8,
                    align: Alignment::End,
                    fade_in_level_db: columbina_model::CrossfadeLevel::Zero,
                    fade_out_level_db: columbina_model::CrossfadeLevel::Zero,
                    smooth: None,
                },
            },
        ),
        (
            "remove_transition",
            vec![],
            Op::RemoveTransition {
                timeline: "t1".into(),
                id: "x6".into(),
            },
        ),
        (
            "set_transition",
            vec![],
            Op::SetTransition {
                timeline: "t1".into(),
                id: "x6".into(),
                kind: Some(TransitionKind::DipWhite),
                length: Some(20),
                align: Some(Alignment::Start),
                fade_in_level_db: None,
                fade_out_level_db: None,
                smooth: None,
            },
        ),
        (
            "add_cue",
            vec![],
            Op::AddCue {
                timeline: "t1".into(),
                track: "S1".into(),
                cue: Cue {
                    id: String::new(),
                    start: 60,
                    length: 40,
                    text: "再见\nGoodbye".into(),
                    words: Vec::new(),
                },
            },
        ),
        (
            "remove_cue",
            vec![],
            Op::RemoveCue {
                timeline: "t1".into(),
                id: "q3".into(),
            },
        ),
        (
            "shift_cues",
            vec![Op::AddCue {
                timeline: "t1".into(),
                track: "S1".into(),
                cue: Cue {
                    id: "late".into(),
                    start: 120,
                    length: 20,
                    text: "later".into(),
                    words: Vec::new(),
                },
            }],
            Op::ShiftCues {
                timeline: "t1".into(),
                track: "S1".into(),
                cues: vec!["late".into(), "q3".into()],
                by: 30,
            },
        ),
        (
            "set_cue",
            vec![],
            Op::SetCue {
                timeline: "t1".into(),
                id: "q3".into(),
                start: Some(10),
                length: Some(30),
                text: Some("你好！".into()),
                words: None,
            },
        ),
        (
            "set_retime of speed points, with the length that the clip then has",
            vec![],
            held(),
        ),
        (
            "set_retime of one speed, backward, kept as the speed of the clip",
            vec![],
            written_op(serde_json::json!({
                "op": "set_retime", "timeline": "t1", "id": "c2",
                "retime": { "points": [{ "frame": 0, "speed": { "num": -2, "den": 1 } }] },
            })),
        ),
        (
            "set_retime of none, back to the speed of the source",
            vec![held()],
            written_op(serde_json::json!({
                "op": "set_retime", "timeline": "t1", "id": "c2", "retime": null,
            })),
        ),
        (
            "set_clip of a retime process that mixes two pictures, at half the speed",
            vec![],
            blended(),
        ),
        (
            "set_clip of the retime process of one picture, which a clip is written without",
            vec![blended()],
            written_op(serde_json::json!({
                "op": "set_clip", "timeline": "t1", "id": "c1", "retime_process": "nearest",
            })),
        ),
        (
            "set_clip of a retime process that follows the motion between two pictures, at half \
             the speed",
            vec![],
            written_op(serde_json::json!({
                "op": "set_clip", "timeline": "t1", "id": "c1",
                "speed": { "num": 1, "den": 2 }, "retime_process": "optical_flow",
            })),
        ),
    ];
    all.extend(grade_examples());
    all.extend(sound_examples());
    all.extend(fusion_examples());
    all.extend(stabilize_examples());
    all.extend(photo_examples());
    all.extend(interchange_examples());
    all.extend(raw_examples());
    all.extend(cache_examples());
    all.extend(video_ai_examples());
    all
}

/// The settings of the developing of camera raw (see `columbina_model::raw`), set on a clip, on
/// media and in the project for a source, and taken away from a clip again; and on the current
/// version of a photo.
fn raw_examples() -> Vec<(&'static str, Vec<Op>, Op)> {
    let of_clip = |raw: serde_json::Value| {
        written_op(serde_json::json!({
            "op": "set_clip_raw", "timeline": "t1", "clip": "c1", "raw": raw,
        }))
    };
    let developed = serde_json::json!({
        "exposure": 0.5, "gamma": "film", "highlight_recovery": true,
    });
    vec![
        ("set_clip_raw", vec![], of_clip(developed.clone())),
        (
            "set_clip_raw back to none of its own",
            vec![of_clip(developed)],
            of_clip(serde_json::Value::Null),
        ),
        (
            "set_media_raw",
            vec![],
            written_op(serde_json::json!({
                "op": "set_media_raw", "id": "m1", "raw": {"exposure": -1.5, "tint": "red"},
            })),
        ),
        (
            "set_raw_default",
            vec![],
            written_op(serde_json::json!({
                "op": "set_raw_default", "source": "blackmagic-raw",
                "raw": {"gamma": "film", "highlight_recovery": true},
            })),
        ),
        (
            "set_photo_raw of the current version of a photo",
            photos_in_albums(),
            written_op(serde_json::json!({
                "op": "set_photo_raw", "photo": "p13",
                "raw": {"white_balance": "custom", "temperature": 4300.0, "exposure": 1.0},
            })),
        ),
    ]
}

/// The marks of a clip for the render cache (see `columbina_model::render_cache`) and the
/// settings of the cache of the project, set and taken back to the defaults.
fn cache_examples() -> Vec<(&'static str, Vec<Op>, Op)> {
    let of_clip = |cache: serde_json::Value| {
        written_op(serde_json::json!({
            "op": "set_clip_cache", "timeline": "t1", "clip": "c1", "cache": cache,
        }))
    };
    let of_project = |settings: serde_json::Value| {
        written_op(serde_json::json!({"op": "set_cache_settings", "settings": settings}))
    };
    let marked = serde_json::json!({"fusion_output": "on", "color_output": true});
    let set = serde_json::json!({
        "mode": "user", "format": "lossy", "user_transitions": true,
        "user_fusion_effects": false,
    });
    vec![
        ("set_clip_cache", vec![], of_clip(marked.clone())),
        (
            "set_clip_cache back to no mark",
            vec![of_clip(marked)],
            of_clip(serde_json::json!({"fusion_output": "auto"})),
        ),
        ("set_cache_settings", vec![], of_project(set.clone())),
        (
            "set_cache_settings back to the defaults",
            vec![of_project(set)],
            of_project(serde_json::json!({})),
        ),
    ]
}

/// `set_project_ai` of the speakers sp-1a2b3c4d, Host, and sp-5e6f7a8b, not named yet, and of the
/// people pe-0a1b2c3d, Ada, a host, and pe-4e5f6a7b, not named yet.
fn speakers_and_people() -> Op {
    written_op(serde_json::json!({
        "op": "set_project_ai",
        "speakers": [{"id": "sp-1a2b3c4d", "name": "Host"}, {"id": "sp-5e6f7a8b"}],
        "people": [{"id": "pe-0a1b2c3d", "name": "Ada", "role": "Host"}, {"id": "pe-4e5f6a7b"}],
    }))
}

/// `set_media_ai` of m1: a transcript of it by Qwen3-ASR with speakers, its sound a dialogue, and
/// its beats by Beat This.
fn transcribed() -> Op {
    written_op(serde_json::json!({
        "op": "set_media_ai", "id": "m1",
        "transcript": {
            "digest": set_hash("a1"), "language": "en",
            "engine": "qwen3_asr_06b/1+qwen3_aligner_06b/1", "of": "0".repeat(64),
            "speakers": true,
        },
        "sound": {"category": "dialogue", "labels": ["Speech", "Conversation"], "model": "yamnet/1"},
        "beats": {"digest": set_hash("b2"), "bpm": 120.0, "meter": 4, "model": "beat_this/1"},
    }))
}

/// `add_smart_bin` of Interviews, f9: media whose transcript says budget, or in which Ada is seen.
fn interviews() -> Op {
    written_op(serde_json::json!({
        "op": "add_smart_bin",
        "bin": {"id": "", "name": "Interviews", "all": false, "rules": [
            {"field": "transcript", "test": "contains", "value": "budget"},
            {"field": "people", "test": "is", "value": "Ada"},
        ]},
    }))
}

/// `set_cue` of the words of q3, 你好 shown for 50 frames: a character each, 25 frames each.
fn words_of_q3() -> Op {
    written_op(serde_json::json!({
        "op": "set_cue", "timeline": "t1", "id": "q3",
        "words": [
            {"from": 0, "to": 1, "at": 0, "length": 25},
            {"from": 1, "to": 2, "at": 25, "length": 25},
        ],
    }))
}

/// The examples of the operations of the AI features of video: what media, a clip, the project,
/// a speaker, a person, a smart bin and a track hold of them, a Smooth Cut, and the words of a
/// subtitle.
#[allow(clippy::too_many_lines)]
fn video_ai_examples() -> Vec<(&'static str, Vec<Op>, Op)> {
    use serde_json::json;
    vec![
        (
            "set_media_ai of a transcript, the class of the sound and the beats",
            vec![],
            transcribed(),
        ),
        (
            "set_media_ai of the people seen in it, named people of the project",
            vec![speakers_and_people()],
            written_op(json!({"op": "set_media_ai", "id": "m1", "people": ["pe-0a1b2c3d"]})),
        ),
        (
            "set_media_ai of a Super Scale and of the file that it made",
            vec![],
            written_op(json!({
                "op": "set_media_ai", "id": "m1",
                "super_scale": {"factor": 2, "sharpness": 0.5, "noise": 0.5},
                "scaled": {
                    "path": "C:/projects/talk/generated/m1-ss2-0123456789ab.mov",
                    "width": 3840, "height": 2160, "codec": "prores",
                    "digest_of_source": "0".repeat(64),
                    "settings": "0123456789abcdef0123456789abcdef",
                },
            })),
        ),
        (
            "set_media_ai taking away the transcript, the class of the sound and the beats",
            vec![transcribed()],
            written_op(json!({
                "op": "set_media_ai", "id": "m1", "transcript": null, "sound": null, "beats": null,
            })),
        ),
        (
            "set_clip_ai of the motion estimation of a clip of picture",
            vec![],
            written_op(json!({
                "op": "set_clip_ai", "timeline": "t1", "clip": "c1",
                "motion": {"estimation": "speed_warp_better", "range": "large"},
            })),
        ),
        (
            "set_clip_ai of the sound by models of a clip of sound",
            vec![],
            written_op(json!({
                "op": "set_clip_ai", "timeline": "t1", "clip": "c2",
                "sound": {"voice_isolation": {"on": true, "amount": 60.0, "strong": false}},
            })),
        ),
        (
            "set_project_ai of the speakers, the people, the voices, the faces and the settings",
            vec![],
            written_op(json!({
                "op": "set_project_ai",
                "speakers": [{"id": "sp-1a2b3c4d", "name": "Host"}],
                "voices": set_hash("c3"),
                "people": [{"id": "pe-0a1b2c3d", "name": "Ada"}],
                "faces": set_hash("d4"),
                "subtitles": {
                    "max_line": 42, "min_duration_ms": 1000, "max_per_second": 20, "lines": 2,
                    "gap_frames": 2, "language": "en",
                },
                "speaker_detection": true,
                "auto_bins": {"people": true, "sound": true},
                "frame_interpolation": {"motion": "enhanced_better", "range": "large"},
                "output_super_scale": {"mode": "auto", "sharpness": 0.5, "noise": 0.5},
            })),
        ),
        (
            "set_speaker",
            vec![speakers_and_people()],
            written_op(json!({"op": "set_speaker", "id": "sp-5e6f7a8b", "name": "Guest"})),
        ),
        (
            "set_person",
            vec![speakers_and_people()],
            written_op(json!({
                "op": "set_person", "id": "pe-4e5f6a7b", "name": "Grace", "role": "Guest",
            })),
        ),
        (
            "add_smart_bin, given f and the next number",
            vec![],
            interviews(),
        ),
        (
            "remove_smart_bin",
            vec![interviews()],
            written_op(json!({"op": "remove_smart_bin", "id": "f9"})),
        ),
        (
            "set_smart_bin",
            vec![interviews()],
            written_op(json!({
                "op": "set_smart_bin", "id": "f9", "name": "Talks", "all": true,
                "rules": [{"field": "duration", "test": "above", "value": "60"}],
            })),
        ),
        (
            "set_track_ai of the caption style of a track of subtitles",
            vec![],
            written_op(json!({
                "op": "set_track_ai", "timeline": "t1", "track": "S1",
                "caption_style": {
                    "size": 0.06, "color": "#ffffffff", "highlight": "#ffd400ff",
                    "outline": {"color": "#000000ff", "width": 0.1},
                    "x": 0.5, "y": 0.88, "align": "center", "animation": "word_highlight",
                },
            })),
        ),
        (
            "set_track_ai of the Track Category of a track of sound",
            vec![],
            written_op(json!({
                "op": "set_track_ai", "timeline": "t1", "track": "A1", "category": "dialogue",
            })),
        ),
        (
            "set_transition to a Smooth Cut, with its settings",
            vec![],
            written_op(json!({
                "op": "set_transition", "timeline": "t1", "id": "x6", "kind": "smooth_cut",
                "smooth": {"mode": "faster", "speed_warp": false},
            })),
        ),
        (
            "add_cue with the words of the subtitle",
            vec![],
            written_op(json!({
                "op": "add_cue", "timeline": "t1", "track": "S1",
                "cue": {
                    "id": "", "start": 60, "length": 40, "text": "hello world",
                    "words": [
                        {"from": 0, "to": 5, "at": 0, "length": 20},
                        {"from": 6, "to": 11, "at": 20, "length": 20},
                    ],
                },
            })),
        ),
        ("set_cue of the words of a subtitle", vec![], words_of_q3()),
        (
            "set_cue of the text of a subtitle with words, which takes them away",
            vec![words_of_q3()],
            written_op(json!({"op": "set_cue", "timeline": "t1", "id": "q3", "text": "你好！"})),
        ),
    ]
}

/// A marker of a timeline or of a clip, as a client that knows its id writes it.
fn marker(id: &str, at: i64) -> Marker {
    Marker::at(id, at)
}

/// `add_marker` of a marker of t1, or of a clip of it.
fn add_marker(clip: Option<&str>, marker: Marker) -> Op {
    Op::AddMarker {
        timeline: "t1".into(),
        clip: clip.map(Into::into),
        marker,
    }
}

/// The examples of what a project is exchanged with other editors by: the markers of a
/// timeline and of a clip, the timecode that a timeline starts at, the name of a clip's own,
/// and the timecode and the reel of media.
#[allow(clippy::too_many_lines)]
fn interchange_examples() -> Vec<(&'static str, Vec<Op>, Op)> {
    use serde_json::json;
    let mut named = Clip::of_media("", "m1", at(6), 200, 25);
    named.name = Some("Interview, take 2".into());
    named.markers = vec![
        Marker {
            length: 3072,
            color: MarkerColor::Sand,
            ..marker("", 6 * 15360 + 6144)
        },
        marker("r1", 6 * 15360),
    ];
    let mut name_c1 = set_clip("c1");
    if let Op::SetClip { name, .. } = &mut name_c1 {
        *name = Some(Some("Wide".into()));
    }
    let timed = written_op(json!({
        "op": "set_media_timecode", "id": "m1",
        "timecode": {"frame": 90000, "drop_frame": false}, "reel": "A001",
    }));
    // Sound alone, as a recorder writes it: m9 once it is added to the base, whose first
    // sample was taken an hour after midnight.
    let mut take = columbina_model::Media::clone(&Project::sample().media[0]);
    take.id = String::new();
    take.name = "take.wav".into();
    take.path = "C:/media/take.wav".into();
    take.facts.video = None;
    let recorded = Op::AddMedia {
        media: take,
        index: None,
    };
    let referenced = written_op(json!({
        "op": "set_media_timecode", "id": "m9",
        "time_reference": {"ticks": 172_800_000, "scale": 48000},
    }));
    vec![
        (
            "add_marker to a timeline",
            vec![],
            written_op(json!({
                "op": "add_marker", "timeline": "t1",
                "marker": {"id": "", "at": 50, "color": "red", "name": "Scene 2",
                           "note": "Tighten the cut"},
            })),
        ),
        (
            "add_marker to a clip, at a second of its media, lasting half a second",
            vec![add_marker(Some("c1"), marker("r1", 3 * 15360))],
            written_op(json!({
                "op": "add_marker", "timeline": "t1", "clip": "c1",
                "marker": {"id": "", "at": 15360, "length": 7680, "color": "green"},
            })),
        ),
        (
            "remove_marker",
            vec![
                add_marker(None, marker("r1", 50)),
                add_marker(None, marker("r2", 20)),
            ],
            written_op(json!({"op": "remove_marker", "timeline": "t1", "id": "r1"})),
        ),
        (
            "remove_marker of a clip",
            vec![add_marker(Some("c5"), marker("r1", 5 * 15360))],
            written_op(json!({"op": "remove_marker", "timeline": "t1", "clip": "c5", "id": "r1"})),
        ),
        (
            "set_marker",
            vec![add_marker(None, marker("r1", 50))],
            written_op(json!({
                "op": "set_marker", "timeline": "t1", "id": "r1", "length": 25,
                "color": "fuchsia", "name": "Chapter 1", "note": "Opening",
            })),
        ),
        (
            "set_marker that moves a marker of a clip past another",
            vec![
                add_marker(Some("c2"), marker("r1", 15360)),
                add_marker(Some("c2"), marker("r2", 2 * 15360)),
            ],
            written_op(json!({
                "op": "set_marker", "timeline": "t1", "clip": "c2", "id": "r1", "at": 46080,
            })),
        ),
        (
            "set_markers, which gives its markers their ids and puts them in order",
            vec![add_marker(None, marker("r1", 50))],
            written_op(json!({
                "op": "set_markers", "timeline": "t1",
                "markers": [
                    {"id": "", "at": 120, "color": "cream", "name": "End"},
                    {"id": "r1", "at": 30, "length": 10},
                    {"id": "", "at": 0},
                ],
            })),
        ),
        (
            "set_markers of a marker of each colour",
            vec![],
            Op::SetMarkers {
                timeline: "t1".into(),
                clip: None,
                markers: MarkerColor::ALL
                    .iter()
                    .zip((0..).step_by(10))
                    .map(|(color, at)| Marker {
                        color: *color,
                        name: color.name().into(),
                        ..marker("", at)
                    })
                    .collect(),
            },
        ),
        (
            "set_markers of a clip, of none, which takes them all away",
            vec![
                add_marker(Some("c1"), marker("r1", 15360)),
                add_marker(Some("c1"), marker("r2", 30720)),
            ],
            written_op(json!({"op": "set_markers", "timeline": "t1", "clip": "c1", "markers": []})),
        ),
        (
            "set_timeline of the timecode that it starts at",
            vec![],
            written_op(json!({
                "op": "set_timeline", "id": "t1",
                "start_timecode": {"frame": 90000, "drop_frame": false},
            })),
        ),
        (
            "set_timeline of a rate with a timecode that drops frames",
            vec![],
            written_op(json!({
                "op": "set_timeline", "id": "t1", "rate": {"num": 30000, "den": 1001},
                "start_timecode": {"frame": 107_892, "drop_frame": true},
            })),
        ),
        (
            "set_timeline back to 00:00:00:00, which a timeline is written without",
            vec![written_op(json!({
                "op": "set_timeline", "id": "t1", "start_timecode": {"frame": 90000},
            }))],
            written_op(json!({
                "op": "set_timeline", "id": "t1",
                "start_timecode": {"frame": 0, "drop_frame": false},
            })),
        ),
        (
            "set_clip of a name of its own",
            vec![],
            written_op(json!({
                "op": "set_clip", "timeline": "t1", "id": "c1", "name": "Interview, take 2",
            })),
        ),
        (
            "set_clip of no name, for the name of its media",
            vec![name_c1],
            written_op(json!({"op": "set_clip", "timeline": "t1", "id": "c1", "name": null})),
        ),
        ("set_media_timecode", vec![], timed.clone()),
        (
            "set_media_timecode of a file that says none",
            vec![timed],
            written_op(json!({"op": "set_media_timecode", "id": "m1"})),
        ),
        (
            "set_media_timecode of the time reference of sound alone",
            vec![recorded.clone()],
            referenced.clone(),
        ),
        (
            "set_media_timecode of sound alone whose file says no time reference",
            vec![recorded, referenced],
            written_op(json!({"op": "set_media_timecode", "id": "m9"})),
        ),
        (
            "add_timeline that starts at one hour, with markers",
            vec![],
            written_op(json!({
                "op": "add_timeline",
                "timeline": {
                    "id": "", "name": "Cut", "rate": {"num": 24000, "den": 1001},
                    "width": 1920, "height": 1080, "sample_rate": 48000, "tracks": [],
                    "start_timecode": {"frame": 86400, "drop_frame": false},
                    "markers": [{"id": "", "at": 240, "name": "Chapter 2"},
                                {"id": "", "at": 0, "name": "Chapter 1"}],
                },
            })),
        ),
        (
            "insert_clip of a clip with a name of its own and markers",
            vec![],
            Op::InsertClip {
                timeline: "t1".into(),
                track: "V1".into(),
                clip: named,
            },
        ),
    ]
}

/// A still of `width` by `height` pixels, turned by `rotation` to be shown upright, as it is
/// added with no id.
fn still_media(name: &str, width: u32, height: u32, rotation: i16) -> Op {
    let mut media = columbina_model::Media::clone(&Project::sample().media[0]);
    media.id = String::new();
    media.name = name.into();
    media.path = format!("C:/photos/{name}");
    media.facts.audio = None;
    let video = media.facts.video.as_mut().unwrap();
    video.still = true;
    (video.width, video.height, video.rotation) = (width, height, rotation);
    video.codec = "mjpeg".into();
    Op::AddMedia { media, index: None }
}

/// A photo of `media` as a client writes it: no id, one version that changes nothing,
/// unrated, not flagged and with no label.
fn new_photo(media: &str) -> serde_json::Value {
    serde_json::json!({
        "id": "", "media": media,
        "versions": [{
            "name": "Version 1",
            "grade": {"nodes": [], "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}]},
            "frame": {"crop": null, "angle": 0, "turns": 0, "flip_horizontal": false, "flip_vertical": false},
        }],
        "version": 0, "rating": 0, "flag": "none", "label": null,
    })
}

/// The stills m9 (6000 × 4000) and m10 (4000 × 3000, turned a quarter to be upright), and the
/// album l11, Trip, with nothing in it.
fn stills_and_an_album() -> Vec<Op> {
    vec![
        still_media("lake.jpg", 6000, 4000, 0),
        still_media("tower.jpg", 4000, 3000, 90),
        written_op(serde_json::json!({
            "op": "add_album", "album": {"id": "", "name": "Trip", "photos": []},
        })),
    ]
}

/// `stills_and_an_album`, and the photos p12 of m9 and p13 of m10 in Trip, with the album l14,
/// Picks, holding p13.
fn photos_in_albums() -> Vec<Op> {
    let mut ops = stills_and_an_album();
    let mut photos = serde_json::json!([
        {"photo": new_photo("m9"), "albums": [{"album": "l11"}]},
        {"photo": new_photo("m10"), "albums": [{"album": "l11"}]},
    ]);
    photos[1]["photo"]["rating"] = 2.into();
    ops.push(written_op(
        serde_json::json!({"op": "add_photos", "photos": photos}),
    ));
    ops.push(written_op(serde_json::json!({
        "op": "add_album", "album": {"id": "", "name": "Picks", "photos": ["p13"]},
    })));
    ops
}

/// `photos_in_albums` with `then` after it.
fn photos_then(then: Op) -> Vec<Op> {
    let mut ops = photos_in_albums();
    ops.push(then);
    ops
}

/// `photos_in_albums`, with Paris (l15) inside Trip and the Louvre (l16), holding p12, inside
/// Paris.
fn albums_in_albums() -> Vec<Op> {
    photos_then(written_op(serde_json::json!({
        "op": "add_album", "album": {"id": "", "name": "Paris", "parent": "l11", "photos": []},
    })))
    .into_iter()
    .chain([written_op(serde_json::json!({
        "op": "add_album", "album": {"id": "", "name": "Louvre", "parent": "l15", "photos": ["p12"]},
    }))])
    .collect()
}

/// A live photo of m9 that plays m1, whose current version is Apple's edit of it: the still
/// m10 with its own live video, m1; with keywords, a title, a caption, a time and a place.
fn live_photo() -> serde_json::Value {
    let mut photo = new_photo("m9");
    let mut edit = photo["versions"][0].clone();
    edit["name"] = "Apple edit".into();
    edit["media"] = "m10".into();
    edit["live_video"] = "m1".into();
    photo["versions"].as_array_mut().unwrap().push(edit);
    photo["version"] = 1.into();
    photo["live_video"] = "m1".into();
    photo["keywords"] = serde_json::json!(["Lake", "Morning"]);
    photo["title"] = "Geneva".into();
    photo["caption"] = "From the jetty".into();
    photo["time"] = serde_json::json!({"utc": 1_700_000_000, "offset": 60});
    photo["place"] = serde_json::json!({"latitude": 46.2, "longitude": 6.15});
    photo["flag"] = "pick".into();
    photo
}

/// The grade of the photo p12 (that of its current version).
fn photo_grade() -> serde_json::Value {
    serde_json::json!({"level": "photo", "photo": "p12"})
}

/// The examples of the photos of a project, their versions and their albums (schema 6).
#[allow(clippy::too_many_lines)]
fn photo_examples() -> Vec<(&'static str, Vec<Op>, Op)> {
    // A corrector as the engine writes one, with every setting.
    let corrector = |id: &str, label: &str| {
        let mut node = Node::corrector(id);
        node.label = label.into();
        serde_json::to_value(node).unwrap()
    };
    let mut base = corrector("n7", "Base");
    base["params"]["primaries"]["saturation"] = 70.into();
    let mut first =
        serde_json::json!({"photo": new_photo("m9"), "albums": [{"album": "l11", "at": 0}]});
    first["photo"]["flag"] = "pick".into();
    let mut second =
        serde_json::json!({"photo": new_photo("m10"), "index": 0, "albums": [{"album": "l11"}]});
    second["photo"]["rating"] = 3.into();
    second["photo"]["label"] = "teal".into();
    let copy = written_op(serde_json::json!({"op": "add_version", "photo": "p12", "index": 0}));
    let warm = written_op(serde_json::json!({
        "op": "add_version", "photo": "p12",
        "look": {
            "name": "Warm",
            "grade": {
                "nodes": [corrector("n7", "Warm")],
                "links": [
                    {"from": "source", "to": "n7", "kind": "rgb", "input": 0},
                    {"from": "n7", "to": "output", "kind": "rgb", "input": 0},
                ],
            },
            "frame": {"crop": {"x": 0, "y": 500, "width": 6000, "height": 3000}, "angle": 0, "turns": 0, "flip_horizontal": false, "flip_vertical": false},
        },
    }));
    vec![
        (
            "add_photos of two stills into an album, one before the other",
            stills_and_an_album(),
            written_op(serde_json::json!({"op": "add_photos", "photos": [first, second]})),
        ),
        (
            "remove_photos taken out of every album",
            photos_in_albums(),
            written_op(serde_json::json!({"op": "remove_photos", "photos": ["p13", "p12"]})),
        ),
        (
            "set_photos of ratings, a flag and labels of two photos",
            photos_in_albums(),
            written_op(serde_json::json!({"op": "set_photos", "photos": [
                {"id": "p12", "rating": 4, "flag": "pick", "label": null},
                {"id": "p13", "rating": 5, "label": "olive"},
            ]})),
        ),
        (
            "set_photo_frame of a crop of a photo turned a quarter, flipped and straightened",
            photos_in_albums(),
            written_op(serde_json::json!({
                "op": "set_photo_frame", "photo": "p13",
                "frame": {
                    "crop": {"x": 100, "y": 50, "width": 3800, "height": 2900.5},
                    "angle": -2.5, "turns": 1, "flip_horizontal": true, "flip_vertical": false,
                },
            })),
        ),
        (
            "set_photo_lens of a profile named, its amounts, one's own and a Transform",
            photos_in_albums(),
            written_op(serde_json::json!({
                "op": "set_photo_lens", "photo": "p13",
                "lens": {
                    "profile": {
                        "kind": "named", "maker": "Canon", "model": "Canon EF 24-105mm f/4L IS USM",
                    },
                    "distortion": 1.0, "tca": 0.5, "vignetting": 1.25,
                    "manual_distortion": -0.25, "manual_vignetting": 0.5,
                    "transform": {
                        "vertical": 0.5, "horizontal": -0.25, "rotate": 1.5, "scale": 1.125,
                        "aspect": 0.0,
                    },
                },
            })),
        ),
        (
            "add_version as a copy of the current one, before it",
            photos_in_albums(),
            copy.clone(),
        ),
        (
            "add_version of a look given whole, at the end",
            photos_in_albums(),
            warm.clone(),
        ),
        (
            "remove_version that is before the current one",
            photos_then(copy.clone()),
            written_op(serde_json::json!({"op": "remove_version", "photo": "p12", "index": 0})),
        ),
        (
            "set_version of a name",
            photos_then(copy),
            written_op(
                serde_json::json!({"op": "set_version", "photo": "p12", "index": 0, "name": "Final"}),
            ),
        ),
        (
            "choose_version of another look",
            photos_then(warm),
            written_op(serde_json::json!({"op": "choose_version", "photo": "p12", "index": 1})),
        ),
        (
            "add_album holding photos, first in the list",
            photos_in_albums(),
            written_op(serde_json::json!({
                "op": "add_album", "album": {"id": "", "name": "Best", "photos": ["p13", "p12"]},
                "index": 0,
            })),
        ),
        (
            "remove_album whose photos stay",
            photos_in_albums(),
            written_op(serde_json::json!({"op": "remove_album", "id": "l11"})),
        ),
        (
            "set_album of a name and its photos",
            photos_in_albums(),
            written_op(
                serde_json::json!({"op": "set_album", "id": "l14", "name": "Selects", "photos": ["p12", "p13"]}),
            ),
        ),
        (
            "move_album to the start",
            photos_in_albums(),
            written_op(serde_json::json!({"op": "move_album", "id": "l14", "index": 0})),
        ),
        (
            "add_photos of a live photo whose Apple edit is a version of another still",
            stills_and_an_album(),
            written_op(
                serde_json::json!({"op": "add_photos", "photos": [{"photo": live_photo()}]}),
            ),
        ),
        (
            "set_photos of keywords, a title, a caption, a time, a place and a live video",
            photos_in_albums(),
            written_op(serde_json::json!({"op": "set_photos", "photos": [
                {
                    "id": "p12", "keywords": ["Lake", "人物/Ada"], "title": "Morning",
                    "caption": "Before the wind", "time": {"utc": 1_700_000_000, "offset": 60},
                    "place": {"latitude": 46.2, "longitude": 6.15, "altitude": 372.0},
                    "live_video": "m1",
                },
                {"id": "p13", "time": null, "place": {"latitude": -33.86, "longitude": 151.2}},
            ]})),
        ),
        (
            "set_version of the still that it starts from and the live video that it plays",
            photos_then(written_op(
                serde_json::json!({"op": "add_version", "photo": "p12", "index": 0}),
            )),
            written_op(serde_json::json!({
                "op": "set_version", "photo": "p12", "index": 0, "media": "m10", "live_video": "m1",
            })),
        ),
        (
            "add_album inside another album, first among the albums there",
            albums_in_albums(),
            written_op(serde_json::json!({
                "op": "add_album",
                "album": {"id": "", "name": "Lyon", "parent": "l11", "photos": ["p13"]},
                "index": 0,
            })),
        ),
        (
            "remove_album with the albums inside it",
            albums_in_albums(),
            written_op(serde_json::json!({"op": "remove_album", "id": "l11"})),
        ),
        (
            "move_album with the albums inside it into another album",
            albums_in_albums(),
            written_op(serde_json::json!({
                "op": "move_album", "id": "l15", "parent": "l14", "index": 0,
            })),
        ),
        (
            "move_album to the top level, between two",
            albums_in_albums(),
            written_op(serde_json::json!({
                "op": "move_album", "id": "l16", "parent": null, "index": 1,
            })),
        ),
        (
            "put_photos into an album at its start",
            photos_in_albums(),
            written_op(
                serde_json::json!({"op": "put_photos", "album": "l14", "photos": ["p12"], "at": 0}),
            ),
        ),
        (
            "take_photos out of an album",
            photos_in_albums(),
            written_op(serde_json::json!({"op": "take_photos", "album": "l11", "photos": ["p12"]})),
        ),
        (
            "move_photos within an album",
            photos_in_albums(),
            written_op(
                serde_json::json!({"op": "move_photos", "album": "l11", "photos": ["p13"], "at": 0}),
            ),
        ),
        (
            "add_node to the grade of a photo",
            photos_in_albums(),
            written_op(serde_json::json!({
                "op": "add_node", "grade": photo_grade(),
                "node": corrector("", ""),
                "links": [
                    {"from": "source", "to": "", "kind": "rgb", "input": 0},
                    {"from": "", "to": "output", "kind": "rgb", "input": 0},
                ],
            })),
        ),
        (
            "set_grade of a photo",
            photos_in_albums(),
            written_op(serde_json::json!({
                "op": "set_grade", "grade": photo_grade(),
                "value": {
                    "nodes": [base],
                    "links": [
                        {"from": "source", "to": "n7", "kind": "rgb", "input": 0},
                        {"from": "n7", "to": "output", "kind": "rgb", "input": 0},
                    ],
                },
            })),
        ),
        (
            "add_node of the node of the Photo tab first in the grade of a photo, taking what the \
             source fed, as the first slider moved adds it",
            photos_then(graded_photo()),
            written_op(serde_json::json!({
                "op": "add_node", "grade": photo_grade(),
                "node": photo_tab_node("", 1.0, 25.0),
                "index": 0,
                "links": [
                    {"from": "source", "to": "", "kind": "rgb", "input": 0},
                    {"from": "", "to": "n7", "kind": "rgb", "input": 0},
                ],
            })),
        ),
        (
            "set_node of sliders of the Photo tab, the others kept",
            {
                let mut setup = photos_then(graded_photo());
                setup.push(written_op(serde_json::json!({
                    "op": "add_node", "grade": photo_grade(),
                    "node": photo_tab_node("n8", 1.0, 25.0),
                    "index": 0,
                    "links": [
                        {"from": "source", "to": "n8", "kind": "rgb", "input": 0},
                        {"from": "n8", "to": "n7", "kind": "rgb", "input": 0},
                    ],
                })));
                setup
            },
            written_op(serde_json::json!({
                "op": "set_node", "grade": photo_grade(), "id": "n8",
                "params": {"exposure": -0.5, "texture": 40, "dehaze": 15},
            })),
        ),
        (
            "set_version of the last preset applied, of a slider and a node, as applying it keeps it",
            photos_then(graded_photo()),
            applied_preset(),
        ),
        (
            "set_version of no preset applied",
            {
                let mut setup = photos_then(graded_photo());
                setup.push(applied_preset());
                setup
            },
            written_op(serde_json::json!({
                "op": "set_version", "photo": "p12", "index": 0, "preset": null,
            })),
        ),
        (
            "add_layer of a pixel layer to a version of no layers, which makes its stack with \
             the grade layer",
            photos_in_albums(),
            pixel_layer(),
        ),
        (
            "add_layer of an adjustment layer of a corrector below the grade layer, its links put \
             in order",
            photos_then(pixel_layer()),
            written_op(serde_json::json!({
                "op": "add_layer", "photo": "p12",
                "layer": {
                    "id": "", "name": "Warm",
                    "content": {"kind": "adjust", "grade": {
                        "nodes": [corrector("n7", "Warm")],
                        "links": [
                            {"from": "n7", "to": "output", "kind": "rgb", "input": 0},
                            {"from": "source", "to": "n7", "kind": "rgb", "input": 0},
                        ],
                    }},
                },
            })),
        ),
        (
            "remove_layer of the last layer beside the grade layer, which empties the stack",
            photos_then(pixel_layer()),
            written_op(serde_json::json!({"op": "remove_layer", "photo": "p12", "layer": "y15"})),
        ),
        (
            "set_layer of the name, the opacity, the blend and the mask of a layer",
            photos_then(pixel_layer()),
            written_op(serde_json::json!({
                "op": "set_layer", "photo": "p12", "layer": "y15", "name": "Sky",
                "opacity": 0.5, "blend": "multiply", "mask": {"pixels": set_hash("b2")},
            })),
        ),
        (
            "set_layer of the content of a beauty layer with no analysis, which keeps its own",
            photos_then(beauty_layer()),
            written_op(serde_json::json!({
                "op": "set_layer", "photo": "p12", "layer": "y15",
                "content": {
                    "kind": "beauty", "smoothing": 0.5, "texture": 1.0, "brighten": 0.15,
                    "eyes": 0.25, "teeth": 0.3, "blemishes": "red",
                },
            })),
        ),
        (
            "move_layer of the grade layer below a pixel layer",
            photos_then(pixel_layer()),
            written_op(serde_json::json!({
                "op": "move_layer", "photo": "p12", "layer": "grade", "index": 0,
            })),
        ),
        (
            "set_photo_selection of a mask of the picture",
            photos_in_albums(),
            written_op(serde_json::json!({
                "op": "set_photo_selection", "photo": "p12",
                "selection": {"mask": set_hash("c3")},
            })),
        ),
        (
            "set_photo_effects of sharpening and grain",
            photos_in_albums(),
            written_op(serde_json::json!({
                "op": "set_photo_effects", "photo": "p13",
                "effects": {
                    "sharpen": {"amount": 0.4, "radius": 1.0, "detail": 0.25, "masking": 0.0},
                    "grain": {"amount": 0.2, "size": 0.25, "roughness": 0.5},
                },
            })),
        ),
        (
            "add_node to the grade of an adjustment layer",
            photos_then(adjust_layer()),
            written_op(serde_json::json!({
                "op": "add_node", "grade": {"level": "layer", "photo": "p12", "layer": "y15"},
                "node": corrector("", ""),
                "links": [
                    {"from": "source", "to": "", "kind": "rgb", "input": 0},
                    {"from": "", "to": "output", "kind": "rgb", "input": 0},
                ],
            })),
        ),
    ]
}

/// A hash of the pixel store: the two hexadecimal digits `byte`, 32 times.
fn set_hash(byte: &str) -> String {
    byte.repeat(32)
}

/// `add_layer` to p12 of a pixel layer, y15, which makes its stack with the grade layer.
fn pixel_layer() -> Op {
    written_op(serde_json::json!({
        "op": "add_layer", "photo": "p12",
        "layer": {"id": "", "content": {"kind": "pixel", "pixels": set_hash("a1")}},
    }))
}

/// `add_layer` to p12 of a beauty layer, y15, of the analysis `d4…`, as Natural sets it.
fn beauty_layer() -> Op {
    written_op(serde_json::json!({
        "op": "add_layer", "photo": "p12",
        "layer": {"id": "", "content": {
            "kind": "beauty", "analysis": set_hash("d4"), "style": "natural",
            "smoothing": 0.35, "texture": 1.0, "brighten": 0.15, "eyes": 0.25, "teeth": 0.3,
            "blemishes": "red",
        }},
    }))
}

/// `add_layer` to p12 of an adjustment layer, y15, whose grade has no node.
fn adjust_layer() -> Op {
    written_op(serde_json::json!({
        "op": "add_layer", "photo": "p12",
        "layer": {"id": "", "content": {"kind": "adjust", "grade": {
            "nodes": [],
            "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}],
        }}},
    }))
}

/// `set_version` of p12 to the last preset applied to it being Warm Film at 60: Exposure from 0
/// to 0.5, and n7, the corrector of its grade, at that amount.
fn applied_preset() -> Op {
    let mut node = serde_json::to_value(Node::corrector("n7")).unwrap();
    node["params"]["primaries"]["saturation"] = 70.into();
    written_op(serde_json::json!({
        "op": "set_version", "photo": "p12", "index": 0,
        "preset": {
            "preset": "builtin:film_warm", "name": "Warm Film", "amount": 60.0,
            "look": {
                "basic": {"exposure": 0.5},
                "grade": {
                    "nodes": [node],
                    "links": [
                        {"from": "source", "to": "n7", "kind": "rgb", "input": 0},
                        {"from": "n7", "to": "output", "kind": "rgb", "input": 0},
                    ],
                },
            },
            "base": {"exposure": 0.0},
        },
    }))
}

/// `set_grade` of the grade of p12 to one corrector, n7, between the source and the output.
fn graded_photo() -> Op {
    let mut base = serde_json::to_value(Node::corrector("n7")).unwrap();
    base["params"]["primaries"]["saturation"] = 70.into();
    written_op(serde_json::json!({
        "op": "set_grade", "grade": photo_grade(),
        "value": {
            "nodes": [base],
            "links": [
                {"from": "source", "to": "n7", "kind": "rgb", "input": 0},
                {"from": "n7", "to": "output", "kind": "rgb", "input": 0},
            ],
        },
    }))
}

/// The node of the Photo tab, `id`, as a client writes it: every slider, Exposure and Shadows
/// moved.
fn photo_tab_node(id: &str, exposure: f64, shadows: f64) -> serde_json::Value {
    let mut node = serde_json::to_value(Node::new(id, Kind::Photo)).unwrap();
    node["params"]["exposure"] = exposure.into();
    node["params"]["shadows"] = shadows.into();
    node
}

/// A stabilizer of c1, the picture on V1, measured for Similarity over its first three frames
/// on frames of 1280 × 720.
fn measured_stabilizer() -> Op {
    written_op(serde_json::json!({
        "op": "set_stabilize", "timeline": "t1", "clip": "c1",
        "value": {
            "method": "similarity", "camera_lock": false, "zoom": true,
            "cropping_ratio": 0.5, "smooth": 0.25, "strength": 1.0,
            "analysis": {"method": "similarity", "size": [1280, 720], "path": {
                "0": [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0],
                "1": [2.5, -1.25, 1.001, 0.002, 1.0, 0.0, 0.0, 0.0],
                "2": [4.75, 0.5, 0.999, -0.001, 1.0, 0.0, 0.0, 0.0],
            }},
        },
    }))
}

/// The examples of the operation on the stabilizer of a clip.
fn stabilize_examples() -> Vec<(&'static str, Vec<Op>, Op)> {
    vec![
        (
            "set_stabilize of a stabilizer with what its analysis measured",
            vec![],
            measured_stabilizer(),
        ),
        (
            "set_stabilize of other controls of a stabilizer, its analysis kept",
            vec![measured_stabilizer()],
            written_op(serde_json::json!({
                "op": "set_stabilize", "timeline": "t1", "clip": "c1",
                "value": {
                    "method": "translation", "camera_lock": true, "zoom": false,
                    "cropping_ratio": 0.8, "smooth": 0.75, "strength": -0.5,
                    "analysis": {"method": "similarity", "size": [1280, 720], "path": {
                        "0": [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0],
                        "1": [2.5, -1.25, 1.001, 0.002, 1.0, 0.0, 0.0, 0.0],
                        "2": [4.75, 0.5, 0.999, -0.001, 1.0, 0.0, 0.0, 0.0],
                    }},
                },
            })),
        ),
        (
            "set_stabilize of the controls of a clip that is not measured yet",
            vec![],
            written_op(serde_json::json!({
                "op": "set_stabilize", "timeline": "t1", "clip": "c1",
                "value": {
                    "method": "perspective", "camera_lock": false, "zoom": true,
                    "cropping_ratio": 0.5, "smooth": 0.25, "strength": 1.0,
                },
            })),
        ),
        (
            "set_stabilize of none, which takes the stabilizer away",
            vec![measured_stabilizer()],
            written_op(serde_json::json!({
                "op": "set_stabilize", "timeline": "t1", "clip": "c1", "value": null,
            })),
        ),
        (
            "set_stabilize_settings of a clip without a stabilizer, which is given one",
            vec![],
            written_op(serde_json::json!({
                "op": "set_stabilize_settings", "timeline": "t1", "clip": "c1",
                "settings": {"camera_lock": true, "zoom": false},
            })),
        ),
        (
            "set_stabilize_settings of the Smooth and the Strength, the analysis kept",
            vec![measured_stabilizer()],
            written_op(serde_json::json!({
                "op": "set_stabilize_settings", "timeline": "t1", "clip": "c1",
                "settings": {"smooth": 0.6, "strength": 0.8},
            })),
        ),
        (
            "set_stabilize_settings of the Method, the analysis kept for another Method",
            vec![measured_stabilizer()],
            written_op(serde_json::json!({
                "op": "set_stabilize_settings", "timeline": "t1", "clip": "c1",
                "settings": {"method": "perspective"},
            })),
        ),
    ]
}

/// An operation written as a client writes it.
fn written_op(value: serde_json::Value) -> Op {
    serde_json::from_value(value).unwrap()
}

/// `set_clip` of c1, the picture on V1, to half its speed with Frame Blend: every second frame
/// of it then lies halfway between two pictures of m1.
fn blended() -> Op {
    written_op(serde_json::json!({
        "op": "set_clip", "timeline": "t1", "id": "c1",
        "speed": { "num": 1, "den": 2 }, "retime_process": "frame_blend",
    }))
}

/// The examples of the operations on sound (T2), over a second track of sound A2 and, where they
/// need them, a bus B2, a VCA, a group, inserts and a crossfade on A1.
#[allow(clippy::too_many_lines)]
fn sound_examples() -> Vec<(&'static str, Vec<Op>, Op)> {
    use serde_json::json;
    let a2 = Op::AddTrack {
        timeline: "t1".into(),
        track: Track::new("", TrackKind::Audio),
        index: None,
    };
    let b2 = written_op(json!({"op": "add_bus", "timeline": "t1", "bus": {"id": "",
        "name": "Music", "color": "#40c080ff", "format": "stereo",
        "strip": {"outputs": [{"bus": "B1"}]}}}));
    let vca = written_op(json!({"op": "add_vca", "timeline": "t1",
        "vca": {"id": "", "name": "Dialogue"}}));
    let group = written_op(json!({"op": "add_track_group", "timeline": "t1",
        "group": {"id": "", "name": "Dialogue", "members": ["A1", "A2"]}}));
    let gains = |of: serde_json::Value| -> Vec<Op> {
        [-3, -6]
            .into_iter()
            .map(|db| {
                written_op(json!({"op": "add_insert", "timeline": "t1", "of": of,
                "insert": {"effect": {"kind": "gain", "gain_db": db}}}))
            })
            .collect()
    };
    let mut tail = Clip::of_media("tail", "m1", at(4), 100, 50);
    tail.link = None;
    let crossfade = vec![
        Op::InsertClip {
            timeline: "t1".into(),
            track: "A1".into(),
            clip: tail,
        },
        written_op(
            json!({"op": "add_transition", "timeline": "t1", "track": "A1",
            "transition": {"id": "fade", "kind": "crossfade", "left": "c2", "right": "tail",
                "length": 10, "align": "center"}}),
        ),
    ];
    vec![
        (
            "set_track_audio of a fader, a pan and a Ducker that A2 drives",
            vec![a2.clone()],
            written_op(
                json!({"op": "set_track_audio", "timeline": "t1", "track": "A1",
                "patch": {"mute": true, "strip": {"fader_db": -6, "pan": {"x": 0.25},
                    "track_fx": {"sources": [{"track": "A2"}], "amount_db": 12}}}}),
            ),
        ),
        (
            "set_track_audio of a format, which sets the channels",
            vec![a2.clone()],
            written_op(
                json!({"op": "set_track_audio", "timeline": "t1", "track": "A2",
                "patch": {"format": "mono"}}),
            ),
        ),
        (
            "add_bus",
            vec![],
            written_op(json!({"op": "add_bus", "timeline": "t1", "bus": {"id": "",
                "name": "Effects", "color": "#c04080ff", "format": "5.1",
                "strip": {"outputs": [{"bus": "B1"}],
                    "inserts": [{"effect": {"kind": "limiter", "ceiling_db": -1}}]}}})),
        ),
        (
            "remove_bus",
            vec![b2.clone()],
            written_op(json!({"op": "remove_bus", "timeline": "t1", "id": "B2"})),
        ),
        (
            "set_bus",
            vec![b2.clone()],
            written_op(json!({"op": "set_bus", "timeline": "t1", "id": "B2",
                "patch": {"name": "Score", "mute": true, "strip": {"fader_db": -3}}})),
        ),
        (
            "add_vca",
            vec![],
            written_op(json!({"op": "add_vca", "timeline": "t1",
                "vca": {"id": "", "name": "All", "fader_db": -2}})),
        ),
        (
            "remove_vca",
            vec![vca.clone()],
            written_op(json!({"op": "remove_vca", "timeline": "t1", "id": "VCA1"})),
        ),
        (
            "set_vca",
            vec![vca],
            written_op(json!({"op": "set_vca", "timeline": "t1", "id": "VCA1",
                "patch": {"fader_db": -4.5, "solo": true}})),
        ),
        (
            "add_track_group",
            vec![a2.clone()],
            written_op(json!({"op": "add_track_group", "timeline": "t1",
                "group": {"id": "", "name": "Dialogue", "members": ["A1", "A2"],
                    "linked": ["fader", "mute"]}})),
        ),
        (
            "remove_track_group",
            vec![a2.clone(), group.clone()],
            written_op(json!({"op": "remove_track_group", "timeline": "t1", "id": "TG1"})),
        ),
        (
            "set_track_group",
            vec![a2, group],
            written_op(
                json!({"op": "set_track_group", "timeline": "t1", "id": "TG1",
                "patch": {"active": false, "linked": ["fader"]}}),
            ),
        ),
        (
            "add_insert of a strip, given an id",
            gains(json!({"track": "A1"})),
            written_op(
                json!({"op": "add_insert", "timeline": "t1", "of": {"track": "A1"},
                "insert": {"effect": {"kind": "de_esser"}}, "index": 1}),
            ),
        ),
        (
            "add_insert of a clip",
            vec![],
            written_op(
                json!({"op": "add_insert", "timeline": "t1", "of": {"clip": "c2"},
                "insert": {"effect": {"kind": "pitch", "semitones": 3}}}),
            ),
        ),
        (
            "set_insert in place of another",
            gains(json!({"bus": "B1"})),
            written_op(
                json!({"op": "set_insert", "timeline": "t1", "of": {"bus": "B1"},
                "slot": 0, "insert": {"on": false, "effect": {"kind": "soft_clipper"}}}),
            ),
        ),
        (
            "set_insert to take one away",
            gains(json!({"track": "A1"})),
            written_op(
                json!({"op": "set_insert", "timeline": "t1", "of": {"track": "A1"},
                "slot": 0, "insert": null}),
            ),
        ),
        (
            "move_insert",
            gains(json!({"track": "A1"})),
            written_op(
                json!({"op": "move_insert", "timeline": "t1", "of": {"track": "A1"},
                "from": 1, "to": 0}),
            ),
        ),
        (
            "set_clip of the sound of schema 4",
            vec![],
            written_op(json!({"op": "set_clip", "timeline": "t1", "id": "c2",
                "eq": {"on": true, "bands": [
                    {"on": true, "kind": "high_pass", "freq": 80, "gain_db": 0, "q": 0.7},
                    {"kind": "bell", "freq": 400, "gain_db": -3, "q": 1},
                    {"kind": "bell", "freq": 3000, "gain_db": 2, "q": 1},
                    {"kind": "high_shelf", "freq": 10000, "gain_db": 0, "q": 0.7}]},
                "effects": [{"effect": {"kind": "gain", "gain_db": 2}}],
                "pitch_correction": true, "pitch": {"semitones": -2, "cents": 25},
                "channels": [{"source": {"stream": 1, "channel": 1}},
                    {"source": {"stream": 1, "channel": 0}, "level_db": -3}]})),
        ),
        (
            "set_transition of the levels of a crossfade",
            crossfade,
            written_op(
                json!({"op": "set_transition", "timeline": "t1", "id": "fade",
                "fade_in_level_db": 3, "fade_out_level_db": -3}),
            ),
        ),
        (
            "set_timeline_audio",
            vec![b2.clone()],
            written_op(json!({"op": "set_timeline_audio", "timeline": "t1",
                "patch": {"monitor": "B2", "exclusive_solo": true,
                    "loudness": {"standard": "youtube", "target": -14}}})),
        ),
        (
            "set_lane of a fader",
            vec![],
            written_op(
                json!({"op": "set_lane", "timeline": "t1", "of": {"track": "A1"},
                "path": "fader_db", "lane": {"points": [
                    {"at": {"ticks": 0, "scale": 48000}, "value": -10},
                    {"at": {"ticks": 48000, "scale": 48000}, "value": 0}]}}),
            ),
        ),
        (
            "set_lane of null, of the mute of a bus",
            vec![
                b2,
                written_op(
                    json!({"op": "set_lane", "timeline": "t1", "of": {"bus": "B2"},
                    "path": "mute", "lane": {"points": [
                        {"at": {"ticks": 24000, "scale": 48000}, "value": 1}], "kind": "switch"}}),
                ),
            ],
            written_op(
                json!({"op": "set_lane", "timeline": "t1", "of": {"bus": "B2"},
                "path": "mute", "lane": null}),
            ),
        ),
        (
            "splice_lane",
            vec![written_op(
                json!({"op": "set_lane", "timeline": "t1", "of": {"track": "A1"},
                "path": "pan.x", "lane": {"points": [
                    {"at": {"ticks": 0, "scale": 48000}, "value": -1},
                    {"at": {"ticks": 4800, "scale": 48000}, "value": 0},
                    {"at": {"ticks": 9600, "scale": 48000}, "value": 1}]}}),
            )],
            written_op(
                json!({"op": "splice_lane", "timeline": "t1", "of": {"track": "A1"},
                "path": "pan.x", "at": 1, "remove": 1, "points": [
                    {"at": {"ticks": 2400, "scale": 48000}, "value": 0.5},
                    {"at": {"ticks": 7200, "scale": 48000}, "value": -0.5}]}),
            ),
        ),
    ]
}

/// The grade of c1.
fn c1() -> Target {
    Target::Clip {
        timeline: "t1".into(),
        clip: "c1".into(),
    }
}

/// Put a corrector, n9 in the base, between the source and the output of the grade of c1.
fn first_node() -> Op {
    Op::AddNode {
        grade: c1(),
        node: Node::corrector(""),
        index: None,
        links: vec![Link::rgb("source", ""), Link::rgb("", "output")],
    }
}

/// Add group k9 (k10 after `first_node`), with no clip in it.
fn group(name: &str) -> Op {
    Op::AddGroup {
        group: Group::new("", name),
        index: None,
    }
}

/// A shot match, whole.
fn shot_match() -> serde_json::Value {
    serde_json::json!({
        "gamma": {"r": 0.95, "g": 1, "b": 1.08},
        "gain": {"r": 1.1, "g": 1, "b": 0.92},
        "offset": {"r": 0.01, "g": 0, "b": -0.015},
        "contrast": 1.1,
        "pivot": 0.435,
    })
}

/// Set the shot match of n9, the node of `first_node`.
fn set_shot_match(value: serde_json::Value) -> Op {
    let mut params = serde_json::Map::new();
    params.insert("shot_match".into(), value);
    Op::SetNode {
        grade: c1(),
        id: "n9".into(),
        label: None,
        enabled: None,
        locked: None,
        pos: None,
        params: Some(params.into()),
    }
}

/// Three keys on the saturation of n9, the node of `first_node`: the second eased out and in.
fn saturation_keys() -> Op {
    let third = 1.0 / 3.0;
    let key = |frame: i64, value: f64, interp: Interp| Key {
        frame,
        value,
        interp,
    };
    Op::SetKeys {
        grade: c1(),
        id: "n9".into(),
        path: "primaries.saturation".into(),
        param: Param::Keys(vec![
            key(0, 50.0, Interp::Linear),
            key(
                24,
                80.0,
                Interp::Bezier {
                    out: [third, 0.0],
                    into: [third, 10.0],
                },
            ),
            key(48, 50.0, Interp::Linear),
        ]),
    }
}

/// Keys of how far c1 is moved right: it eases from the left edge to where it is fitted.
fn position_keys() -> Op {
    let third = 1.0 / 3.0;
    Op::SetClipKeys {
        timeline: "t1".into(),
        id: "c1".into(),
        path: "transform.x".into(),
        param: Param::Keys(vec![
            Key {
                frame: 0,
                value: -0.5,
                interp: Interp::Bezier {
                    out: [third, 0.0],
                    into: [third, 0.0],
                },
            },
            Key {
                frame: 24,
                value: 0.0,
                interp: Interp::Linear,
            },
        ]),
    }
}

/// Set n9, the node of `first_node`, by `params`.
/// Keys of the size of the letters of the title c8: they grow over its first second.
fn size_keys() -> Op {
    Op::SetClipKeys {
        timeline: "t1".into(),
        id: "c8".into(),
        path: "title.size".into(),
        param: Param::Keys(vec![
            Key {
                frame: 0,
                value: 48.0,
                interp: Interp::Linear,
            },
            Key {
                frame: 24,
                value: 96.0,
                interp: Interp::Hold,
            },
        ]),
    }
}

/// Keys of how far down the anchor of the title c8 is: it rises from below the picture.
fn anchor_keys() -> Op {
    Op::SetClipKeys {
        timeline: "t1".into(),
        id: "c8".into(),
        path: "title.y".into(),
        param: Param::Keys(vec![
            Key {
                frame: 0,
                value: 1.25,
                interp: Interp::Linear,
            },
            Key {
                frame: 40,
                value: 0.5,
                interp: Interp::Linear,
            },
        ]),
    }
}

/// `set_clip` of the title c8 to one with a black stroke, a shadow, a box behind its lines and
/// its last three letters red, larger, bold and italic.
fn dressed_title() -> Op {
    serde_json::from_value(serde_json::json!({
        "op": "set_clip", "timeline": "t1", "id": "c8",
        "source": {"kind": "title", "text": "Hello", "style": {
            "font": "", "size": 96, "color": "#ffffffff", "x": 0.5, "y": 0.5, "align": "center",
            "stroke": {"color": "#000000ff", "width": 4},
            "shadow": {"color": "#00000080", "x": 4, "y": 4, "blur": 6},
            "background": {"color": "#202020C0", "padding": 16, "radius": 8},
            "spans": [{"from": 2, "to": 5, "color": "#ff0000ff", "scale": 1.5, "bold": true,
                "italic": true}],
        }},
    }))
    .unwrap()
}

fn set_n9(params: serde_json::Value) -> Op {
    Op::SetNode {
        grade: c1(),
        id: "n9".into(),
        label: None,
        enabled: None,
        locked: None,
        pos: None,
        params: Some(params),
    }
}

/// A qualifier, whole: the oranges of a picture, its edge blurred.
fn qualifier() -> serde_json::Value {
    let mut whole = serde_json::to_value(columbina_model::Qualifier::default()).unwrap();
    whole["hue"]["center"] = 8.0.into();
    whole["hue"]["width"] = 10.0.into();
    whole["hue"]["soft"] = 4.0.into();
    whole["sat"]["low"] = 30.0.into();
    whole["sat"]["low_soft"] = 10.0.into();
    whole["finesse"]["clean_black"] = 20.0.into();
    whole["finesse"]["blur_radius"] = 30.0.into();
    whole
}

/// A window list, containing all five shapes and keeping an unfinished Curve draft.
fn windows() -> serde_json::Value {
    use columbina_model::grade::{Window, WindowShape};
    serde_json::to_value([
        Window::new("w1", WindowShape::linear()),
        Window::new("w2", WindowShape::circular()),
        Window::new("w3", WindowShape::polygon()),
        Window::new("w4", WindowShape::curve()),
        Window::new("w5", WindowShape::gradient()),
    ])
    .unwrap()
}

/// Lock n9, the node of `first_node`, where it lies at (120, 30).
fn lock_n9() -> Op {
    Op::SetNode {
        grade: c1(),
        id: "n9".into(),
        label: None,
        enabled: None,
        locked: Some(true),
        pos: Some(Some(Pos { x: 120.0, y: 30.0 })),
        params: None,
    }
}

/// The examples of the operations on grades and groups.
#[allow(clippy::too_many_lines)]
fn grade_examples() -> Vec<(&'static str, Vec<Op>, Op)> {
    let after_n9 = Op::AddNode {
        grade: c1(),
        node: Node::corrector(""),
        index: None,
        links: vec![Link::rgb("n9", ""), Link::rgb("", "output")],
    };
    let keys = vec![
        Key {
            frame: 0,
            value: 1.0,
            interp: Interp::Linear,
        },
        Key {
            frame: 50,
            value: 1.4,
            interp: Interp::Bezier {
                out: [0.33, 0.0],
                into: [0.33, 0.0],
            },
        },
        Key {
            frame: 100,
            value: 1.2,
            interp: Interp::Hold,
        },
    ];
    let mut graded = Grade {
        nodes: vec![Node::corrector("n3"), Node::new("n4", Kind::LayerMixer)],
        links: vec![
            Link::rgb("source", "n3"),
            Link::rgb("n3", "n4"),
            Link {
                from: "source".into(),
                to: "n4".into(),
                kind: Port::Rgb,
                input: 1,
            },
            Link::rgb("n4", "output"),
        ],
    };
    graded.nodes[0].label = "Look".into();
    vec![
        (
            "add_node between the source and the output",
            vec![],
            first_node(),
        ),
        (
            "add_node of a parallel mixer, unlinked, at the start",
            vec![first_node()],
            Op::AddNode {
                grade: Target::Timeline {
                    timeline: "t1".into(),
                },
                node: Node::new("", Kind::ParallelMixer),
                index: Some(0),
                links: vec![],
            },
        ),
        (
            "remove_node, bridged",
            vec![first_node(), after_n9.clone()],
            Op::RemoveNode {
                grade: c1(),
                id: "n9".into(),
                links: None,
            },
        ),
        (
            "remove_node with the links to put in its place",
            vec![first_node(), after_n9.clone()],
            Op::RemoveNode {
                grade: c1(),
                id: "n10".into(),
                links: Some(vec![]),
            },
        ),
        (
            "connect a key",
            vec![first_node(), after_n9.clone()],
            Op::Connect {
                grade: c1(),
                link: Link {
                    from: "n9".into(),
                    to: "n10".into(),
                    kind: Port::Key,
                    input: 0,
                },
            },
        ),
        (
            "connect in place of a link",
            vec![first_node()],
            Op::Connect {
                grade: c1(),
                link: Link::rgb("source", "output"),
            },
        ),
        (
            "disconnect",
            vec![first_node()],
            Op::Disconnect {
                grade: c1(),
                to: "output".into(),
                kind: Port::Rgb,
                input: 0,
            },
        ),
        (
            "set_node",
            vec![first_node()],
            Op::SetNode {
                grade: c1(),
                id: "n9".into(),
                label: Some("Skin".into()),
                enabled: Some(false),
                locked: None,
                pos: None,
                params: Some(serde_json::json!({
                    "primaries": {"saturation": 60, "lift": {"r": -0.05}},
                    "lut": "LUTs/film.cube",
                })),
            },
        ),
        ("set_keys", vec![first_node()], saturation_keys()),
        (
            "set_keys of a number in place of keys",
            vec![first_node(), saturation_keys()],
            Op::SetKeys {
                grade: c1(),
                id: "n9".into(),
                path: "primaries.saturation".into(),
                param: Param::Fixed(62.5),
            },
        ),
        (
            "splice_keys",
            vec![first_node(), saturation_keys()],
            Op::SpliceKeys {
                grade: c1(),
                id: "n9".into(),
                path: "primaries.saturation".into(),
                at: 1,
                remove: 1,
                keys: vec![
                    Key {
                        frame: 12,
                        value: 70.0,
                        interp: Interp::Hold,
                    },
                    Key {
                        frame: 36,
                        value: 55.5,
                        interp: Interp::Linear,
                    },
                ],
            },
        ),
        (
            "splice_keys of the first keys of a setting, done as set_keys",
            vec![first_node()],
            Op::SpliceKeys {
                grade: c1(),
                id: "n9".into(),
                path: "primaries.lift.r".into(),
                at: 0,
                remove: 0,
                keys: vec![Key {
                    frame: -4,
                    value: 0.125,
                    interp: Interp::Linear,
                }],
            },
        ),
        (
            "set_clip of a crop and a composite mode",
            vec![],
            serde_json::from_value(serde_json::json!({
                "op": "set_clip", "timeline": "t1", "id": "c1", "composite": "multiply",
                "crop": {"left": 0.125, "right": 0.25, "top": 0, "bottom": 0.5, "softness": 0.0625},
            }))
            .unwrap(),
        ),
        (
            "set_clip_keys of a side of a crop",
            vec![],
            Op::SetClipKeys {
                timeline: "t1".into(),
                id: "c1".into(),
                path: "crop.left".into(),
                param: Param::Keys(vec![
                    Key {
                        frame: 0,
                        value: 1.0,
                        interp: Interp::Linear,
                    },
                    Key {
                        frame: 20,
                        value: 0.0,
                        interp: Interp::Hold,
                    },
                ]),
            },
        ),
        ("set_clip_keys", vec![], position_keys()),
        (
            "set_clip_keys of a number in place of keys",
            vec![position_keys()],
            Op::SetClipKeys {
                timeline: "t1".into(),
                id: "c1".into(),
                path: "transform.x".into(),
                param: Param::Fixed(0.25),
            },
        ),
        (
            "splice_clip_keys",
            vec![position_keys()],
            Op::SpliceClipKeys {
                timeline: "t1".into(),
                id: "c1".into(),
                path: "transform.x".into(),
                at: 1,
                remove: 1,
                keys: vec![
                    Key {
                        frame: 12,
                        value: -0.125,
                        interp: Interp::Hold,
                    },
                    Key {
                        frame: 36,
                        value: 0.0,
                        interp: Interp::Linear,
                    },
                ],
            },
        ),
        (
            "splice_clip_keys of the first keys of a setting, done as set_clip_keys",
            vec![],
            Op::SpliceClipKeys {
                timeline: "t1".into(),
                id: "c1".into(),
                path: "transform.opacity".into(),
                at: 0,
                remove: 0,
                keys: vec![Key {
                    frame: 10,
                    value: 0.5,
                    interp: Interp::Linear,
                }],
            },
        ),
        ("set_clip_keys of the size of a title", vec![], size_keys()),
        (
            "set_clip_keys of a number in place of the keys of a title",
            vec![size_keys()],
            Op::SetClipKeys {
                timeline: "t1".into(),
                id: "c8".into(),
                path: "title.size".into(),
                param: Param::Fixed(120.0),
            },
        ),
        (
            "splice_clip_keys of where a title is",
            vec![anchor_keys()],
            Op::SpliceClipKeys {
                timeline: "t1".into(),
                id: "c8".into(),
                path: "title.y".into(),
                at: 1,
                remove: 0,
                keys: vec![Key {
                    frame: 20,
                    value: 0.625,
                    interp: Interp::Linear,
                }],
            },
        ),
        (
            "set_clip of a title with keys in its style",
            vec![],
            serde_json::from_value(serde_json::json!({
                "op": "set_clip", "timeline": "t1", "id": "c8",
                "source": {"kind": "title", "text": "Hello", "style": {
                    "font": "", "size": 96, "color": "#ffffffff", "y": 0.5, "align": "left",
                    "x": {"keys": [
                        {"frame": 0, "value": -0.25, "interp": "linear"},
                        {"frame": 49, "value": 1.0, "interp": "linear"},
                    ]},
                }},
            }))
            .unwrap(),
        ),
        (
            "set_clip of a title with a stroke, a shadow, a box and runs",
            vec![],
            dressed_title(),
        ),
        (
            "set_clip_keys of the width of the stroke of a title",
            vec![dressed_title()],
            Op::SetClipKeys {
                timeline: "t1".into(),
                id: "c8".into(),
                path: "title.stroke.width".into(),
                param: Param::Keys(vec![
                    Key {
                        frame: 0,
                        value: 2.0,
                        interp: Interp::Linear,
                    },
                    Key {
                        frame: 24,
                        value: 8.0,
                        interp: Interp::Linear,
                    },
                ]),
            },
        ),
        (
            "set_node with keyframes",
            vec![first_node()],
            Op::SetNode {
                grade: c1(),
                id: "n9".into(),
                label: None,
                enabled: None,
                locked: None,
                pos: None,
                params: Some(serde_json::json!({"primaries": {"contrast": {"keys": keys}}})),
            },
        ),
        (
            "set_node with a shot match, given whole",
            vec![first_node()],
            set_shot_match(shot_match()),
        ),
        (
            "set_node of a part of a shot match",
            vec![first_node(), set_shot_match(shot_match())],
            set_shot_match(serde_json::json!({"gain": {"g": 1.05}, "contrast": 1.2})),
        ),
        (
            "set_node taking a shot match away",
            vec![first_node(), set_shot_match(shot_match())],
            set_shot_match(serde_json::Value::Null),
        ),
        (
            "set_node with a qualifier, given whole",
            vec![first_node()],
            set_n9(serde_json::json!({ "qualifier": qualifier() })),
        ),
        (
            "set_node of a part of a qualifier, a range keyframed",
            vec![
                first_node(),
                set_n9(serde_json::json!({ "qualifier": qualifier() })),
            ],
            set_n9(serde_json::json!({"qualifier": {
                "mode": "lum",
                "lum": {"high": {"keys": [
                    {"frame": 0, "value": 60, "interp": "linear"},
                    {"frame": 12, "value": 80, "interp": "linear"},
                ]}},
                "finesse": {"morph": "grow", "morph_radius": 2},
            }})),
        ),
        (
            "set_node taking a qualifier away",
            vec![
                first_node(),
                set_n9(serde_json::json!({ "qualifier": qualifier() })),
            ],
            set_n9(serde_json::json!({ "qualifier": null })),
        ),
        (
            "set_node with all five Power Window shapes, including a Curve draft",
            vec![first_node()],
            set_n9(serde_json::json!({ "windows": windows() })),
        ),
        (
            "set_node replacing the window list with an animated subtractive window",
            vec![
                first_node(),
                set_n9(serde_json::json!({ "windows": windows() })),
            ],
            set_n9({
                let mut list = windows();
                let window = &mut list[1];
                window["combine"] = "subtract".into();
                window["opacity"] = 75.0.into();
                window["transform"]["pan"] = serde_json::json!({ "keys": [
                    {"frame": 100, "value": 25, "interp": "linear"},
                    {"frame": 120, "value": 75, "interp": "linear"},
                ] });
                serde_json::json!({ "windows": [window] })
            }),
        ),
        (
            "set_node removing all Power Windows",
            vec![
                first_node(),
                set_n9(serde_json::json!({ "windows": windows() })),
            ],
            set_n9(serde_json::json!({ "windows": [] })),
        ),
        (
            "add_node of an Outside node, as add_outside adds it after n9",
            vec![first_node()],
            Op::AddNode {
                grade: c1(),
                node: {
                    let mut outside = Node::corrector("");
                    if let columbina_model::NodeKind::Corrector(corrector) = &mut outside.kind {
                        corrector.key.input.invert = true;
                    }
                    outside
                },
                index: None,
                links: vec![
                    Link::rgb("n9", ""),
                    Link {
                        from: "n9".into(),
                        to: String::new(),
                        kind: columbina_model::Port::Key,
                        input: 0,
                    },
                    Link::rgb("", "output"),
                ],
            },
        ),
        (
            "set_node of the key of a qualifier and the blur of the key coming in",
            vec![first_node()],
            set_n9(serde_json::json!({"key": {
                "qualifier": {"invert": true, "gain": 0.8},
                "input_blur": {"radius": 50, "ratio": 0.7},
            }})),
        ),
        (
            "set_node moving a node and locking it",
            vec![first_node()],
            Op::SetNode {
                grade: c1(),
                id: "n9".into(),
                label: None,
                enabled: None,
                locked: Some(true),
                pos: Some(Some(Pos { x: 250.0, y: 40.5 })),
                params: None,
            },
        ),
        (
            "set_node unlocking a node and setting it",
            vec![first_node(), lock_n9()],
            Op::SetNode {
                grade: c1(),
                id: "n9".into(),
                label: None,
                enabled: None,
                locked: Some(false),
                pos: None,
                params: Some(serde_json::json!({"primaries": {"saturation": 40}})),
            },
        ),
        (
            "set_node putting a node back where the editor lays it out",
            vec![first_node(), lock_n9()],
            Op::SetNode {
                grade: c1(),
                id: "n9".into(),
                label: None,
                enabled: None,
                locked: None,
                pos: Some(None),
                params: None,
            },
        ),
        (
            "set_grade of a timeline",
            vec![],
            Op::SetGrade {
                grade: Target::Timeline {
                    timeline: "t1".into(),
                },
                value: graded,
            },
        ),
        ("add_group", vec![], group("Interview")),
        (
            "remove_group",
            vec![group("Interview")],
            Op::RemoveGroup { id: "k9".into() },
        ),
        (
            "set_group",
            vec![group("Interview")],
            Op::SetGroup {
                id: "k9".into(),
                name: Some("Exteriors".into()),
            },
        ),
        (
            "set_clip_group",
            vec![group("Interview")],
            Op::SetClipGroup {
                timeline: "t1".into(),
                clip: "c1".into(),
                group: Some("k9".into()),
            },
        ),
        (
            "add_node to the pre-clip grade of a group",
            vec![group("Interview")],
            Op::AddNode {
                grade: Target::PreClip { group: "k9".into() },
                node: Node::corrector(""),
                index: None,
                links: vec![Link::rgb("source", ""), Link::rgb("", "output")],
            },
        ),
    ]
}

/// Give c1, the picture on V1, the composition that a clip has at first.
fn first_composition() -> Op {
    Op::SetFusion {
        timeline: "t1".into(),
        clip: "c1".into(),
        value: Some(Composition::default()),
    }
}

/// Put a Merge, n9 in the base, before the `MediaOut` of c1, the picture of c1 its foreground.
fn merge_node() -> Op {
    Op::AddFusionNode {
        timeline: "t1".into(),
        clip: "c1".into(),
        node: fusion::Node::new("", fusion::Kind::Merge),
        index: None,
        links: vec![
            fusion::Link::new(fusion::MEDIA_IN, "", Input::Foreground),
            fusion::Link::new("", fusion::MEDIA_OUT, Input::Input),
        ],
    }
}

/// Add a Background, n10 after `merge_node`, as the background of the Merge n9.
fn background_node() -> Op {
    Op::AddFusionNode {
        timeline: "t1".into(),
        clip: "c1".into(),
        node: fusion::Node::new("", fusion::Kind::Background),
        index: None,
        links: vec![fusion::Link::new("", "n9", Input::Background)],
    }
}

/// Keys of the Blend of the Merge n9: the foreground comes in over a second.
fn blend_keys() -> Op {
    Op::SetFusionKeys {
        timeline: "t1".into(),
        clip: "c1".into(),
        path: "n9.blend".into(),
        param: Param::Keys(vec![
            Key {
                frame: 0,
                value: 0.0,
                interp: Interp::Linear,
            },
            Key {
                frame: 24,
                value: 1.0,
                interp: Interp::Hold,
            },
        ]),
    }
}

/// The examples of the operations on the composition of a clip.
#[allow(clippy::too_many_lines)]
fn fusion_examples() -> Vec<(&'static str, Vec<Op>, Op)> {
    let merged = || vec![first_composition(), merge_node(), background_node()];
    let mut moved = Composition {
        nodes: vec![
            fusion::Node::new("in", fusion::Kind::MediaIn),
            fusion::Node::new("move", fusion::Kind::Transform),
            fusion::Node::new("out", fusion::Kind::MediaOut),
        ],
        // Given out of their order: they are done in it.
        links: vec![
            fusion::Link::new("move", "out", Input::Input),
            fusion::Link::new("in", "move", Input::Input),
        ],
    };
    moved.nodes[1].label = "Slide".into();
    moved.nodes[1].pos = Some(Pos { x: 150.0, y: 0.0 });
    vec![
        (
            "set_fusion of the composition that a clip has at first",
            vec![],
            first_composition(),
        ),
        (
            "set_fusion of a composition in place of another",
            vec![first_composition()],
            Op::SetFusion {
                timeline: "t1".into(),
                clip: "c1".into(),
                value: Some(moved),
            },
        ),
        (
            "set_fusion on a title, whose composition is of the size of the timeline",
            vec![],
            Op::SetFusion {
                timeline: "t1".into(),
                clip: "c8".into(),
                value: Some(Composition::default()),
            },
        ),
        (
            "set_fusion of none, which takes the composition away",
            vec![first_composition()],
            written_op(serde_json::json!({
                "op": "set_fusion", "timeline": "t1", "clip": "c1", "value": null,
            })),
        ),
        (
            "add_fusion_node of a merge, in place of the link into the media_out",
            vec![first_composition()],
            merge_node(),
        ),
        (
            "add_fusion_node of a background, linked to the merge",
            vec![first_composition(), merge_node()],
            background_node(),
        ),
        (
            "add_fusion_node of a transform with an id of its own, unlinked, at the start",
            vec![first_composition()],
            written_op(serde_json::json!({
                "op": "add_fusion_node", "timeline": "t1", "clip": "c1", "index": 0,
                "node": {
                    "id": "shake", "kind": "transform", "label": "Shake", "params": {
                        "center": {"x": 0.5, "y": 0.5}, "size": 1.25, "angle": 0,
                        "flip_horizontal": true, "flip_vertical": false,
                    },
                },
            })),
        ),
        (
            "remove_fusion_node, with its links",
            merged(),
            Op::RemoveFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n9".into(),
                links: None,
            },
        ),
        (
            "remove_fusion_node with the links to put in its place",
            merged(),
            Op::RemoveFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n9".into(),
                links: Some(vec![fusion::Link::new(
                    fusion::MEDIA_IN,
                    fusion::MEDIA_OUT,
                    Input::Input,
                )]),
            },
        ),
        (
            "connect_fusion in place of a link",
            merged(),
            Op::ConnectFusion {
                timeline: "t1".into(),
                clip: "c1".into(),
                link: fusion::Link::new(fusion::MEDIA_IN, "n9", Input::Background),
            },
        ),
        (
            "connect_fusion into an input that had no link",
            vec![first_composition(), merge_node()],
            Op::ConnectFusion {
                timeline: "t1".into(),
                clip: "c1".into(),
                link: fusion::Link::new(fusion::MEDIA_IN, "n9", Input::Background),
            },
        ),
        (
            "disconnect_fusion",
            merged(),
            Op::DisconnectFusion {
                timeline: "t1".into(),
                clip: "c1".into(),
                to: fusion::MEDIA_OUT.into(),
                input: Input::Input,
            },
        ),
        (
            "set_fusion_node",
            merged(),
            Op::SetFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n9".into(),
                label: Some("Over the sky".into()),
                pass_through: Some(true),
                pos: Some(Some(Pos { x: 120.0, y: 30.0 })),
                params: Some(serde_json::json!({
                    "apply": "screen", "blend": 0.5, "center": {"x": 0.25}, "angle": 15,
                })),
            },
        ),
        (
            "set_fusion_node of the colour of a background",
            merged(),
            Op::SetFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n10".into(),
                label: None,
                pass_through: None,
                pos: None,
                params: Some(serde_json::json!({"color": {"r": 0.1, "g": 0.2, "b": 0.6}})),
            },
        ),
        ("set_fusion_keys", merged(), blend_keys()),
        (
            "set_fusion_keys of a number in place of keys",
            {
                let mut setup = merged();
                setup.push(blend_keys());
                setup
            },
            Op::SetFusionKeys {
                timeline: "t1".into(),
                clip: "c1".into(),
                path: "n9.blend".into(),
                param: Param::Fixed(0.75),
            },
        ),
        (
            "splice_fusion_keys",
            {
                let mut setup = merged();
                setup.push(blend_keys());
                setup
            },
            Op::SpliceFusionKeys {
                timeline: "t1".into(),
                clip: "c1".into(),
                path: "n9.blend".into(),
                at: 1,
                remove: 1,
                keys: vec![
                    Key {
                        frame: 12,
                        value: 0.75,
                        interp: Interp::Bezier {
                            out: [0.33, 0.0],
                            into: [0.33, 0.0],
                        },
                    },
                    Key {
                        frame: 36,
                        value: 1.0,
                        interp: Interp::Linear,
                    },
                ],
            },
        ),
        (
            "splice_fusion_keys of the first keys of a setting, done as set_fusion_keys",
            merged(),
            Op::SpliceFusionKeys {
                timeline: "t1".into(),
                clip: "c1".into(),
                path: "n10.color.a".into(),
                at: 0,
                remove: 0,
                keys: vec![Key {
                    frame: -4,
                    value: 0.5,
                    interp: Interp::Linear,
                }],
            },
        ),
        (
            "add_fusion_node of an ellipse, the effect mask of the merge",
            merged(),
            ellipse_node(),
        ),
        (
            "add_fusion_node of a polygon with its points, into the mask of an ellipse",
            masked(),
            polygon_node(),
        ),
        (
            "connect_fusion of a mask into the effect mask of a background",
            masked(),
            Op::ConnectFusion {
                timeline: "t1".into(),
                clip: "c1".into(),
                link: fusion::Link::new("n11", "n10", Input::Mask),
            },
        ),
        (
            "disconnect_fusion of an effect mask",
            masked(),
            Op::DisconnectFusion {
                timeline: "t1".into(),
                clip: "c1".into(),
                to: "n9".into(),
                input: Input::Mask,
            },
        ),
        (
            "set_fusion_node of the controls of a mask",
            masked(),
            Op::SetFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n11".into(),
                label: None,
                pass_through: None,
                pos: None,
                params: Some(serde_json::json!({
                    "invert": true, "paint_mode": "subtract", "soft_edge": 0.05,
                    "center": {"x": 0.25}, "height": 0.25,
                })),
            },
        ),
        (
            "set_fusion_node of the points of a polygon, whole",
            {
                let mut setup = masked();
                setup.push(polygon_node());
                setup
            },
            Op::SetFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n12".into(),
                label: None,
                pass_through: None,
                pos: None,
                params: Some(serde_json::json!({
                    "fill": "alternate",
                    "points": [{"x": -0.2, "y": 0}, {"x": 0.2, "y": 0}, {"x": 0, "y": 0.3},
                        {"x": 0, "y": -0.3}],
                })),
            },
        ),
        (
            "set_fusion_keys of a number of a point of a polygon",
            {
                let mut setup = masked();
                setup.push(polygon_node());
                setup
            },
            Op::SetFusionKeys {
                timeline: "t1".into(),
                clip: "c1".into(),
                path: "n12.points.2.y".into(),
                param: Param::Keys(vec![
                    Key {
                        frame: 0,
                        value: 0.1,
                        interp: Interp::Linear,
                    },
                    Key {
                        frame: 24,
                        value: 0.3,
                        interp: Interp::Linear,
                    },
                ]),
            },
        ),
        (
            "splice_fusion_keys of the first keys of the soft edge of a mask",
            masked(),
            Op::SpliceFusionKeys {
                timeline: "t1".into(),
                clip: "c1".into(),
                path: "n11.soft_edge".into(),
                at: 0,
                remove: 0,
                keys: vec![Key {
                    frame: 12,
                    value: 0.1,
                    interp: Interp::Hold,
                }],
            },
        ),
        (
            "add_fusion_node of a blur, between the merge and the media_out",
            merged(),
            blur_node(),
        ),
        (
            "add_fusion_node of a mosaic with its settings, its key the mask of an ellipse",
            masked(),
            mosaic_node(),
        ),
        (
            "set_fusion_node of the filter and the sizes of a blur",
            {
                let mut setup = merged();
                setup.push(blur_node());
                setup
            },
            Op::SetFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n11".into(),
                label: None,
                pass_through: None,
                pos: None,
                params: Some(serde_json::json!({
                    "filter": "box", "lock_xy": false, "size": {"y": 12.5}, "blend": 0.5,
                })),
            },
        ),
        (
            "set_fusion_keys of the size of a blur",
            {
                let mut setup = merged();
                setup.push(blur_node());
                setup
            },
            Op::SetFusionKeys {
                timeline: "t1".into(),
                clip: "c1".into(),
                path: "n11.size.x".into(),
                param: Param::Keys(vec![
                    Key {
                        frame: 0,
                        value: 0.0,
                        interp: Interp::Linear,
                    },
                    Key {
                        frame: 24,
                        value: 40.0,
                        interp: Interp::Linear,
                    },
                ]),
            },
        ),
        (
            "set_fusion_node of the grid of a mosaic",
            {
                let mut setup = masked();
                setup.push(mosaic_node());
                setup
            },
            Op::SetFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n12".into(),
                label: None,
                pass_through: None,
                pos: None,
                params: Some(serde_json::json!({
                    "frequency": 24, "aspect": 2, "offset": {"x": 8.5},
                    "whole_cells_only": false,
                })),
            },
        ),
        (
            "splice_fusion_keys of the first keys of an offset of a mosaic",
            {
                let mut setup = masked();
                setup.push(mosaic_node());
                setup
            },
            Op::SpliceFusionKeys {
                timeline: "t1".into(),
                clip: "c1".into(),
                path: "n12.offset.y".into(),
                at: 0,
                remove: 0,
                keys: vec![Key {
                    frame: 12,
                    value: -6.0,
                    interp: Interp::Linear,
                }],
            },
        ),
        (
            "add_fusion_node of a delta keyer with its settings, its garbage matte an ellipse",
            masked(),
            keyer_node(),
        ),
        (
            "set_fusion_node of the screen colour, the modes and the view of a delta keyer",
            {
                let mut setup = masked();
                setup.push(keyer_node());
                setup
            },
            Op::SetFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n12".into(),
                label: None,
                pass_through: None,
                pos: None,
                params: Some(serde_json::json!({
                    "screen": {"r": 0.1}, "replace": "source", "spill_method": "well_done",
                    "garbage_invert": false, "view": "matte",
                })),
            },
        ),
        (
            "set_fusion_keys of the gain of a delta keyer",
            {
                let mut setup = masked();
                setup.push(keyer_node());
                setup
            },
            Op::SetFusionKeys {
                timeline: "t1".into(),
                clip: "c1".into(),
                path: "n12.gain".into(),
                param: Param::Keys(vec![
                    Key {
                        frame: 0,
                        value: 1.0,
                        interp: Interp::Linear,
                    },
                    Key {
                        frame: 24,
                        value: 3.0,
                        interp: Interp::Linear,
                    },
                ]),
            },
        ),
        (
            "connect_fusion of the solid matte of a delta keyer",
            {
                let mut setup = masked();
                setup.push(keyer_node());
                setup
            },
            Op::ConnectFusion {
                timeline: "t1".into(),
                clip: "c1".into(),
                link: fusion::Link::new("n10", "n12", Input::SolidMatte),
            },
        ),
        (
            "add_fusion_node of a tracker with two patterns and their paths",
            masked(),
            tracker_node(),
        ),
        (
            "set_fusion_node of the operation, the merge and the reference of a tracker",
            {
                let mut setup = masked();
                setup.push(tracker_node());
                setup
            },
            Op::SetFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n12".into(),
                label: None,
                pass_through: None,
                pos: None,
                params: Some(serde_json::json!({
                    "operation": "match_move", "merge": "fg_over_bg", "rotation": false,
                    "pivot": "selected_tracker", "pivot_tracker": 1, "reference": 24,
                })),
            },
        ),
        (
            "set_fusion_node of the patterns of a tracker with their paths, whole",
            {
                let mut setup = masked();
                setup.push(tracker_node());
                setup
            },
            Op::SetFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n12".into(),
                label: None,
                pass_through: None,
                pos: None,
                params: Some(serde_json::json!({
                    "trackers": [{
                        "name": "Sign", "enabled": true,
                        "pattern": {"x": 0.25, "y": 0.5, "width": 0.05, "height": 0.05},
                        "search": {"width": 0.125, "height": 0.125},
                        "offset": {"x": 0, "y": 0},
                        "path": {"0": [0.25, 0.5], "1": [0.26, 0.5], "2": [0.27, 0.51],
                            "4": [0.29, 0.52]},
                    }],
                })),
            },
        ),
        (
            "set_fusion_node of a centre that follows a pattern of a tracker",
            {
                let mut setup = masked();
                setup.push(tracker_node());
                setup
            },
            follow_op(serde_json::json!({"node": "n12", "output": "tracker", "tracker": 1})),
        ),
        (
            "set_fusion_node of a centre that lets go of a tracker",
            {
                let mut setup = masked();
                setup.push(tracker_node());
                setup.push(follow_op(serde_json::json!(
                    {"node": "n12", "output": "steady_position"}
                )));
                setup
            },
            follow_op(serde_json::Value::Null),
        ),
        (
            "add_fusion_node of a planar tracker with its region, its corners and its path",
            masked(),
            planar_node(),
        ),
        (
            "set_fusion_node of frames of the path of a planar tracker, the others kept",
            {
                let mut setup = masked();
                setup.push(planar_node());
                setup
            },
            Op::SetFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: "n12".into(),
                label: None,
                pass_through: None,
                pos: None,
                params: Some(serde_json::json!({
                    "operation": "steady",
                    "path": {
                        "12": [1.0, 0.0, 0.03, 0.0, 1.0, 0.01, 0.0, 0.0],
                        "13": [1.0, 0.0, 0.035, 0.0, 1.0, 0.012, 0.0, 0.0],
                    },
                })),
            },
        ),
        (
            "add_fusion_node of a text_plus with an outline, a border and a follower",
            merged(),
            text_node(),
        ),
        (
            "set_fusion_keys of the end of the write-on of a text_plus",
            {
                let mut setup = merged();
                setup.push(text_node());
                setup
            },
            Op::SetFusionKeys {
                timeline: "t1".into(),
                clip: "c1".into(),
                path: "n11.write_on.end".into(),
                param: Param::Keys(vec![
                    Key {
                        frame: 0,
                        value: 0.0,
                        interp: Interp::Linear,
                    },
                    Key {
                        frame: 24,
                        value: 1.0,
                        interp: Interp::Linear,
                    },
                ]),
            },
        ),
    ]
}

/// Add a Text+, n11 after `merge_node` and `background_node`, as another program writes one:
/// two lines, an outline, a border and a follower that fades each character in two frames
/// after the one before it, and the Merge n9 laying it over the Background in the place of the
/// picture of c1. The settings that it leaves out are as they are at first.
fn text_node() -> Op {
    written_op(serde_json::json!({
        "op": "add_fusion_node", "timeline": "t1", "clip": "c1",
        "node": {
            "id": "", "kind": "text_plus", "label": "Title", "params": {
                "text": "Columbina\nFusion", "size": 0.1, "center": {"x": 0.5, "y": 0.3},
                "justify": "left", "line_spacing": 1.2, "tracking": 0.05,
                "transform": {"select": "words", "angle": 5},
                "fill": {"color": {"r": 1, "g": 0.9, "b": 0.2, "a": 1}},
                "outline": {"thickness": 0.04},
                "border": {"extend": 0.03, "round": 0.5},
                "follower": {
                    "order": "left_to_right", "delay": 2, "delay_type": "each",
                    "opacity": {"keys": [
                        {"frame": 0, "value": 0, "interp": "linear"},
                        {"frame": 12, "value": 1, "interp": "linear"},
                    ]},
                    "offset": {"y": -0.05},
                },
            },
        },
        "links": [{"from": "", "to": "n9", "input": "foreground"}],
    }))
}

/// Add a Planar Tracker, n12 after `masked`, as another program writes one: every setting, a
/// region of four places, the corners of its Corner Pin, and a path of three frames; the picture
/// of c1 what was tracked, the Background n10 laid on its plane, and the Merge n9 laying its
/// picture in the place of that of the clip.
fn planar_node() -> Op {
    written_op(serde_json::json!({
        "op": "add_fusion_node", "timeline": "t1", "clip": "c1",
        "node": {
            "id": "", "kind": "planar_tracker", "label": "Screen", "params": {
                "operation": "corner_pin", "motion": "perspective", "reference": 0,
                "region": [{"x": 0.3, "y": 0.3}, {"x": 0.7, "y": 0.32}, {"x": 0.68, "y": 0.7},
                    {"x": 0.32, "y": 0.68}],
                "corners": {"tl": {"x": 0.32, "y": 0.68}, "tr": {"x": 0.68, "y": 0.7},
                    "br": {"x": 0.7, "y": 0.32}, "bl": {"x": 0.3, "y": 0.3}},
                "path": {
                    "0": [1, 0, 0, 0, 1, 0, 0, 0],
                    "12": [1.01, -0.02, 0.025, 0.015, 0.99, 0.008, 0.04, -0.03],
                    "24": [1.02, -0.04, 0.05, 0.03, 0.98, 0.016, 0.08, -0.06],
                },
            },
        },
        "links": [
            {"from": "MediaIn1", "to": "", "input": "input"},
            {"from": "n10", "to": "", "input": "foreground"},
            {"from": "", "to": "n9", "input": "foreground"},
        ],
    }))
}

/// Add a Tracker, n12 after `masked`, as another program writes one: every setting, two
/// patterns with their paths, the picture of c1 what was tracked, and the Merge n9 laying
/// its picture in the place of that of the clip.
fn tracker_node() -> Op {
    written_op(serde_json::json!({
        "op": "add_fusion_node", "timeline": "t1", "clip": "c1",
        "node": {
            "id": "", "kind": "tracker", "label": "Stabilize", "params": {
                "operation": "match_move", "merge": "bg_only", "position": true,
                "rotation": true, "scaling": true, "pivot": "tracker_average",
                "pivot_tracker": 0, "pivot_point": {"x": 0.5, "y": 0.5}, "reference": 0,
                "trackers": [
                    {
                        "name": "Left", "enabled": true,
                        "pattern": {"x": 0.25, "y": 0.5, "width": 0.05, "height": 0.05},
                        "search": {"width": 0.125, "height": 0.125},
                        "offset": {"x": 0, "y": 0},
                        "path": {"0": [0.25, 0.5], "12": [0.28, 0.52], "24": [0.3, 0.55]},
                    },
                    {
                        "name": "Right", "enabled": true,
                        "pattern": {"x": 0.75, "y": 0.5, "width": 0.05, "height": 0.05},
                        "search": {"width": 0.125, "height": 0.125},
                        "offset": {"x": 0.02, "y": -0.01},
                        "path": {"0": [0.75, 0.5], "12": [0.77, 0.5], "24": [0.8, 0.48]},
                    },
                ],
            },
        },
        "links": [
            {"from": "MediaIn1", "to": "", "input": "input"},
            {"from": "", "to": "n9", "input": "foreground"},
        ],
    }))
}

/// Set what the centre of the Ellipse n11 of c1 follows: a Tracker, as `follow` writes it,
/// or nothing, with `null`.
fn follow_op(follow: serde_json::Value) -> Op {
    let mut patch = serde_json::json!({"center": {}});
    patch["center"]["follow"] = follow;
    Op::SetFusionNode {
        timeline: "t1".into(),
        clip: "c1".into(),
        id: "n11".into(),
        label: None,
        pass_through: None,
        pos: None,
        params: Some(patch),
    }
}

/// Add a Delta Keyer, n12 after `masked`, as another program writes one: every setting, the
/// picture of c1 keyed and laid over the Background by the Merge n9 in its place, and the
/// Ellipse n11 its garbage matte, read the other way round.
fn keyer_node() -> Op {
    written_op(serde_json::json!({
        "op": "add_fusion_node", "timeline": "t1", "clip": "c1",
        "node": {
            "id": "", "kind": "delta_keyer", "label": "Green screen", "params": {
                "screen": {"r": 0.08, "g": 0.45, "b": 0.12}, "gain": 1.5, "balance": 0.5,
                "pre_blur": 0, "low": 0.1, "high": 0.9, "erode_dilate": 0, "matte_blur": 0,
                "clean_foreground": 0, "clean_background": 0, "replace": "soft_color",
                "replace_color": {"r": 0.5, "g": 0.5, "b": 0.5}, "garbage_invert": true,
                "spill_method": "medium", "spill_suppression": 1, "view": "final_result",
            },
        },
        "links": [
            {"from": "MediaIn1", "to": "", "input": "input"},
            {"from": "n11", "to": "", "input": "garbage_matte"},
            {"from": "", "to": "n9", "input": "foreground"},
        ],
    }))
}

/// Add a Blur, n11 after `merge_node` and `background_node`, between the Merge n9 and the
/// `MediaOut` of c1.
fn blur_node() -> Op {
    Op::AddFusionNode {
        timeline: "t1".into(),
        clip: "c1".into(),
        node: fusion::Node::new("", fusion::Kind::Blur),
        index: None,
        links: vec![
            fusion::Link::new("n9", "", Input::Input),
            fusion::Link::new("", fusion::MEDIA_OUT, Input::Input),
        ],
    }
}

/// Add a Mosaic, n12 after `masked`, as another program writes one: every setting, its
/// picture that of the Merge n9, its effect mask the Ellipse n11, and the `MediaOut` of c1
/// showing it.
fn mosaic_node() -> Op {
    written_op(serde_json::json!({
        "op": "add_fusion_node", "timeline": "t1", "clip": "c1",
        "node": {
            "id": "", "kind": "mosaic", "label": "Witness", "params": {
                "frequency": 48, "aspect": 1, "offset": {"x": 0, "y": 0},
                "whole_cells_only": true,
            },
        },
        "links": [
            {"from": "n9", "to": "", "input": "input"},
            {"from": "n11", "to": "", "input": "mask"},
            {"from": "", "to": "MediaOut1", "input": "input"},
        ],
    }))
}

/// Add an Ellipse, n11 after `merge_node` and `background_node`, as the effect mask of the
/// Merge n9.
fn ellipse_node() -> Op {
    Op::AddFusionNode {
        timeline: "t1".into(),
        clip: "c1".into(),
        node: fusion::Node::new("", fusion::Kind::Ellipse),
        index: None,
        links: vec![fusion::Link::new("", "n9", Input::Mask)],
    }
}

/// The operations that make c1 of its picture over a Background, the Merge n9 limited by
/// the Ellipse n11.
fn masked() -> Vec<Op> {
    vec![
        first_composition(),
        merge_node(),
        background_node(),
        ellipse_node(),
    ]
}

/// Add a Polygon, n12 after `masked`, as another program writes one: every setting, its
/// three points, and its mask going into that of the Ellipse n11.
fn polygon_node() -> Op {
    written_op(serde_json::json!({
        "op": "add_fusion_node", "timeline": "t1", "clip": "c1",
        "node": {
            "id": "", "kind": "polygon", "label": "Garbage", "params": {
                "level": 1, "soft_edge": 0.02, "border_width": 0, "invert": false,
                "solid": true, "paint_mode": "subtract", "center": {"x": 0.5, "y": 0.5},
                "size": 1, "angle": 0,
                "points": [{"x": -0.2, "y": -0.1}, {"x": 0.2, "y": -0.1}, {"x": 0, "y": 0.1}],
                "fill": "non_zero_winding",
            },
        },
        "links": [{"from": "", "to": "n11", "input": "mask"}],
    }))
}

/// The examples as they are written: one object to a line, in a list.
fn written() -> String {
    let base = base();
    let lines: Vec<String> = examples()
        .into_iter()
        .map(|(name, setup, op)| {
            let mut before = base.clone();
            for step in setup {
                apply(&mut before, step).unwrap_or_else(|e| panic!("{name}: {e}"));
            }
            let mut after = before.clone();
            let (done, inverse) =
                apply_done(&mut after, op.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
            let example = serde_json::json!({
                "name": name,
                "before": before,
                "op": op,
                "done": done,
                "inverse": inverse,
                "after": after,
            });
            serde_json::to_string(&example).unwrap()
        })
        .collect();
    format!("[\n{}\n]\n", lines.join(",\n"))
}

#[test]
#[allow(clippy::too_many_lines, reason = "a line for each operation")]
fn the_examples_of_the_operations_are_as_the_engine_applies_them() {
    let text = written();
    let names: Vec<String> = serde_json::from_str::<serde_json::Value>(&text)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|example| example["op"]["op"].as_str().unwrap().to_owned())
        .collect();
    // Every operation has an example.
    for op in [
        "add_media",
        "remove_media",
        "add_timeline",
        "remove_timeline",
        "add_track",
        "remove_track",
        "move_track",
        "insert_clip",
        "remove_clip",
        "move_clip",
        "shift_clips",
        "trim_clip",
        "set_proxy",
        "set_timeline",
        "set_track",
        "set_clip",
        "add_bin",
        "remove_bin",
        "set_bin",
        "set_media",
        "add_transition",
        "remove_transition",
        "set_transition",
        "add_cue",
        "remove_cue",
        "set_cue",
        "shift_cues",
        "add_node",
        "remove_node",
        "connect",
        "disconnect",
        "set_node",
        "set_keys",
        "splice_keys",
        "set_clip_keys",
        "splice_clip_keys",
        "set_retime",
        "set_grade",
        "add_group",
        "remove_group",
        "set_group",
        "set_clip_group",
        "set_color_settings",
        "set_media_color",
        "set_media_audio",
        "set_track_audio",
        "add_bus",
        "remove_bus",
        "set_bus",
        "add_vca",
        "remove_vca",
        "set_vca",
        "add_track_group",
        "remove_track_group",
        "set_track_group",
        "add_insert",
        "set_insert",
        "move_insert",
        "set_timeline_audio",
        "set_lane",
        "splice_lane",
        "set_fusion",
        "add_fusion_node",
        "remove_fusion_node",
        "connect_fusion",
        "disconnect_fusion",
        "set_fusion_node",
        "set_fusion_keys",
        "splice_fusion_keys",
        "set_stabilize",
        "set_stabilize_settings",
        "add_photos",
        "remove_photos",
        "set_photos",
        "set_photo_frame",
        "set_photo_lens",
        "add_version",
        "remove_version",
        "set_version",
        "choose_version",
        "add_album",
        "remove_album",
        "set_album",
        "move_album",
        "put_photos",
        "take_photos",
        "move_photos",
        "add_marker",
        "remove_marker",
        "set_marker",
        "set_markers",
        "set_media_timecode",
        "set_media_slate",
        "set_clip_raw",
        "set_media_raw",
        "set_raw_default",
        "set_photo_raw",
        "set_clip_cache",
        "set_cache_settings",
        "add_layer",
        "remove_layer",
        "set_layer",
        "move_layer",
        "set_photo_selection",
        "set_photo_effects",
        "set_media_ai",
        "set_clip_ai",
        "set_project_ai",
        "set_speaker",
        "set_person",
        "add_smart_bin",
        "remove_smart_bin",
        "set_smart_bin",
        "set_track_ai",
    ] {
        assert!(names.iter().any(|name| name == op), "no example of {op}");
    }
    if std::env::var("COLUMBINA_WRITE_EXAMPLES").as_deref() == Ok("1") {
        std::fs::write(FILE, &text).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(Path::new(FILE)).unwrap_or_default();
    let read = |text: &str| serde_json::from_str::<serde_json::Value>(text).ok();
    assert!(
        read(&kept).is_some() && read(&kept) == read(&text),
        "{FILE} is not as the engine applies the operations now: run the tests of \
         columbina-model with COLUMBINA_WRITE_EXAMPLES=1 to write it anew"
    );
}
