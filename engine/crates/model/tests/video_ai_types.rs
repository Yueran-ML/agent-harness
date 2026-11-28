//! The types of the AI features of video, alone: what media, a clip and the project hold of
//! them, the analyses that the project names (transcripts, voice prints, faces and beats), and
//! the settings of motion, Super Scale, smart bins and subtitles. Each is written only where it
//! is set and read back as it was; each check refuses what is out of its bounds by its name; the
//! analyses are written to the same compact bytes every time and refused in another version.
//!
//! Bounds of this file that are guesses: the video AI spec does not fix them, so the model
//! chose them, and each is tested at its edge here. They wait for the author's word.
//!
//! | bound | chosen | where |
//! |---|---|---|
//! | characters of a label of a sound class | 1 to 100 | `sound_class::LONGEST_LABEL` |
//! | the labels of a sound class | each once | `SoundClass::check` |
//! | characters of what told a sound class | 1 to 64 | `sound_class::LONGEST_MODEL` |
//! | characters of what found beats | 1 to 64 | `beats::LONGEST_MODEL` |
//! | characters of the id of a smart bin | 1 to 64 | `ai::LONGEST_ID`, as the spec gives speakers and people |
//! | characters of the codec of a scaled file | 1 to 32 | `super_scale::LONGEST_CODEC` |
//! | width and height of a scaled file | above 0 | `Scaled::check` |
//! | characters of the font of a caption style | at most 256, as a Text+ | `captions::LONGEST_FONT` |
//! | the centre of a caption style | 0 to 1 each way | `CaptionStyle::check` |
//! | the radius of the box of a caption style | 0 to 2, as its padding | `CaptionStyle::check` |
//! | the frames that a word of a subtitle is said for | 0 or more | `captions::check_words` |
//! | the language of the subtitle settings | empty, or 2 or 3 letters, then subtags of 1 to 8 letters or digits, each after a `-`, in at most 35 characters | `SubtitleSettings::check` |

use columbina_model::ai::{
    check_clip, check_media, check_project, person_in_use, ClipAi, MediaAi, ProjectAi, LONGEST_ID,
};
use columbina_model::audio::sound_ai::{
    DialogueLeveler, DialogueSeparator, MusicRemixer, SoundAi, StemLevel, VoiceIsolation,
};
use columbina_model::beats::{Beats, BeatsRef, BEATS_VERSION};
use columbina_model::captions::{
    check_words, CaptionAnimation, CaptionBox, CaptionOutline, CaptionStyle, CueWord,
    SubtitleSettings, LONGEST_FONT,
};
use columbina_model::motion::{
    self, FrameInterpolation, Motion, MotionEstimation, MotionRange, SmoothCut, SmoothMode,
};
use columbina_model::people::{
    FaceCluster, FaceSample, FaceTrack, Faces, MediaFaces, Person, FACES_MODEL, FACES_VERSION,
};
use columbina_model::raw::CameraRaw;
use columbina_model::retime::RetimeProcess;
use columbina_model::smart_bin::{AutoBins, Rule, RuleField, RuleTest, SmartBin, MOST_RULES};
use columbina_model::sound_class::{
    SoundCategory, SoundClass, LONGEST_LABEL, LONGEST_MODEL, MANUAL, MOST_LABELS,
};
use columbina_model::super_scale::{scalable, OutputScale, OutputSuperScale, Scaled, SuperScale};
use columbina_model::transcript::{
    Speaker, Transcript, TranscriptChange, TranscriptRef, Voice, VoicePrints, Word,
    TRANSCRIPT_VERSION, VOICES_MODEL, VOICES_VERSION,
};
use columbina_model::{Clip, Media, OpError, Project, Rate, Rgba, TextAlign};
use serde_json::{json, Value};

/// `digits` lowercase hexadecimal digits, as a digest is written.
fn hex(digits: usize) -> String {
    "0123456789abcdef".chars().cycle().take(digits).collect()
}

/// The refusal of `what` as out of its bounds.
fn out(what: &'static str) -> OpError {
    OpError::OutOfRange { what }
}

/// The media of the sample: ten seconds of a talk, of a picture that moves and of sound.
fn talk() -> Media {
    Media::clone(&Project::sample().media[0])
}

/// The transcript of the talk as the project names it, made by Whisper, of no speakers.
fn reference() -> TranscriptRef {
    TranscriptRef {
        digest: hex(64),
        language: "en".into(),
        engine: "whisper".into(),
        of: hex(64),
        speakers: false,
    }
}

/// The beats of the talk as the project names them.
fn beats_ref() -> BeatsRef {
    BeatsRef {
        digest: hex(64),
        bpm: 120.0,
        meter: 4,
        model: "beat_this/1".into(),
    }
}

/// The record of a file that Super Scale made of the talk.
fn scaled() -> Scaled {
    Scaled {
        path: "C:/projects/talk/generated/m1-ss2-0123456789ab.mov".into(),
        width: 3840,
        height: 2160,
        codec: "prores".into(),
        digest_of_source: hex(64),
        settings: hex(32),
    }
}

/// A person of `id`, of `name`, of no role.
fn person(id: &str, name: &str) -> Person {
    Person {
        id: id.into(),
        name: name.into(),
        role: String::new(),
    }
}

/// A speaker of `id`, of `name`.
fn speaker(id: &str, name: &str) -> Speaker {
    Speaker {
        id: id.into(),
        name: name.into(),
    }
}

/// What media holds of the AI features where it names `people` alone.
fn naming(people: &[&str]) -> MediaAi {
    MediaAi {
        people: people.iter().map(|id| String::from(*id)).collect(),
        ..MediaAi::default()
    }
}

/// A class of effects of `labels`, told by `model`.
fn class(labels: Vec<String>, model: &str) -> SoundClass {
    SoundClass {
        category: SoundCategory::Effect,
        labels,
        model: model.into(),
    }
}

/// `count` labels, each other than the others.
fn several(count: usize) -> Vec<String> {
    (0..count).map(|at| format!("Label {at}")).collect()
}

/// The smart bin `f7` of `name`, as [`bin`] makes it.
fn named(name: &str) -> SmartBin {
    SmartBin {
        name: name.into(),
        ..bin("f7")
    }
}

/// The smart bin `f7` of `count` rules, each of the names that start with `value`.
fn ruled(count: usize, value: &str) -> SmartBin {
    let rule = Rule {
        field: RuleField::Name,
        test: RuleTest::StartsWith,
        value: value.into(),
    };
    SmartBin {
        rules: vec![rule; count],
        ..bin("f7")
    }
}

