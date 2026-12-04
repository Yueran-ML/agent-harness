//! The tests of the AI Audio Assistant's changes and measures, and of the AI Music Editor's plans
//! laid on a timeline. The search of the plans is tested in `columbina_ai::sound::music`.
//!
//! Bounds of these tests, the guessed ones marked (every other number is counted exactly):
//!
//! | bound | value | guessed |
//! |---|---|---|
//! | the power from 5 to 10 kHz of a tone of 200 Hz, of its whole | below −40 dB | yes |
//! | the power from 5 to 10 kHz of white noise, of its whole | from −10 to −4 dB | yes |
//! | the K-weighted power of a tone of 1 kHz, of its power | within 1 dB | yes |

#![allow(
    clippy::cast_possible_truncation,
    reason = "the samples of the sounds made for the tests, made f32 from f64"
)]

use std::collections::BTreeMap;

use columbina_ai::sound::music::{Jump, Plan};
use columbina_model::audio::sound_ai::TrackCategory;
use columbina_model::sound_class::{SoundCategory, SoundClass};
use columbina_model::{
    Clip, Effect, Project, Shared, SourceRef, Speed, Time, Track, TrackKind, TransitionKind,
};
use serde_json::{json, Value};

use super::assistant::{self, Block, Ear, Gains, Heard, Taken};
use super::music_edit::{self, Found, Piece};
use super::{asked, simulated, Asked};

/// The scale of the times of the sample's media.
const SCALE: u32 = 15_360;

/// Whether `value` is `wanted`, to the rounding of a few operations.
fn near(value: f64, wanted: f64) -> bool {
    (value - wanted).abs() < 1e-9
}

/// A class of sound of `category`, as `YAMNet` tells it.
fn class(category: &str) -> SoundClass {
    serde_json::from_value(json!({"category": category, "model": "yamnet/1"})).unwrap()
}

/// The sample project, its talk (`m1`) classed as dialogue, with a song (`m2`, sound alone, classed
/// as music) beside it; and on its timeline, beside the talk's track `A1`, the song's track `A2`, a
/// track of the talk set by hand to effects (`A3`) and an empty one (`A4`).
fn project() -> Project {
    let mut project = Project::sample();
    project.next_id = 10;
    let mut song = (*project.media[0]).clone();
    song.id = "m2".to_owned();
    song.name = "song.wav".to_owned();
    song.facts.video = None;
    song.ai.sound = Some(class("music"));
    project.media.push(Shared::new(song));
    Shared::make_mut(&mut project.media[0]).ai.sound = Some(class("dialogue"));
    let start = Time {
        ticks: 0,
        scale: SCALE,
    };
    let music = Track::new("A2", TrackKind::Audio)
        .with_clips(vec![Clip::of_media("c3", "m2", start, 0, 100)]);
    let mut effects = Track::new("A3", TrackKind::Audio)
        .with_clips(vec![Clip::of_media("c4", "m1", start, 0, 50)]);
    effects.category = Some(TrackCategory::Effects);
    let empty = Track::new("A4", TrackKind::Audio);
    let timeline = Shared::make_mut(&mut project.timelines[0]);
    for track in [music, effects, empty] {
        timeline.tracks.push(Shared::new(track));
    }
    project
}

/// The track `id` of the first timeline of `project`.
fn track_of<'a>(project: &'a Project, id: &str) -> &'a Track {
    project.timelines[0]
        .tracks
        .iter()
        .find(|track| track.id == id)
        .map(|track| &**track)
        .unwrap()
}