/// A smart bin of `id` of the media where Ada is seen.
fn bin(id: &str) -> SmartBin {
    SmartBin {
        id: id.into(),
        name: "Ada".into(),
        all: true,
        rules: vec![Rule {
            field: RuleField::People,
            test: RuleTest::Contains,
            value: "Ada".into(),
        }],
    }
}

/// A style of white letters with a gold highlight, near the bottom of the picture, in the
/// engine's font, with no outline, no box and no animation.
fn plain_style() -> CaptionStyle {
    CaptionStyle {
        font: String::new(),
        size: 0.05,
        color: Rgba([255, 255, 255, 255]),
        highlight: Rgba([255, 215, 0, 255]),
        outline: None,
        background: None,
        x: 0.5,
        y: 0.9,
        align: TextAlign::Center,
        animation: CaptionAnimation::None,
    }
}

/// Every setting of the project's own, each other than its default.
fn every_project_setting() -> ProjectAi {
    ProjectAi {
        speakers: vec![
            Speaker {
                id: "sp-0000abcd".into(),
                name: "Ada".into(),
            },
            Speaker {
                id: "sp-0000abce".into(),
                name: String::new(),
            },
        ],
        voices: Some(hex(64)),
        people: vec![
            Person {
                role: "Host".into(),
                ..person("pe-00000001", "Ada")
            },
            person("pe-00000002", ""),
        ],
        faces: Some(hex(64)),
        smart_bins: vec![bin("f7")],
        subtitles: SubtitleSettings {
            max_line: 42,
            lines: 2,
            language: "zh".into(),
            ..SubtitleSettings::default()
        },
        speaker_detection: true,
        auto_bins: AutoBins {
            people: true,
            sound: true,
        },
        frame_interpolation: FrameInterpolation {
            motion: MotionEstimation::SpeedWarpBetter,
            range: MotionRange::Large,
        },
        output_super_scale: Some(OutputSuperScale {
            mode: OutputScale::Auto,
            enhanced: true,
            sharpness: 0.3,
            noise: 0.7,
        }),
    }
}

/// A transcript of the talk: a word of a speaker, a silence, a word struck out of which the
/// model was not sure, and a mark of punctuation joined to it.
fn transcript() -> Transcript {
    let word = |start_us: i64, end_us: i64, text: &str| Word {
        start_us,
        end_us,
        text: text.into(),
        confidence: 1.0,
        joined: false,
        silence: false,
        deleted: false,
        speaker: None,
    };
    Transcript {
        version: TRANSCRIPT_VERSION,
        kind: "transcript".into(),
        media: hex(64),
        language: "en".into(),
        engine: "whisper".into(),
        words: vec![
            Word {
                speaker: Some("sp-0000abcd".into()),
                ..word(0, 400_000, "Hello")
            },
            Word {
                silence: true,
                ..word(400_000, 900_000, "")
            },
            Word {
                confidence: 0.75,
                deleted: true,
                ..word(900_000, 1_200_000, "world")
            },
            Word {
                joined: true,
                ..word(1_200_000, 1_300_000, "!")
            },
        ],
        sentences: vec![[0, 4]],
    }
}

/// The beats of the talk: three, the first a downbeat.
fn beats() -> Beats {
    Beats {
        version: BEATS_VERSION,
        kind: "beats".into(),
        media: hex(64),
        beats_us: vec![0, 500_000, 1_000_000],
        downbeats: vec![0],
    }
}

/// The face library of a project of the talk alone: one face, seen once, of Ada.
fn faces() -> Faces {
    Faces {
        version: FACES_VERSION,
        kind: "faces".into(),
        model: FACES_MODEL.into(),
        media: vec![MediaFaces {
            media: hex(64),
            rate: Rate { num: 25, den: 1 },
            tracks: vec![FaceTrack {
                track: 0,
                samples: vec![FaceSample {
                    frame: 12,
                    rect: [0.25, 0.25, 0.5, 0.5],
                    score: 0.9,
                }],
                best: 0,
                embedding: vec![1.0, 0.0],
                person: Some("pe-00000001".into()),
                manual: false,
            }],
        }],
        people: vec![FaceCluster {
            person: "pe-00000001".into(),
            centroid: vec![1.0, 0.0],
        }],
    }
}

/// The voice prints of a project of one speaker.
fn voices() -> VoicePrints {
    VoicePrints {
        version: VOICES_VERSION,
        kind: "voices".into(),
        model: VOICES_MODEL.into(),
        voices: vec![Voice {
            speaker: "sp-0000abcd".into(),
            centroid: vec![0.6, 0.8],
            count: 4,
        }],
    }
}

#[test]
fn the_containers_that_hold_nothing_are_written_as_nothing_and_read_back_from_nothing() {
    assert_eq!(serde_json::to_value(MediaAi::default()).unwrap(), json!({}));
    assert_eq!(serde_json::to_value(ClipAi::default()).unwrap(), json!({}));
    assert_eq!(
        serde_json::to_value(ProjectAi::default()).unwrap(),
        json!({})
    );
    let media: MediaAi = serde_json::from_value(json!({})).unwrap();
    let clip: ClipAi = serde_json::from_value(json!({})).unwrap();
    let project: ProjectAi = serde_json::from_value(json!({})).unwrap();
    assert_eq!(media, MediaAi::default());
    assert_eq!(clip, ClipAi::default());
    assert_eq!(project, ProjectAi::default());
    assert_eq!(
        [media.is_empty(), clip.is_empty(), project.is_empty()],
        [true; 3]
    );
}

#[test]
fn media_with_every_field_set_is_not_empty_passes_its_check_and_is_read_back_the_same() {
    let project = ProjectAi {
        people: vec![person("pe-00000001", "Ada")],
        ..ProjectAi::default()
    };
    let sound = SoundClass {
        category: SoundCategory::Music,
        labels: vec!["Music".into(), "Guitar".into()],
        model: "yamnet/1".into(),
    };
    let ai = MediaAi {
        transcript: Some(reference()),
        people: vec!["pe-00000001".into()],
        sound: Some(sound),
        beats: Some(beats_ref()),
        super_scale: Some(SuperScale {
            factor: 3,
            enhanced: true,
            sharpness: 0.25,
            noise: 0.75,
        }),
        scaled: Some(scaled()),
    };
    let written = serde_json::to_value(&ai).unwrap();
    assert_eq!(written["people"], json!(["pe-00000001"]));
    assert_eq!(
        written["sound"],
        json!({"category": "music", "labels": ["Music", "Guitar"], "model": "yamnet/1"})
    );
    assert_eq!(
        written["beats"],
        json!({"digest": hex(64), "bpm": 120.0, "meter": 4, "model": "beat_this/1"})
    );
    assert_eq!(
        written["super_scale"],
        json!({"factor": 3, "enhanced": true, "sharpness": 0.25, "noise": 0.75})
    );
    assert_eq!(serde_json::from_value::<MediaAi>(written).unwrap(), ai);
    assert_eq!(check_media(&ai, &talk(), &project), Ok(()));
    // Each field alone is something to write.
    let each = [
        MediaAi {
            transcript: Some(reference()),
            ..MediaAi::default()
        },
        MediaAi {
            people: vec!["pe-00000001".into()],
            ..MediaAi::default()
        },
        MediaAi {
            beats: Some(beats_ref()),
            ..MediaAi::default()
        },
        MediaAi {
            super_scale: Some(SuperScale::new(2)),
            ..MediaAi::default()
        },
        MediaAi {
            scaled: Some(scaled()),
            ..MediaAi::default()
        },
        ai,
    ];
    let empty: Vec<bool> = each.iter().map(MediaAi::is_empty).collect();
    assert_eq!(empty, [false; 6]);
}

#[test]
fn a_clip_with_every_field_set_is_read_back_the_same() {
    let ai = ClipAi {
        motion: Some(Motion {
            estimation: Some(MotionEstimation::EnhancedFaster),
            range: Some(MotionRange::Small),
        }),
        sound: Some(SoundAi {
            voice_isolation: Some(VoiceIsolation::default()),
            ..SoundAi::default()
        }),
    };
    let written = serde_json::to_value(&ai).unwrap();
    assert_eq!(
        written["motion"],
        json!({"estimation": "enhanced_faster", "range": "small"})
    );
    assert_eq!(serde_json::from_value::<ClipAi>(written).unwrap(), ai);
    let only_sound = ClipAi {
        motion: None,
        ..ai.clone()
    };
    assert_eq!([ai.is_empty(), only_sound.is_empty()], [false, false]);
}

#[test]
fn a_project_with_every_setting_is_written_by_the_names_of_the_spec_and_read_back_the_same() {
    let ai = every_project_setting();
    let written = serde_json::to_value(&ai).unwrap();
    assert_eq!(
        written["speakers"],
        json!([{"id": "sp-0000abcd", "name": "Ada"}, {"id": "sp-0000abce"}])
    );
    assert_eq!(
        written["people"],
        json!([{"id": "pe-00000001", "name": "Ada", "role": "Host"}, {"id": "pe-00000002"}])
    );
    assert_eq!(
        written["smart_bins"],
        json!([{"id": "f7", "name": "Ada", "rules": [
            {"field": "people", "test": "contains", "value": "Ada"}
        ]}])
    );
    assert_eq!(
        written["subtitles"],
        json!({"max_line": 42, "min_duration_ms": 3000, "max_per_second": 30, "lines": 2,
               "gap_frames": 0, "language": "zh"})
    );
    assert_eq!(written["speaker_detection"], json!(true));
    assert_eq!(written["auto_bins"], json!({"people": true, "sound": true}));
    assert_eq!(
        written["frame_interpolation"],
        json!({"motion": "speed_warp_better", "range": "large"})
    );
    assert_eq!(
        written["output_super_scale"],
        json!({"mode": "auto", "enhanced": true, "sharpness": 0.3, "noise": 0.7})
    );
    assert_eq!(serde_json::from_value::<ProjectAi>(written).unwrap(), ai);
    assert_eq!(check_project(&ai), Ok(()));
    assert_eq!([ai.is_empty()], [false]);
}

#[test]
fn settings_at_their_defaults_are_not_written_and_are_read_so_where_they_are_left_out() {
    let word: Word =
        serde_json::from_value(json!({"start_us": 0, "end_us": 1, "text": "a"})).unwrap();
    let plain = Word {
        start_us: 0,
        end_us: 1,
        text: "a".into(),
        confidence: 1.0,
        joined: false,
        silence: false,
        deleted: false,
        speaker: None,
    };
    assert_eq!(word, plain);
    assert_eq!(
        serde_json::to_value(&word).unwrap(),
        json!({"start_us": 0, "end_us": 1, "text": "a"})
    );
    assert_eq!(
        serde_json::to_value(reference()).unwrap(),
        json!({"digest": hex(64), "language": "en", "engine": "whisper", "of": hex(64)})
    );
    assert_eq!(
        serde_json::to_value(person("pe-1", "")).unwrap(),
        json!({"id": "pe-1"})
    );
    assert_eq!(
        serde_json::to_value(SuperScale::new(3)).unwrap(),
        json!({"factor": 3, "sharpness": 0.5, "noise": 0.5})
    );
    let output = OutputSuperScale {
        mode: OutputScale::X4,
        enhanced: false,
        sharpness: 1.0,
        noise: 0.0,
    };
    assert_eq!(
        serde_json::to_value(output).unwrap(),
        json!({"mode": "x4", "sharpness": 1.0, "noise": 0.0})
    );
    assert_eq!(
        serde_json::to_value(class(vec![], MANUAL)).unwrap(),
        json!({"category": "effect", "model": "manual"})
    );
    let read: SmartBin = serde_json::from_value(json!({"id": "f1", "name": "Ada", "rules": [
        {"field": "people", "test": "contains", "value": "Ada"}
    ]}))
    .unwrap();
    assert_eq!(read, bin("f1"));
    for unset in [
        serde_json::to_value(FrameInterpolation::default()).unwrap(),
        serde_json::to_value(Motion::default()).unwrap(),
        serde_json::to_value(AutoBins::default()).unwrap(),
    ] {
        assert_eq!(unset, json!({}));
    }
    let library = faces();
    let unassigned = FaceTrack {
        person: None,
        ..library.media[0].tracks[0].clone()
    };
    let written = serde_json::to_value(&unassigned).unwrap();
    assert_eq!([written.get("person"), written.get("manual")], [None, None]);
}

#[test]
fn subtitle_settings_are_read_from_nothing_as_the_defaults_and_written_whole() {
    let read: SubtitleSettings = serde_json::from_value(json!({})).unwrap();
    assert_eq!(read, SubtitleSettings::default());
    assert_eq!(
        serde_json::to_value(&read).unwrap(),
        json!({"max_line": 60, "min_duration_ms": 3000, "max_per_second": 30, "lines": 1,
               "gap_frames": 0})
    );
    let changed = SubtitleSettings {
        gap_frames: 2,
        ..SubtitleSettings::default()
    };
    assert_eq!([read.is_default(), changed.is_default()], [true, false]);
    // A project that sets only them writes them alone.
    let project = ProjectAi {
        subtitles: changed,
        ..ProjectAi::default()
    };
    assert_eq!(
        serde_json::to_value(&project).unwrap(),
        json!({"subtitles": {"max_line": 60, "min_duration_ms": 3000, "max_per_second": 30,
                             "lines": 1, "gap_frames": 2}})
    );
}