#[test]
fn the_assistant_keeps_a_category_set_by_hand_over_the_classes_and_mixes_each_track_by_its_own() {
    let project = project();
    let timeline = &project.timelines[0];
    let classes = assistant::classes_of(&project, None);
    assert_eq!(classes.get("m1"), Some(&SoundCategory::Dialogue));
    assert_eq!(classes.get("m2"), Some(&SoundCategory::Music));
    let taken = assistant::categories(timeline, &classes);
    let one = |track: &str, category, set| Taken {
        track: track.to_owned(),
        category,
        set,
    };
    // A3 is of the talk, dialogue by its class, and stays effects as it was set; A4 has nothing.
    assert_eq!(
        taken,
        [
            one("A1", TrackCategory::Dialogue, false),
            one("A2", TrackCategory::Music, false),
            one("A3", TrackCategory::Effects, true),
        ]
    );
    let heard = BTreeMap::from([(
        "A1".to_owned(),
        Heard {
            noise_db: Some(9.0),
            sibilance_db: Some(-8.0),
        },
    )]);
    let planned = assistant::planned(timeline, &taken, &heard);
    assert_eq!(
        planned.changes,
        [
            json!({"op": "set_track_ai", "timeline": "t1", "track": "A1", "category": "dialogue"}),
            json!({"op": "set_track", "timeline": "t1", "id": "A1", "color": "#5aa0e0ff"}),
            json!({"op": "set_track_audio", "timeline": "t1", "track": "A1", "patch": {"strip": {
                "sound_ai": {"dialogue_leveler": {"on": true}, "voice_isolation": {"on": true}},
            }}}),
            json!({"op": "add_insert", "timeline": "t1", "of": {"track": "A1"},
                "insert": {"id": "", "on": true, "effect": {"kind": "de_esser"}}}),
            json!({"op": "set_track_ai", "timeline": "t1", "track": "A2", "category": "music"}),
            json!({"op": "set_track", "timeline": "t1", "id": "A2", "color": "#66ad74ff"}),
            json!({"op": "set_track_audio", "timeline": "t1", "track": "A2", "patch": {"strip": {
                "track_fx": {"on": true, "sources": [{"track": "A1"}]},
            }}}),
            json!({"op": "set_track", "timeline": "t1", "id": "A3", "color": "#dc8a54ff"}),
        ]
    );
    assert_eq!(planned.told.len(), 3);
    assert_eq!(planned.told[2]["set"], json!(true));
    // As the transaction makes them.
    let mixed = simulated(&project, &planned.changes).unwrap();
    assert_eq!(
        track_of(&mixed, "A1").category,
        Some(TrackCategory::Dialogue)
    );
    assert_eq!(
        track_of(&mixed, "A3").category,
        Some(TrackCategory::Effects)
    );
    let strip = &track_of(&mixed, "A1").audio.strip;
    let sound = strip.sound_ai.as_ref().unwrap();
    assert!(sound.dialogue_leveler.is_some_and(|leveler| leveler.on));
    assert!(sound.voice_isolation.is_some_and(|isolation| isolation.on));
    assert!(matches!(
        strip.inserts.last().map(|insert| &insert.effect),
        Some(Effect::DeEsser(_))
    ));
    let ducker = track_of(&mixed, "A2")
        .audio
        .strip
        .track_fx
        .as_ref()
        .unwrap();
    assert!(ducker.on);
    assert_eq!(ducker.sources, [SourceRef::Track("A1".to_owned())]);
    // Run again on what it made, it keeps every category and changes nothing.
    let mixed_timeline = &mixed.timelines[0];
    let again = assistant::categories(mixed_timeline, &assistant::classes_of(&mixed, None));
    assert!(again.iter().all(|one| one.set));
    let planned = assistant::planned(mixed_timeline, &again, &heard);
    assert_eq!(planned.changes, [] as [Value; 0]);
}

#[test]
fn a_track_whose_clips_tell_no_class_is_other_and_a_quiet_one_is_not_isolated() {
    let mut project = project();
    for media in &mut project.media {
        Shared::make_mut(media).ai.sound = Some(class("silence"));
    }
    let timeline = &project.timelines[0];
    let taken = assistant::categories(timeline, &assistant::classes_of(&project, None));
    assert_eq!(taken[0].category, TrackCategory::Other);
    assert_eq!(taken[1].category, TrackCategory::Other);
    // Media whose class is missing is classified by the job, of the tracks taken by classes only.
    let mut bare = project.clone();
    for media in &mut bare.media {
        Shared::make_mut(media).ai.sound = None;
    }
    assert_eq!(
        assistant::unclassified(&bare, &bare.timelines[0]),
        ["m1", "m2"]
    );
    // A track of dialogue whose speech is far above its floor gets its Leveler alone.
    let dialogue = [Taken {
        track: "A1".to_owned(),
        category: TrackCategory::Dialogue,
        set: true,
    }];
    let heard = BTreeMap::from([(
        "A1".to_owned(),
        Heard {
            noise_db: Some(30.0),
            sibilance_db: Some(-25.0),
        },
    )]);
    let planned = assistant::planned(timeline, &dialogue, &heard);
    assert_eq!(
        planned.changes,
        [
            json!({"op": "set_track", "timeline": "t1", "id": "A1", "color": "#5aa0e0ff"}),
            json!({"op": "set_track_audio", "timeline": "t1", "track": "A1", "patch": {"strip": {
                "sound_ai": {"dialogue_leveler": {"on": true}},
            }}}),
        ]
    );
}