#[test]
fn a_smooth_cut_that_sets_nothing_is_better_by_speed_warp_and_its_check_refuses_nothing() {
    let read: SmoothCut = serde_json::from_value(json!({})).unwrap();
    assert_eq!(read, SmoothCut::DEFAULT);
    assert_eq!(
        SmoothCut::default(),
        SmoothCut {
            mode: SmoothMode::Better,
            speed_warp: true
        }
    );
    assert_eq!(
        serde_json::to_value(SmoothCut::DEFAULT).unwrap(),
        json!({"mode": "better", "speed_warp": true})
    );
    let faster: SmoothCut =
        serde_json::from_value(json!({"mode": "faster", "speed_warp": false})).unwrap();
    for cut in [read, faster] {
        assert_eq!(cut.check(), Ok(()), "{cut:?}");
    }
}

#[test]
fn a_caption_style_is_read_with_the_engines_font_no_outline_no_box_and_no_animation() {
    let style: CaptionStyle = serde_json::from_value(json!({
        "size": 0.05, "color": "#ffffffff", "highlight": "#ffd700ff", "x": 0.5, "y": 0.9,
        "align": "center"
    }))
    .unwrap();
    assert_eq!(style, plain_style());
    assert_eq!(
        serde_json::to_value(&style).unwrap(),
        json!({"size": 0.05, "color": "#ffffffff", "highlight": "#ffd700ff", "x": 0.5,
               "y": 0.9, "align": "center", "animation": "none"})
    );
    assert_eq!(style.check(), Ok(()));
}

#[test]
fn the_kinds_are_written_in_snake_case() {
    let written = [
        serde_json::to_value(MotionEstimation::SpeedWarpBetter).unwrap(),
        serde_json::to_value(MotionRange::Small).unwrap(),
        serde_json::to_value(OutputScale::X2).unwrap(),
        serde_json::to_value(RuleField::SoundCategory).unwrap(),
        serde_json::to_value(RuleTest::StartsWith).unwrap(),
        serde_json::to_value(SoundCategory::Uncategorized).unwrap(),
        serde_json::to_value(SmoothMode::Faster).unwrap(),
        serde_json::to_value(CaptionAnimation::WordByWord).unwrap(),
    ];
    let names = [
        "speed_warp_better",
        "small",
        "x2",
        "sound_category",
        "starts_with",
        "uncategorized",
        "faster",
        "word_by_word",
    ];
    assert_eq!(written, names.map(Value::from));
}

#[test]
fn the_changes_of_a_transcript_are_read_by_their_kind() {
    let read = |change: Value| serde_json::from_value::<TranscriptChange>(change).unwrap();
    assert_eq!(
        read(json!({"kind": "text", "word": 3, "text": "World"})),
        TranscriptChange::Text {
            word: 3,
            text: "World".into()
        }
    );
    assert_eq!(
        read(json!({"kind": "delete", "from": 1, "to": 3})),
        TranscriptChange::Delete { from: 1, to: 3 }
    );
    assert_eq!(
        read(json!({"kind": "undelete", "from": 1, "to": 3})),
        TranscriptChange::Undelete { from: 1, to: 3 }
    );
    assert_eq!(
        read(json!({"kind": "speaker", "from": 0, "to": 2})),
        TranscriptChange::Speaker {
            from: 0,
            to: 2,
            speaker: None
        }
    );
    assert_eq!(
        read(json!({"kind": "replace", "find": "colour", "with": "color"})),
        TranscriptChange::Replace {
            find: "colour".into(),
            with: "color".into(),
            whole: false
        }
    );
    let unknown = json!({"kind": "delete", "from": 1, "to": 3, "all": true});
    assert!(serde_json::from_value::<TranscriptChange>(unknown).is_err());
}

#[test]
fn a_transcript_is_refused_by_its_digests_its_language_and_its_engine() {
    let good = reference();
    assert_eq!(good.check(), Ok(()));
    let wrong = [
        TranscriptRef {
            digest: hex(63),
            ..good.clone()
        },
        TranscriptRef {
            digest: hex(64).to_uppercase(),
            ..good.clone()
        },
        TranscriptRef {
            of: "x".repeat(64),
            ..good.clone()
        },
        TranscriptRef {
            language: "a".repeat(36),
            ..good.clone()
        },
        TranscriptRef {
            engine: String::new(),
            ..good.clone()
        },
        TranscriptRef {
            engine: "e".repeat(201),
            ..good.clone()
        },
    ];
    for each in &wrong {
        assert_eq!(each.check(), Err(out("transcript")), "{each:?}");
        let media = MediaAi {
            transcript: Some(each.clone()),
            ..MediaAi::default()
        };
        assert_eq!(
            check_media(&media, &talk(), &ProjectAi::default()),
            Err(out("transcript"))
        );
    }
    let edges = [
        TranscriptRef {
            language: "a".repeat(35),
            ..good.clone()
        },
        TranscriptRef {
            language: String::new(),
            ..good.clone()
        },
        TranscriptRef {
            engine: "e".repeat(200),
            ..good.clone()
        },
        TranscriptRef {
            speakers: true,
            ..good
        },
    ];
    for each in &edges {
        assert_eq!(each.check(), Ok(()), "{each:?}");
    }
}

#[test]
fn the_speakers_of_a_project_are_refused_by_their_ids_and_names() {
    let project = |speakers: Vec<Speaker>| ProjectAi {
        speakers,
        ..ProjectAi::default()
    };
    let longest = "s".repeat(LONGEST_ID);
    for good in [
        vec![speaker("sp-0000abcd", "Ada"), speaker("sp-0000abce", "")],
        vec![speaker(&longest, &"n".repeat(100))],
    ] {
        assert_eq!(check_project(&project(good)), Ok(()));
    }
    assert_eq!(
        check_project(&project(vec![
            speaker("sp-1", "Ada"),
            speaker("sp-1", "Bo")
        ])),
        Err(OpError::Taken {
            what: "speaker",
            id: "sp-1".into()
        })
    );
    assert_eq!(
        check_project(&project(vec![speaker("$s", "")])),
        Err(OpError::Dollar { id: "$s".into() })
    );
    let too_long = format!("{longest}s");
    for wrong in [
        speaker("", "Ada"),
        speaker(&too_long, ""),
        speaker("sp-1", &"n".repeat(101)),
    ] {
        assert_eq!(wrong.check(), Err(out("speaker")), "{wrong:?}");
        assert_eq!(check_project(&project(vec![wrong])), Err(out("speaker")));
    }
}

#[test]
fn the_people_of_a_project_are_refused_by_their_ids_names_and_roles() {
    let project = |people: Vec<Person>| ProjectAi {
        people,
        ..ProjectAi::default()
    };
    assert_eq!(
        check_project(&project(vec![
            person("pe-00000001", "Ada"),
            person("pe-00000002", "")
        ])),
        Ok(())
    );
    assert_eq!(
        check_project(&project(vec![person("pe-1", "Ada"), person("pe-1", "")])),
        Err(OpError::Taken {
            what: "person",
            id: "pe-1".into()
        })
    );
    assert_eq!(
        check_project(&project(vec![person("$p", "")])),
        Err(OpError::Dollar { id: "$p".into() })
    );
    let wrong = [
        person("", "Ada"),
        person(&"p".repeat(LONGEST_ID + 1), ""),
        person("pe-1", &"n".repeat(101)),
        Person {
            role: "r".repeat(101),
            ..person("pe-1", "Ada")
        },
    ];
    for each in wrong {
        assert_eq!(each.check(), Err(out("person")), "{each:?}");
        assert_eq!(check_project(&project(vec![each])), Err(out("person")));
    }
}

#[test]
fn media_names_people_of_the_project_each_named_and_each_once() {
    let project = ProjectAi {
        people: vec![person("pe-00000001", "Ada"), person("pe-00000002", "")],
        ..ProjectAi::default()
    };
    assert_eq!(
        check_media(&naming(&["pe-00000001"]), &talk(), &project),
        Ok(())
    );
    assert_eq!(
        check_media(&naming(&["pe-00000009"]), &talk(), &project),
        Err(OpError::Missing {
            what: "person",
            id: "pe-00000009".into()
        })
    );
    for wrong in [&["pe-00000002"][..], &["pe-00000001", "pe-00000001"][..]] {
        assert_eq!(
            check_media(&naming(wrong), &talk(), &project),
            Err(out("people")),
            "{wrong:?}"
        );
    }
}

#[test]
fn a_person_in_use_is_told_by_the_first_media_that_names_them() {
    let mut first = talk();
    first.ai.people = vec!["pe-00000001".into()];
    let mut second = talk();
    second.id = "m2".into();
    second.ai.people = vec!["pe-00000001".into(), "pe-00000002".into()];
    let media = [first, second];
    assert_eq!(person_in_use(&media, "pe-00000001"), Some("m1"));
    assert_eq!(person_in_use(&media, "pe-00000002"), Some("m2"));
    assert_eq!(person_in_use(&media, "pe-00000003"), None);
    assert_eq!(person_in_use(&[] as &[Media], "pe-00000001"), None);
}

#[test]
fn a_sound_class_is_refused_by_its_labels_and_what_told_it_and_may_be_set_by_hand() {
    let good = [
        class(several(MOST_LABELS), "yamnet/1"),
        class(vec![], MANUAL),
        class(vec!["l".repeat(LONGEST_LABEL)], "level/1"),
        class(vec![], &"m".repeat(LONGEST_MODEL)),
    ];
    for each in &good {
        assert_eq!(each.check(), Ok(()), "{each:?}");
    }
    let wrong = [
        class(several(MOST_LABELS + 1), "yamnet/1"),
        class(vec![String::new()], "yamnet/1"),
        class(vec!["l".repeat(LONGEST_LABEL + 1)], "yamnet/1"),
        class(vec!["Dog".into(), "Dog".into()], "yamnet/1"),
        class(vec![], ""),
        class(vec![], &"m".repeat(LONGEST_MODEL + 1)),
    ];
    for each in wrong {
        assert_eq!(each.check(), Err(out("sound_class")), "{each:?}");
        let media = MediaAi {
            sound: Some(each),
            ..MediaAi::default()
        };
        assert_eq!(
            check_media(&media, &talk(), &ProjectAi::default()),
            Err(out("sound_class"))
        );
    }
}

#[test]
fn beats_are_refused_by_their_digest_tempo_meter_and_what_found_them() {
    let good = beats_ref();
    for bpm in [20.0, 300.0] {
        assert_eq!(
            BeatsRef {
                bpm,
                ..good.clone()
            }
            .check(),
            Ok(()),
            "{bpm}"
        );
    }
    for meter in [0, 3, 4] {
        assert_eq!(
            BeatsRef {
                meter,
                ..good.clone()
            }
            .check(),
            Ok(()),
            "{meter}"
        );
    }
    let mut wrong: Vec<BeatsRef> = [19.99, 300.01, f64::NAN, f64::INFINITY]
        .map(|bpm| BeatsRef {
            bpm,
            ..good.clone()
        })
        .into();
    wrong.extend([1, 2, 5].map(|meter| BeatsRef {
        meter,
        ..good.clone()
    }));
    wrong.push(BeatsRef {
        digest: hex(65),
        ..good.clone()
    });
    wrong.push(BeatsRef {
        model: String::new(),
        ..good
    });
    for each in wrong {
        assert_eq!(each.check(), Err(out("beats")), "{each:?}");
        let media = MediaAi {
            beats: Some(each),
            ..MediaAi::default()
        };
        assert_eq!(
            check_media(&media, &talk(), &ProjectAi::default()),
            Err(out("beats"))
        );
    }
}

#[test]
fn a_super_scale_is_refused_by_its_factor_and_its_levels_which_are_free_only_when_enhanced() {
    let scale = |factor: u8, enhanced: bool, sharpness: f64, noise: f64| SuperScale {
        factor,
        enhanced,
        sharpness,
        noise,
    };
    for good in [
        scale(2, false, 0.5, 0.5),
        scale(3, false, 0.0, 1.0),
        scale(4, false, 1.0, 0.0),
        scale(2, true, 0.3, 0.7),
        SuperScale::new(4),
    ] {
        assert_eq!(good.check(), Ok(()), "{good:?}");
    }
    for wrong in [
        scale(1, false, 0.5, 0.5),
        scale(5, false, 0.5, 0.5),
        scale(2, false, 0.3, 0.5),
        scale(2, false, 0.5, 0.25),
        scale(2, true, 1.1, 0.5),
        scale(2, true, 0.5, -0.1),
        scale(2, true, f64::NAN, 0.5),
    ] {
        assert_eq!(wrong.check(), Err(out("super_scale")), "{wrong:?}");
    }
    let output = |mode: OutputScale, enhanced: bool, sharpness: f64| OutputSuperScale {
        mode,
        enhanced,
        sharpness,
        noise: 0.5,
    };
    let project = |output: OutputSuperScale| ProjectAi {
        output_super_scale: Some(output),
        ..ProjectAi::default()
    };
    for good in [
        output(OutputScale::X2, false, 1.0),
        output(OutputScale::X4, true, 0.1),
        output(OutputScale::Auto, false, 0.0),
    ] {
        assert_eq!(check_project(&project(good)), Ok(()));
    }
    for wrong in [
        output(OutputScale::X3, false, 0.1),
        output(OutputScale::Auto, true, 2.0),
    ] {
        assert_eq!(check_project(&project(wrong)), Err(out("super_scale")));
    }
}