#[test]
fn the_noise_and_the_sibilance_of_dialogue_are_told_of_its_blocks() {
    let speech = Block {
        weighted: 1e-2,
        whole: 1.0,
        high: 0.1,
    };
    let pause = Block {
        weighted: 1e-4,
        whole: 1e-4,
        high: 0.0,
    };
    let blocks = vec![
        (speech, Some(true)),
        (pause, Some(false)),
        (speech, Some(true)),
        (pause, Some(false)),
        (pause, None),
    ];
    let heard = assistant::judged(&blocks);
    assert!(heard.noise_db.is_some_and(|db| near(db, 20.0)), "{heard:?}");
    assert!(
        heard.sibilance_db.is_some_and(|db| near(db, -10.0)),
        "{heard:?}"
    );
    assert!(!heard.noisy() && heard.sibilant());
    // A floor only 10 dB below the speech is noise to isolate.
    let noisy = Block {
        weighted: 1e-3,
        ..pause
    };
    let heard = assistant::judged(&[(speech, Some(true)), (noisy, Some(false))]);
    assert!(heard.noise_db.is_some_and(|db| near(db, 10.0)) && heard.noisy());
    // Told no speech, the louder half of the blocks is the speech and the tenth percentile the
    // floor.
    let mut untold = vec![(speech, None); 5];
    untold.extend(vec![(pause, None); 5]);
    let heard = assistant::judged(&untold);
    assert!(heard.noise_db.is_some_and(|db| near(db, 20.0)), "{heard:?}");
    // Nothing heard, nothing told; a floor of digital silence tells no noise.
    assert_eq!(assistant::judged(&[]), Heard::default());
    let silent = Block {
        weighted: 0.0,
        whole: 0.0,
        high: 0.0,
    };
    let heard = assistant::judged(&[(speech, Some(true)), (silent, Some(false))]);
    assert_eq!(heard.noise_db, None);
}

/// A second of a tone of `hz` at half of full scale, at 48 kHz.
fn tone(hz: f64) -> Vec<f32> {
    (0..48_000_u32)
        .map(|at| {
            let time = f64::from(at) / 48_000.0;
            (0.5 * (std::f64::consts::TAU * hz * time).sin()) as f32
        })
        .collect()
}

#[test]
fn the_ear_hears_the_band_of_sibilance_in_noise_and_not_in_a_low_tone() {
    let decibels = |block: Block| 10.0 * (block.high / block.whole).log10();
    let low = Ear::new(48_000).block(&tone(200.0));
    assert!(decibels(low) < -40.0, "{}", decibels(low));
    let mut seed: u32 = 1;
    let noise: Vec<f32> = (0..48_000)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (f64::from(seed) / f64::from(u32::MAX) - 0.5) as f32
        })
        .collect();
    let hiss = Ear::new(48_000).block(&noise);
    assert!(
        (-10.0..=-4.0).contains(&decibels(hiss)),
        "{}",
        decibels(hiss)
    );
    // The K filter gives a tone of 1 kHz about its own power (+0.69 dB, which BS.1770's offset
    // takes back).
    let middle = Ear::new(48_000).block(&tone(1000.0));
    let weighted = 10.0 * (middle.weighted / middle.whole).log10();
    assert!(weighted.abs() < 1.0, "{weighted}");
    assert_eq!(Ear::new(48_000).block(&[]), Block::default());
}