#[test]
fn super_scale_is_refused_of_a_still_of_sound_alone_and_of_camera_raw() {
    let ai = MediaAi {
        super_scale: Some(SuperScale::new(2)),
        ..MediaAi::default()
    };
    let project = ProjectAi::default();
    assert_eq!(check_media(&ai, &talk(), &project), Ok(()));
    let mut still = talk();
    still.facts.video.as_mut().unwrap().still = true;
    let mut sound_alone = talk();
    sound_alone.facts.video = None;
    let mut developed = talk();
    developed.raw = Some(CameraRaw::default());
    let mut read = talk();
    read.read_by = Some("blackmagic-raw".into());
    // Of none of them is anything else refused.
    assert_eq!(
        check_media(&MediaAi::default(), &sound_alone, &project),
        Ok(())
    );
    for media in [still, sound_alone, developed, read] {
        assert_eq!(
            check_media(&ai, &media, &project),
            Err(out("super_scale")),
            "{media:?}"
        );
        assert!(!scalable(&media), "{media:?}");
    }
    assert!(scalable(&talk()));
}

#[test]
fn the_record_of_a_scaled_file_is_refused_by_its_path_size_codec_and_digests() {
    let good = scaled();
    for path in [
        "C:\\projects\\talk\\generated\\m1.mov",
        "/home/me/talk/generated/m1.mov",
        "\\\\server\\talk\\generated\\m1.mov",
    ] {
        let each = Scaled {
            path: path.into(),
            ..good.clone()
        };
        assert_eq!(each.check(), Ok(()), "{path}");
    }
    let wrong = [
        Scaled {
            path: "generated/m1.mov".into(),
            ..good.clone()
        },
        Scaled {
            path: "C:/talk/m1\0.mov".into(),
            ..good.clone()
        },
        Scaled {
            width: 0,
            ..good.clone()
        },
        Scaled {
            height: 0,
            ..good.clone()
        },
        Scaled {
            codec: String::new(),
            ..good.clone()
        },
        Scaled {
            codec: "c".repeat(33),
            ..good.clone()
        },
        Scaled {
            digest_of_source: hex(63),
            ..good.clone()
        },
        Scaled {
            settings: hex(64),
            ..good.clone()
        },
        Scaled {
            settings: hex(32).to_uppercase(),
            ..good.clone()
        },
    ];
    for each in wrong {
        assert_eq!(each.check(), Err(out("scaled")), "{each:?}");
        let media = MediaAi {
            scaled: Some(each),
            ..MediaAi::default()
        };
        assert_eq!(
            check_media(&media, &talk(), &ProjectAi::default()),
            Err(out("scaled"))
        );
    }
}

#[test]
fn motion_is_refused_on_a_clip_of_sound_and_sound_by_models_out_of_its_bounds() {
    let moving = ClipAi {
        motion: Some(Motion {
            estimation: Some(MotionEstimation::SpeedWarpBetter),
            range: None,
        }),
        ..ClipAi::default()
    };
    assert_eq!(check_clip(&moving, true), Ok(()));
    assert_eq!(check_clip(&moving, false), Err(out("motion")));
    assert_eq!(check_clip(&ClipAi::default(), false), Ok(()));
    let sounding = |sound: SoundAi| ClipAi {
        sound: Some(sound),
        ..ClipAi::default()
    };
    let good = SoundAi {
        voice_isolation: Some(VoiceIsolation {
            amount: 100.0,
            ..VoiceIsolation::default()
        }),
        dialogue_leveler: Some(DialogueLeveler {
            output_gain_db: 6.0,
            ..DialogueLeveler::default()
        }),
        dialogue_separator: Some(DialogueSeparator {
            voice_db: -60.0,
            background_db: 12.0,
            ..DialogueSeparator::default()
        }),
        music_remixer: Some(MusicRemixer {
            drums: StemLevel {
                gain_db: 12.0,
                mute: true,
            },
            ..MusicRemixer::default()
        }),
    };
    // A clip of picture keeps its sound by models as it was set.
    for of_picture in [true, false] {
        assert_eq!(check_clip(&sounding(good.clone()), of_picture), Ok(()));
    }
    let wrong = [
        SoundAi {
            voice_isolation: Some(VoiceIsolation {
                amount: 100.5,
                ..VoiceIsolation::default()
            }),
            ..SoundAi::default()
        },
        SoundAi {
            voice_isolation: Some(VoiceIsolation {
                amount: f64::NAN,
                ..VoiceIsolation::default()
            }),
            ..SoundAi::default()
        },
        SoundAi {
            dialogue_leveler: Some(DialogueLeveler {
                output_gain_db: -0.5,
                ..DialogueLeveler::default()
            }),
            ..SoundAi::default()
        },
        SoundAi {
            dialogue_separator: Some(DialogueSeparator {
                ambience_db: 12.5,
                ..DialogueSeparator::default()
            }),
            ..SoundAi::default()
        },
        SoundAi {
            music_remixer: Some(MusicRemixer {
                other: StemLevel {
                    gain_db: -60.5,
                    mute: false,
                },
                ..MusicRemixer::default()
            }),
            ..SoundAi::default()
        },
    ];
    for sound in wrong {
        assert_eq!(check_clip(&sounding(sound), false), Err(out("sound_ai")));
    }
}

#[test]
fn the_words_of_a_subtitle_lie_in_its_text_by_characters_in_order_apart_and_within_the_cue() {
    // Eight characters, twelve bytes.
    let text = "你好 world";
    let word = |from, to, at, length| CueWord {
        from,
        to,
        at,
        length,
    };
    assert_eq!(check_words(&[], text, 10), Ok(()));
    assert_eq!(
        check_words(&[word(0, 2, 0, 5), word(3, 8, 5, 5)], text, 10),
        Ok(())
    );
    // Words that meet, a word said for no frame, and one said to the end of the cue.
    assert_eq!(
        check_words(&[word(0, 1, 0, 0), word(1, 2, 0, 10)], text, 10),
        Ok(())
    );
    let wrong = [
        // Past the text by characters, though not by bytes.
        vec![word(3, 9, 0, 1)],
        // Of no character.
        vec![word(2, 2, 0, 1)],
        // Over the word before it.
        vec![word(0, 3, 0, 1), word(2, 8, 1, 1)],
        // Before the word before it.
        vec![word(3, 8, 0, 1), word(0, 2, 1, 1)],
        // Said before the subtitle, for less than nothing, or past its end.
        vec![word(0, 2, -1, 1)],
        vec![word(0, 2, 0, -1)],
        vec![word(0, 2, 6, 5)],
        vec![word(0, 2, i64::MAX, 1)],
    ];
    for words in &wrong {
        assert_eq!(check_words(words, text, 10), Err(out("words")), "{words:?}");
    }
}

#[test]
fn a_caption_style_is_refused_by_its_size_outline_box_place_and_font() {
    let black = Rgba([0, 0, 0, 255]);
    let full = CaptionStyle {
        font: "f".repeat(LONGEST_FONT),
        size: 0.3,
        outline: Some(CaptionOutline {
            color: black,
            width: 0.5,
        }),
        background: Some(CaptionBox {
            color: black,
            padding: 2.0,
            radius: 2.0,
        }),
        x: 1.0,
        y: 0.0,
        animation: CaptionAnimation::Karaoke,
        ..plain_style()
    };
    assert_eq!(full.check(), Ok(()));
    let smallest = CaptionStyle {
        size: 0.01,
        ..plain_style()
    };
    assert_eq!(smallest.check(), Ok(()));
    let boxed = |padding: f64, radius: f64| CaptionStyle {
        background: Some(CaptionBox {
            color: black,
            padding,
            radius,
        }),
        ..plain_style()
    };
    let wrong = [
        CaptionStyle {
            size: 0.009,
            ..plain_style()
        },
        CaptionStyle {
            size: 0.31,
            ..plain_style()
        },
        CaptionStyle {
            size: f64::NAN,
            ..plain_style()
        },
        CaptionStyle {
            outline: Some(CaptionOutline {
                color: black,
                width: 0.51,
            }),
            ..plain_style()
        },
        boxed(2.1, 0.0),
        boxed(0.0, -0.1),
        CaptionStyle {
            x: 1.01,
            ..plain_style()
        },
        CaptionStyle {
            y: -0.01,
            ..plain_style()
        },
        CaptionStyle {
            font: "f".repeat(LONGEST_FONT + 1),
            ..plain_style()
        },
    ];
    for style in &wrong {
        assert_eq!(style.check(), Err(out("caption_style")), "{style:?}");
    }
}

#[test]
fn subtitle_settings_are_refused_out_of_their_bounds() {
    let with = SubtitleSettings::default;
    let edges = [
        SubtitleSettings {
            max_line: 1,
            ..with()
        },
        SubtitleSettings {
            max_line: 200,
            ..with()
        },
        SubtitleSettings {
            min_duration_ms: 0,
            ..with()
        },
        SubtitleSettings {
            min_duration_ms: 60_000,
            ..with()
        },
        SubtitleSettings {
            max_per_second: 1,
            ..with()
        },
        SubtitleSettings {
            max_per_second: 100,
            ..with()
        },
        SubtitleSettings { lines: 2, ..with() },
        SubtitleSettings {
            gap_frames: 100,
            ..with()
        },
        SubtitleSettings {
            language: "en-GB".into(),
            ..with()
        },
        SubtitleSettings {
            language: "yue".into(),
            ..with()
        },
    ];
    for each in &edges {
        assert_eq!(each.check(), Ok(()), "{each:?}");
    }
    let wrong = [
        SubtitleSettings {
            max_line: 0,
            ..with()
        },
        SubtitleSettings {
            max_line: 201,
            ..with()
        },
        SubtitleSettings {
            min_duration_ms: 60_001,
            ..with()
        },
        SubtitleSettings {
            max_per_second: 0,
            ..with()
        },
        SubtitleSettings {
            max_per_second: 101,
            ..with()
        },
        SubtitleSettings { lines: 0, ..with() },
        SubtitleSettings { lines: 3, ..with() },
        SubtitleSettings {
            gap_frames: 101,
            ..with()
        },
        SubtitleSettings {
            language: "english".into(),
            ..with()
        },
        SubtitleSettings {
            language: "en_GB".into(),
            ..with()
        },
    ];
    for each in wrong {
        assert_eq!(each.check(), Err(out("subtitle_settings")), "{each:?}");
        let project = ProjectAi {
            subtitles: each,
            ..ProjectAi::default()
        };
        assert_eq!(check_project(&project), Err(out("subtitle_settings")));
    }
}

#[test]
fn smart_bins_are_refused_by_their_ids_names_and_rules() {
    let project = |smart_bins: Vec<SmartBin>| ProjectAi {
        smart_bins,
        ..ProjectAi::default()
    };
    assert_eq!(check_project(&project(vec![bin("f7"), bin("f8")])), Ok(()));
    assert_eq!(
        check_project(&project(vec![bin("f7"), bin("f7")])),
        Err(OpError::Taken {
            what: "smart_bin",
            id: "f7".into()
        })
    );
    assert_eq!(
        check_project(&project(vec![bin("$b")])),
        Err(OpError::Dollar { id: "$b".into() })
    );
    for good in [
        ruled(MOST_RULES, "Interview"),
        ruled(1, &"v".repeat(200)),
        ruled(1, ""),
        named(&"n".repeat(100)),
        bin(&"b".repeat(LONGEST_ID)),
    ] {
        assert_eq!(good.check(), Ok(()), "{good:?}");
    }
    for wrong in [
        bin(""),
        bin(&"b".repeat(LONGEST_ID + 1)),
        named(""),
        named(&"n".repeat(101)),
        ruled(0, "Interview"),
        ruled(MOST_RULES + 1, "Interview"),
        ruled(1, &"v".repeat(201)),
    ] {
        assert_eq!(wrong.check(), Err(out("smart_bin")), "{wrong:?}");
        assert_eq!(check_project(&project(vec![wrong])), Err(out("smart_bin")));
    }
}

#[test]
fn the_digests_of_the_voice_prints_and_of_the_face_library_are_64_lowercase_hexadecimal_digits() {
    let voices = ProjectAi {
        voices: Some(hex(63)),
        ..ProjectAi::default()
    };
    assert_eq!(check_project(&voices), Err(out("voices")));
    let faces = ProjectAi {
        faces: Some(hex(64).to_uppercase()),
        ..ProjectAi::default()
    };
    assert_eq!(check_project(&faces), Err(out("faces")));
}