#[test]
fn the_main_bus_is_cut_by_its_fader_and_raised_by_the_input_of_a_limiter_whose_ceiling_holds() {
    let cut = assistant::gains(-20.0, -23.0).unwrap();
    assert!(near(cut.fader_db, -3.0) && near(cut.input_db, 0.0));
    let boost = assistant::gains(-30.0, -23.0).unwrap();
    assert!(near(boost.fader_db, 0.0) && near(boost.input_db, 7.0));
    let most = assistant::gains(-50.0, -14.0).unwrap();
    assert!(near(most.input_db, assistant::MOST_INPUT_DB));
    assert_eq!(assistant::gains(f64::NEG_INFINITY, -23.0), None);
    // Measured again with its boost, what the Limiter took away is added to it.
    assert!(near(assistant::refined(boost, -23.5, -23.0).input_db, 7.5));
    assert_eq!(assistant::refined(cut, -24.0, -23.0), cut);
    // The bus monitored, with no Limiter yet: one is added, and its fader set.
    let project = project();
    let timeline = &project.timelines[0];
    let bus = assistant::main_bus(timeline).unwrap();
    assert_eq!(bus.id, "B1");
    let raised = assistant::bus_changes(
        timeline,
        bus,
        Gains {
            fader_db: 0.0,
            input_db: 7.0,
        },
    );
    assert_eq!(raised.len(), 1);
    assert_eq!(raised[0]["op"], "add_insert");
    assert_eq!(raised[0]["insert"]["effect"]["kind"], "limiter");
    assert_eq!(raised[0]["insert"]["effect"]["input_db"], json!(7.0));
    assert_eq!(
        raised[0]["insert"]["effect"]["ceiling_db"],
        json!(assistant::CEILING_DB)
    );
    let lowered = assistant::bus_changes(
        timeline,
        bus,
        Gains {
            fader_db: -3.0,
            input_db: 0.0,
        },
    );
    let mixed = simulated(&project, &lowered).unwrap();
    let strip = &mixed.timelines[0].buses[0].strip;
    assert!(near(strip.fader_db, -3.0));
    assert_eq!(strip.inserts.len(), 1);
    let Effect::Limiter(limiter) = &strip.inserts[0].effect else {
        panic!("{:?}", strip.inserts)
    };
    assert!(near(limiter.ceiling_db, assistant::CEILING_DB) && near(limiter.input_db, 0.0));
    // Run again, the Limiter that it has is set, its id kept.
    let again = assistant::bus_changes(
        &mixed.timelines[0],
        &mixed.timelines[0].buses[0],
        Gains {
            fader_db: -3.0,
            input_db: 2.0,
        },
    );
    assert_eq!(again.len(), 1);
    assert_eq!(again[0]["op"], "set_insert");
    assert_eq!(again[0]["slot"], json!(0));
    assert_eq!(again[0]["insert"]["id"], strip.inserts[0].id.as_str());
    assert!(simulated(&mixed, &again).is_ok());
}

/// A plan of `pieces` (seconds of the media), keeping the ending where `ending`.
fn plan(pieces: &[[f64; 2]], ending: bool) -> Plan {
    let jumps = pieces
        .windows(2)
        .map(|_| Jump {
            from: 0,
            to: 0,
            likeness: 1.0,
        })
        .collect();
    Plan {
        pieces: pieces.to_vec(),
        jumps,
        length: pieces.iter().map(|[from, to]| to - from).sum(),
        ending,
    }
}