#[test]
fn the_analyses_are_written_to_the_same_compact_bytes_in_the_order_of_their_fields() {
    let media = hex(64);
    let written = [
        (
            transcript().to_bytes(),
            r#"{"version":1,"kind":"transcript","media":"MEDIA","language":"en","engine":"whisper","words":[{"start_us":0,"end_us":400000,"text":"Hello","speaker":"sp-0000abcd"},{"start_us":400000,"end_us":900000,"text":"","silence":true},{"start_us":900000,"end_us":1200000,"text":"world","confidence":0.75,"deleted":true},{"start_us":1200000,"end_us":1300000,"text":"!","joined":true}],"sentences":[[0,4]]}"#,
        ),
        (
            voices().to_bytes(),
            r#"{"version":1,"kind":"voices","model":"campplus_zh_en/1","voices":[{"speaker":"sp-0000abcd","centroid":[0.6,0.8],"count":4}]}"#,
        ),
        (
            faces().to_bytes(),
            r#"{"version":1,"kind":"faces","model":"yunet/1+sface/1","media":[{"media":"MEDIA","rate":{"num":25,"den":1},"tracks":[{"track":0,"samples":[{"frame":12,"rect":[0.25,0.25,0.5,0.5],"score":0.9}],"best":0,"embedding":[1.0,0.0],"person":"pe-00000001"}]}],"people":[{"person":"pe-00000001","centroid":[1.0,0.0]}]}"#,
        ),
        (
            beats().to_bytes(),
            r#"{"version":1,"kind":"beats","media":"MEDIA","beats_us":[0,500000,1000000],"downbeats":[0]}"#,
        ),
    ];
    for (bytes, expected) in written {
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            expected.replace("MEDIA", &media)
        );
    }
}

#[test]
fn the_analyses_are_read_back_from_their_bytes_as_they_were() {
    let transcript = transcript();
    assert_eq!(
        Transcript::from_bytes(&transcript.to_bytes()).unwrap(),
        transcript
    );
    let voices = voices();
    assert_eq!(VoicePrints::from_bytes(&voices.to_bytes()).unwrap(), voices);
    let faces = faces();
    assert_eq!(Faces::from_bytes(&faces.to_bytes()).unwrap(), faces);
    let beats = beats();
    assert_eq!(Beats::from_bytes(&beats.to_bytes()).unwrap(), beats);
    // Written again, they are the same bytes.
    let again = Transcript::from_bytes(&transcript.to_bytes()).unwrap();
    assert_eq!(again.to_bytes(), transcript.to_bytes());
}

#[test]
fn an_analysis_of_another_version_or_of_another_kind_is_refused() {
    let later = |bytes: Vec<u8>| {
        String::from_utf8(bytes)
            .unwrap()
            .replacen("\"version\":1", "\"version\":2", 1)
            .into_bytes()
    };
    let refusals = [
        Transcript::from_bytes(&later(transcript().to_bytes())).unwrap_err(),
        VoicePrints::from_bytes(&later(voices().to_bytes())).unwrap_err(),
        Faces::from_bytes(&later(faces().to_bytes())).unwrap_err(),
        Beats::from_bytes(&later(beats().to_bytes())).unwrap_err(),
    ];
    for refusal in &refusals {
        assert!(refusal.contains("version 2"), "{refusal}");
    }
    assert!(Transcript::from_bytes(&beats().to_bytes()).is_err());
    assert!(Beats::from_bytes(&faces().to_bytes()).is_err());
    assert!(Faces::from_bytes(&voices().to_bytes()).is_err());
    assert!(VoicePrints::from_bytes(&transcript().to_bytes()).is_err());
    assert!(Transcript::from_bytes(b"not an analysis").is_err());
    // A field that the version does not know is refused too.
    let more = String::from_utf8(beats().to_bytes()).unwrap().replacen(
        "\"downbeats\"",
        "\"bars\":[],\"downbeats\"",
        1,
    );
    assert!(Beats::from_bytes(more.as_bytes()).is_err());
}

#[test]
fn the_motion_in_force_of_a_clip_is_its_own_item_by_item_over_the_projects() {
    let mut project = Project::sample();
    let mut clip = Clip::clone(&project.timelines[0].tracks[0].clips[0]);
    assert_eq!(
        motion::in_force(&project, &clip),
        (MotionEstimation::StandardFaster, MotionRange::Medium)
    );
    project.ai.frame_interpolation = FrameInterpolation {
        motion: MotionEstimation::EnhancedBetter,
        range: MotionRange::Large,
    };
    assert_eq!(
        motion::in_force(&project, &clip),
        (MotionEstimation::EnhancedBetter, MotionRange::Large)
    );
    clip.ai.motion = Some(Motion {
        estimation: Some(MotionEstimation::SpeedWarpFaster),
        range: None,
    });
    assert_eq!(
        motion::in_force(&project, &clip),
        (MotionEstimation::SpeedWarpFaster, MotionRange::Large)
    );
    clip.ai.motion = Some(Motion {
        estimation: None,
        range: Some(MotionRange::Small),
    });
    assert_eq!(
        motion::in_force(&project, &clip),
        (MotionEstimation::EnhancedBetter, MotionRange::Small)
    );
    clip.ai.motion = Some(Motion::default());
    assert_eq!(
        motion::in_force(&project, &clip),
        (MotionEstimation::EnhancedBetter, MotionRange::Large)
    );
}

#[test]
fn speed_warp_draws_only_a_clip_retimed_by_optical_flow() {
    let mut project = Project::sample();
    project.ai.frame_interpolation.motion = MotionEstimation::SpeedWarpBetter;
    let mut clip = Clip::clone(&project.timelines[0].tracks[0].clips[0]);
    for (process, warped) in [
        (RetimeProcess::Nearest, false),
        (RetimeProcess::FrameBlend, false),
        (RetimeProcess::OpticalFlow, true),
    ] {
        clip.retime_process = process;
        assert_eq!(motion::speed_warp(&project, &clip), warped, "{process:?}");
    }
    // Optical Flow of the clip, and an estimation of its own that is not Speed Warp.
    clip.ai.motion = Some(Motion {
        estimation: Some(MotionEstimation::EnhancedBetter),
        range: None,
    });
    assert!(!motion::speed_warp(&project, &clip));
    // And of a project that is not, a clip that asks for Speed Warp itself.
    project.ai.frame_interpolation.motion = MotionEstimation::StandardFaster;
    clip.ai.motion = Some(Motion {
        estimation: Some(MotionEstimation::SpeedWarpFaster),
        range: None,
    });
    assert!(motion::speed_warp(&project, &clip));
}

#[test]
fn speed_warp_and_better_are_told_of_each_motion_estimation() {
    let every = [
        MotionEstimation::StandardFaster,
        MotionEstimation::StandardBetter,
        MotionEstimation::EnhancedFaster,
        MotionEstimation::EnhancedBetter,
        MotionEstimation::SpeedWarpFaster,
        MotionEstimation::SpeedWarpBetter,
    ];
    let told = every.map(|estimation| (estimation.is_speed_warp(), estimation.is_better()));
    assert_eq!(
        told,
        [
            (false, false),
            (false, true),
            (false, false),
            (false, true),
            (true, false),
            (true, true)
        ]
    );
}