#[test]
fn a_plan_is_laid_as_the_clip_cut_to_its_first_piece_and_copies_joined_by_crossfades() {
    let project = project();
    let found = Found::of(&project, "t1", "c2").unwrap();
    let rate = found.timeline.rate;
    // Two seconds of the clip, then from its first second to its end (4 s at 25 frames a second).
    let played = plan(&[[0.0, 2.0], [1.0, 4.0]], true);
    let pieces = music_edit::laid(found.clip, rate, found.source_in, &played);
    let at = |ticks: i64| Time {
        ticks,
        scale: SCALE,
    };
    assert_eq!(
        pieces,
        [
            Piece {
                start: 0,
                length: 50,
                source_in: at(0),
            },
            Piece {
                start: 50,
                length: 75,
                source_in: at(15_360),
            },
        ]
    );
    let changes = music_edit::changes_of("t1", "A1", found.clip, &pieces, rate);
    assert_eq!(changes.len(), 3);
    assert_eq!(
        changes[0],
        json!({"op": "trim_clip", "timeline": "t1", "id": "c2", "start": 0, "length": 50})
    );
    assert_eq!(changes[1]["op"], "insert_clip");
    assert_eq!(changes[1]["clip"]["id"], "$music1");
    assert_eq!(
        changes[1]["clip"]["source"]["in"],
        json!({"ticks": 15_360, "scale": SCALE})
    );
    assert_eq!(
        changes[2]["transition"],
        json!({"id": "", "kind": "crossfade", "left": "c2", "right": "$music1", "length": 1,
            "align": "end"})
    );
    // As the transaction makes them: the clip and its copy one after the other, the music played
    // to the clip's own end, and one crossfade between them.
    let edited = simulated(&project, &changes).unwrap();
    let track = track_of(&edited, "A1");
    let laid: Vec<(i64, i64, Option<i64>)> = track
        .clips
        .iter()
        .map(|clip| {
            (
                clip.start,
                clip.length,
                clip.source_in().map(|time| time.ticks),
            )
        })
        .collect();
    assert_eq!(laid, [(0, 50, Some(0)), (50, 75, Some(15_360))]);
    let end = laid[1].2.unwrap_or(0) + rate.ticks_of(75, SCALE);
    assert_eq!(end, rate.ticks_of(100, SCALE));
    assert_eq!(track.transitions.len(), 1);
    assert_eq!(track.transitions[0].kind, TransitionKind::Crossfade);
    assert_eq!(track.transitions[0].left, "c2");
    assert_eq!(track.transitions[0].right, track.clips[1].id);
}

#[test]
fn a_plan_that_cuts_the_ending_trims_the_clip_and_one_of_the_clip_as_it_is_changes_nothing() {
    let project = project();
    let found = Found::of(&project, "t1", "c2").unwrap();
    let rate = found.timeline.rate;
    let cut = plan(&[[0.0, 3.0]], false);
    let pieces = music_edit::laid(found.clip, rate, found.source_in, &cut);
    let changes = music_edit::changes_of("t1", "A1", found.clip, &pieces, rate);
    assert_eq!(
        changes,
        [json!({"op": "trim_clip", "timeline": "t1", "id": "c2", "start": 0, "length": 75})]
    );
    let same = plan(&[[0.0, 4.0]], true);
    let pieces = music_edit::laid(found.clip, rate, found.source_in, &same);
    assert_eq!(
        music_edit::changes_of("t1", "A1", found.clip, &pieces, rate),
        [] as [Value; 0]
    );
}

#[test]
fn a_plan_longer_than_the_room_after_the_clip_on_its_track_is_refused_on_the_snapshot() {
    let mut project = project();
    let start = Time {
        ticks: 0,
        scale: SCALE,
    };
    let timeline = Shared::make_mut(&mut project.timelines[0]);
    let talk = Shared::make_mut(&mut timeline.tracks[1]);
    talk.clips
        .push(Shared::new(Clip::of_media("c5", "m1", start, 110, 20)));
    let found = Found::of(&project, "t1", "c2").unwrap();
    let rate = found.timeline.rate;
    let longer = plan(&[[0.0, 2.0], [1.0, 4.0]], true);
    let pieces = music_edit::laid(found.clip, rate, found.source_in, &longer);
    let changes = music_edit::changes_of("t1", "A1", found.clip, &pieces, rate);
    assert!(simulated(&project, &changes).is_err());
}

#[test]
fn a_crossfade_lasts_the_frames_nearest_to_twenty_milliseconds_and_one_at_least() {
    let rate = |num, den| columbina_model::Rate { num, den };
    assert_eq!(music_edit::crossfade(rate(25, 1)), 1);
    assert_eq!(music_edit::crossfade(rate(24_000, 1001)), 1);
    assert_eq!(music_edit::crossfade(rate(120, 1)), 2);
    assert_eq!(music_edit::crossfade(rate(240, 1)), 5);
}

#[test]
fn only_a_clip_of_sound_cut_from_media_and_played_as_it_is_is_cut_to_a_length() {
    let project = project();
    assert!(Found::of(&project, "t1", "c2").is_ok());
    let reason = |project: &Project, timeline: &str, clip: &str| {
        Found::of(project, timeline, clip)
            .err()
            .map(|failure| failure.reason)
    };
    // A clip of picture, a timeline or a clip that is not there.
    assert_eq!(reason(&project, "t1", "c1"), Some("job_fields"));
    assert_eq!(reason(&project, "t9", "c2"), Some("job_fields"));
    assert_eq!(reason(&project, "t1", "c9"), Some("job_fields"));
    // A clip at twice its media's speed.
    let mut fast = project.clone();
    let timeline = Shared::make_mut(&mut fast.timelines[0]);
    let talk = Shared::make_mut(&mut timeline.tracks[1]);
    Shared::make_mut(&mut talk.clips[0]).speed = Speed { num: 2, den: 1 };
    assert_eq!(reason(&fast, "t1", "c2"), Some("job_fields"));
}

#[test]
fn the_params_of_the_jobs_are_read_by_their_kind_and_others_refused() {
    let edit = asked(&json!({"kind": "music_edit", "timeline": "t1", "clip": "c2", "length": 50}));
    assert!(matches!(edit, Ok(Asked::MusicEdit { length: 50, .. })));
    let mix = asked(&json!({"kind": "audio_assistant", "timeline": "t1", "standard": "atsc_a85"}));
    assert!(matches!(
        mix,
        Ok(Asked::AudioAssistant {
            standard: assistant::Standard::AtscA85,
            ..
        })
    ));
    let reason = |params: Value| asked(&params).err().map(|failure| failure.reason);
    assert_eq!(
        reason(json!({"kind": "audio_assistant", "timeline": "t1", "standard": "loud"})),
        Some("job_fields")
    );
    assert_eq!(
        reason(
            json!({"kind": "music_edit", "timeline": "t1", "clip": "c2", "length": 50,
            "fast": true})
        ),
        Some("job_fields")
    );
    assert_eq!(
        reason(json!({"kind": "beats", "media": "m1"})),
        Some("job_fields")
    );
    let targets = [
        assistant::Standard::EbuR128,
        assistant::Standard::AtscA85,
        assistant::Standard::Streaming,
    ]
    .map(assistant::Standard::target);
    assert!(near(targets[0], -23.0) && near(targets[1], -24.0) && near(targets[2], -14.0));
}

#[test]
fn the_assistant_runs_on_the_card_where_a_model_of_stems_does_and_music_edit_never() {
    use columbina_infer::Device;

    use crate::video_ai::jobs::Lane;

    let assistant = json!({"kind": "audio_assistant", "timeline": "t1"});
    let music = json!({"kind": "music_edit", "timeline": "t1", "clip": "c1", "length": 10});
    // On the processor, all of them.
    let cpu = |_: &str| Device::Cpu;
    assert_eq!(super::lane_by(&assistant, cpu), Lane::Cpu);
    assert_eq!(super::lane_by(&music, cpu), Lane::Cpu);
    // Each of the models that decides where a job of stems runs, alone on the card: the
    // assistant, which makes those stems on its own lane, takes the card's lane.
    for on_card in ["uvr_mdx_voc_ft", "deepfilternet3", "spleeter_4stems"] {
        let device = |model: &str| {
            if model == on_card {
                Device::Gpu
            } else {
                Device::Cpu
            }
        };
        assert_eq!(super::lane_by(&assistant, device), Lane::Gpu, "{on_card}");
        assert_eq!(super::lane_by(&music, device), Lane::Cpu, "{on_card}");
    }
    // A model that no job of stems is decided by (Silero, of the Leveler) changes nothing.
    let silero = |model: &str| {
        if model == "silero_vad" {
            Device::Gpu
        } else {
            Device::Cpu
        }
    };
    assert_eq!(super::lane_by(&assistant, silero), Lane::Cpu);
}
