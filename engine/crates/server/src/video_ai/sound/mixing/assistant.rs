//! The AI Audio Assistant (video spec §15.6, the research §3.20; Reference Manual 20, p. 3889):
//! `audio_assistant {timeline, standard}` organises, colours and mixes the tracks of sound of a
//! timeline, and brings its main bus to a delivery standard, in one transaction.
//!
//! - **Categories.** Each track of sound that is on and has clips is taken for what its Track
//!   Category says where it is set (by hand, from the track header's menu, p. 3890: "If a track is
//!   in the wrong category, … choose the correct category … and then rerun"), else for the
//!   category of most of the length of its clips by the class of their media's sound (dialogue,
//!   music, effect; silence and what is not told count for none), else for other. The classes that
//!   its clips' media lack are found in the job by `classify_sound` (`YAMNet`; a job of classes
//!   missing fails as `model` where it is not installed) and committed with the rest. A track
//!   taken by its classes is given that category (`set_track_ai {category}`), so that a rerun
//!   keeps it; every track taken, the colour of its category from the palette of the tracks of the
//!   timeline (dialogue blue, music green, effects orange, other purple: `set_track {color}`).
//! - **Dialogue.** A track of dialogue is given its Dialogue Leveler, on (`set_track_audio`, the
//!   strip's `sound_ai`: an item already there keeps its settings), and Voice Isolation where its
//!   noise is high: its speech less than [`NOISY_DB`] above the floor of what is not speech. What
//!   is speech is told by the VAD series of the media (Silero, by `vad_of`; of media whose series
//!   cannot be made, the louder half of the blocks is taken for speech and the tenth percentile
//!   for the floor); the speech's level is the mean of its K-weighted power (as BS.1770 weights
//!   it), the floor the median of what is not speech. A De-Esser is added at the end of its inserts
//!   (`add_insert`) where its sibilance is high, the power of its speech from 5 to 10 kHz above
//!   [`SIBILANT_DB`] of the whole, and the strip has none and room for one. The clips' sound is
//!   read from their media at 48 kHz, mono, block by block of the VAD (32 ms).
//! - **Music.** A track of music is given its Ducker, on, the tracks of dialogue its sources (an
//!   existing one keeps its settings; none where there is no dialogue).
//! - **The main bus** (the bus monitored, else the first): its Limiter at a ceiling of
//!   [`CEILING_DB`] (the one it has, set on, or one added at the end of its inserts), and the gain
//!   that brings the timeline's integrated loudness to the standard's, as the analysis of the
//!   session's sound measures it (`crate::session::bus_loudness`, the stems of the sound by models
//!   heard through the hooks) on the project with every change above made and the bus's fader at
//!   0 dB. A cut is the bus's fader; a boost is the Limiter's input gain (at most
//!   [`MOST_INPUT_DB`]), before the Limiter, which comes before the fader in the strip, so that the
//!   ceiling holds, measured once more with it to make up for what the Limiter takes away. A bus
//!   that is silent is left as it is.
//!
//! Before measuring, the assistant makes every envelope and stem needed by the proposed mix,
//! against that same snapshot. It runs these dependencies inline: waiting on another job while
//! holding its own lane would deadlock. So that a model of stems that runs on the card never
//! runs beside a job of the card's lane, the assistant takes the card's lane wherever one does
//! (`mixing::lane`), and what the dependencies tell of their progress is its own. Failure leaves
//! the project unchanged.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "samples, blocks and frames are counted in floats and back, far below where f64 loses \
              one"
)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use clavilux_audio::loudness::KFilter;
use clavilux_infer::Cancel;
use clavilux_model::audio::fx::LimiterFx;
use clavilux_model::audio::routing::MOST_INSERTS;
use clavilux_model::audio::sound_ai::TrackCategory;
use clavilux_model::sound_class::SoundCategory;
use clavilux_model::{
    Bus, Clip, Effect, Id, Insert, Media, Project, Rgba, Source, SourceRef, Time, Timeline, Track,
    TrackKind,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::{
    cancelled, failed, from_fault, model, progress, share_of, simulated, timeline_of, FINDING,
    READING, WRITING,
};
use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::video_ai::edit::bins;
use crate::video_ai::jobs::VideoJobContext;
use crate::video_ai::media_io::Sound;
use crate::video_ai::speech::transcribe;
use crate::video_ai::store::Series;
use crate::video_ai::Hooks;

/// The delivery standards of the Audio Assistant (p. 3889).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Standard {
    /// EBU R128: −23 LUFS.
    EbuR128,
    /// ATSC A/85: −24 LKFS, measured over the whole programme as the meter does.
    AtscA85,
    /// The platforms of streaming: −14 LUFS.
    Streaming,
}

impl Standard {
    /// The integrated loudness that it aims at, in LUFS.
    pub(super) fn target(self) -> f64 {
        match self {
            Standard::EbuR128 => -23.0,
            Standard::AtscA85 => -24.0,
            Standard::Streaming => -14.0,
        }
    }
}

/// The model of the classes of sound.
const YAMNET: &str = "yamnet";

/// The highest true peak that the Limiter of the main bus lets out, in dBTP.
pub(super) const CEILING_DB: f64 = -1.0;

/// The most gain that the Limiter's input gives (its range is −18 to 18 dB).
pub(super) const MOST_INPUT_DB: f64 = 18.0;

/// The lowest fader that a cut sets: −100 dB and below is −∞.
const LEAST_FADER_DB: f64 = -99.0;

/// Voice Isolation where the speech of a track of dialogue is less than this above the floor.
pub(super) const NOISY_DB: f64 = 15.0;

/// A De-Esser where the power of the speech from 5 to 10 kHz is above this of its whole.
pub(super) const SIBILANT_DB: f64 = -12.0;

/// The rate that the dialogue is heard at.
const RATE: u32 = 48_000;

/// A block of the VAD (512 samples at 16 kHz), and its samples at [`RATE`].
const BLOCK_US: i64 = 32_000;
const BLOCK_SAMPLES: usize = 1536;

/// The blocks read at a time (10 s).
const READ_BLOCKS: i64 = 312;

/// The least probability of the VAD, as its series keeps it (× 255), of a block of speech.
const SPEECH: u8 = 128;

/// The edges of the band of sibilance.
const SIBILANCE_LOW_HZ: f64 = 5000.0;
const SIBILANCE_HIGH_HZ: f64 = 10_000.0;

/// How often the measure of the bus looks whether the job was cancelled.
const WATCH: Duration = Duration::from_millis(50);

/// The colours of the categories: those of the palette of the tracks of a timeline (the Fairlight
/// page's sixteen) nearest to blue, green, orange and purple.
pub(super) const DIALOGUE_BLUE: Rgba = Rgba([0x5a, 0xa0, 0xe0, 0xff]);
pub(super) const MUSIC_GREEN: Rgba = Rgba([0x66, 0xad, 0x74, 0xff]);
pub(super) const EFFECTS_ORANGE: Rgba = Rgba([0xdc, 0x8a, 0x54, 0xff]);
pub(super) const OTHER_PURPLE: Rgba = Rgba([0x8f, 0x70, 0xc4, 0xff]);

/// The colour of a category.
pub(super) fn colour_of(category: TrackCategory) -> Rgba {
    match category {
        TrackCategory::Dialogue => DIALOGUE_BLUE,
        TrackCategory::Music => MUSIC_GREEN,
        TrackCategory::Effects => EFFECTS_ORANGE,
        TrackCategory::Other => OTHER_PURPLE,
    }
}

/// `audio_assistant` of `timeline` to `standard` (see the head of this module).
///
/// # Errors
/// As [`super::run_audio_assistant`].
pub(super) fn run(
    context: &mut VideoJobContext<'_>,
    timeline: &str,
    standard: Standard,
) -> Result<JobOutcome, JobFailure> {
    let project = context.parts.state.blocking_lock().snapshot();
    let (at, read) = timeline_of(&project, timeline)?;
    let missing = unclassified(&project, read);
    let classified = if missing.is_empty() {
        None
    } else if context.parts.ai.ready(YAMNET) {
        let asked = json!({"kind": "classify_sound", "media": missing});
        Some(context.portion(0.0, 0.2, |job| bins::run_classify_sound(job, &asked))?)
    } else {
        return Err(model(YAMNET));
    };
    let classes = classes_of(&project, classified.as_ref().map(|outcome| &outcome.result));
    let taken = categories(read, &classes);
    if !context.parts.ai.ready("silero_vad")
        && taken.iter().any(|t| t.category == TrackCategory::Dialogue)
    {
        // Check only missing envelopes. Existing envelopes remain usable without Silero.
        let dry = planned(read, &taken, &BTreeMap::new());
        let tried = simulated(&project, &dry.changes).map_err(failed)?;
        let mut dependencies = Vec::new();
        super::super::plan::needed(
            &tried,
            &tried.timelines[at],
            (i64::MIN, i64::MAX),
            true,
            &mut dependencies,
        );
        for dependency in dependencies.iter().filter(|job| job["kind"] == "leveler") {
            context.portion(0.2, 0.2, |job| {
                super::super::dialogue::leveler_of(job, dependency, &tried)
            })?;
        }
    }
    let heard = context.portion(0.2, 0.45, |job| listened(job, &project, read, &taken))?;
    let planned = planned(read, &taken, &heard);
    let target = standard.target();
    let mastered = match main_bus(read) {
        Some(bus) if !taken.is_empty() => {
            let mastering = Mastering {
                project: &project,
                at,
                timeline: read,
                bus,
                tracks: &planned.changes,
                hooks: Hooks::default(),
            };
            mastering.hooks.attach(&context.parts);
            mastering.master(context, target)?
        }
        _ => Mastered::default(),
    };
    (context.progress)(progress(WRITING, 1.0));
    let (mut changes, by_classes) = match classified {
        Some(JobOutcome { changes, check, .. }) => (changes, Some(check)),
        None => (Vec::new(), None),
    };
    changes.extend(planned.changes);
    changes.extend(mastered.changes);
    let mut result = json!({
        "standard": standard,
        "target": target,
        "tracks": planned.told,
        "bus": mastered.told,
    });
    if let Some(short) = result["bus"].get("short_by_db").cloned() {
        result["short_by_db"] = short;
    }
    let (id, kept) = (read.id.clone(), read.clone());
    Ok(JobOutcome {
        changes,
        check: Box::new(move |project: &Project| {
            let same = project.timelines.iter().any(|timeline| {
                timeline.id == id
                    && timeline.rate == kept.rate
                    && timeline.sample_rate == kept.sample_rate
                    && timeline.buses == kept.buses
                    && timeline.vcas == kept.vcas
                    && timeline.audio == kept.audio
                    && timeline.track_groups == kept.track_groups
                    && timeline
                        .tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Audio)
                        .eq(kept.tracks.iter().filter(|t| t.kind == TrackKind::Audio))
            });
            same && by_classes.as_ref().is_none_or(|check| check(project))
        }),
        result,
        unrecorded: false,
    })
}

/// Whether the assistant mixes `track`: a track of sound that is on and has clips.
fn mixed(track: &Track) -> bool {
    track.kind == TrackKind::Audio && track.enabled && !track.clips.is_empty()
}

/// The media of the clips of the tracks that the assistant takes by their classes (those that it
/// mixes and whose category is not set) whose sound has no class yet: each once, in the order of
/// the tracks and of their clips.
pub(super) fn unclassified(project: &Project, timeline: &Timeline) -> Vec<Id> {
    let mut missing: Vec<Id> = Vec::new();
    for track in timeline.tracks.iter().filter(|track| mixed(track)) {
        if track.category.is_some() {
            continue;
        }
        for clip in &track.clips {
            let Some(media) = clip.media() else {
                continue;
            };
            let lacks = project
                .media
                .iter()
                .any(|one| one.id == *media && one.facts.audio.is_some() && one.ai.sound.is_none());
            if lacks && !missing.contains(media) {
                missing.push(media.clone());
            }
        }
    }
    missing
}

/// The category of the sound of each media that has a class: of the project's, and of those that
/// the job told (`told`, the result of `classify_sound`, whose `classes` are by media).
pub(super) fn classes_of(project: &Project, told: Option<&Value>) -> BTreeMap<Id, SoundCategory> {
    let mut classes: BTreeMap<Id, SoundCategory> = project
        .media
        .iter()
        .filter_map(|media| {
            let class = media.ai.sound.as_ref()?;
            Some((media.id.clone(), class.category))
        })
        .collect();
    if let Some(Value::Object(told)) = told.and_then(|result| result.get("classes")) {
        for (media, category) in told {
            if let Ok(category) = SoundCategory::deserialize(category) {
                classes.insert(media.clone(), category);
            }
        }
    }
    classes
}

/// What the assistant takes a track of sound for, and whether its Track Category said so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Taken {
    pub(super) track: Id,
    pub(super) category: TrackCategory,
    pub(super) set: bool,
}

/// What the assistant takes each track that it mixes for (see the head of this module), in the
/// order of the tracks.
pub(super) fn categories(timeline: &Timeline, classes: &BTreeMap<Id, SoundCategory>) -> Vec<Taken> {
    timeline
        .tracks
        .iter()
        .filter(|track| mixed(track))
        .map(|track| match track.category {
            Some(category) => Taken {
                track: track.id.clone(),
                category,
                set: true,
            },
            None => Taken {
                track: track.id.clone(),
                category: by_classes(track, classes),
                set: false,
            },
        })
        .collect()
}

/// The category of most of the length of the clips of `track` by the classes of their media:
/// dialogue before music before effects where two are as long; other where none is told.
fn by_classes(track: &Track, classes: &BTreeMap<Id, SoundCategory>) -> TrackCategory {
    const ORDER: [TrackCategory; 3] = [
        TrackCategory::Dialogue,
        TrackCategory::Music,
        TrackCategory::Effects,
    ];
    let mut lengths = [0_i64; 3];
    for clip in &track.clips {
        let slot = match clip.media().and_then(|media| classes.get(media)) {
            Some(SoundCategory::Dialogue) => 0,
            Some(SoundCategory::Music) => 1,
            Some(SoundCategory::Effect) => 2,
            Some(SoundCategory::Silence | SoundCategory::Uncategorized) | None => continue,
        };
        lengths[slot] = lengths[slot].saturating_add(clip.length.max(0));
    }
    let mut best: Option<usize> = None;
    for (slot, length) in lengths.iter().enumerate() {
        if *length > 0 && best.is_none_or(|kept| *length > lengths[kept]) {
            best = Some(slot);
        }
    }
    best.map_or(TrackCategory::Other, |slot| ORDER[slot])
}

/// What the job heard of the dialogue of a track: how far its speech is above the floor of what
/// is not speech, and how much of its speech's power lies from 5 to 10 kHz, each in dB; none
/// where it could not be told.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Heard {
    pub(super) noise_db: Option<f64>,
    pub(super) sibilance_db: Option<f64>,
}

impl Heard {
    /// Whether its noise is high: Voice Isolation.
    pub(super) fn noisy(&self) -> bool {
        self.noise_db.is_some_and(|db| db < NOISY_DB)
    }

    /// Whether its sibilance is high: a De-Esser.
    pub(super) fn sibilant(&self) -> bool {
        self.sibilance_db.is_some_and(|db| db > SIBILANT_DB)
    }
}

/// What the assistant does to the tracks: the changes, and what it tells of each track.
#[derive(Debug, Default)]
pub(super) struct Planned {
    pub(super) changes: Vec<Value>,
    pub(super) told: Vec<Value>,
}

/// The changes of the tracks `taken` of `timeline` (see the head of this module), the dialogue
/// heard as `heard` says (by track; a track not there heard as nothing told).
pub(super) fn planned(
    timeline: &Timeline,
    taken: &[Taken],
    heard: &BTreeMap<Id, Heard>,
) -> Planned {
    let dialogue: Vec<Id> = taken
        .iter()
        .filter(|one| one.category == TrackCategory::Dialogue)
        .map(|one| one.track.clone())
        .collect();
    let mut planned = Planned::default();
    for one in taken {
        let Some(track) = timeline.tracks.iter().find(|track| track.id == one.track) else {
            continue;
        };
        let mut told = json!({"track": track.id, "category": one.category, "set": one.set});
        if !one.set {
            planned.changes.push(json!({
                "op": "set_track_ai",
                "timeline": timeline.id,
                "track": track.id,
                "category": one.category,
            }));
        }
        let colour = colour_of(one.category);
        if track.color != Some(colour) {
            planned.changes.push(json!({
                "op": "set_track",
                "timeline": timeline.id,
                "id": track.id,
                "color": colour,
            }));
        }
        match one.category {
            TrackCategory::Dialogue => {
                let heard = heard.get(&track.id).copied().unwrap_or_default();
                of_dialogue(timeline, track, heard, &mut planned.changes, &mut told);
            }
            TrackCategory::Music => {
                of_music(timeline, track, &dialogue, &mut planned.changes, &mut told);
            }
            TrackCategory::Effects | TrackCategory::Other => {}
        }
        planned.told.push(told);
    }
    planned
}

/// The changes of a track of dialogue that sounds as `heard` says: its Dialogue Leveler, its
/// Voice Isolation where its noise is high, a De-Esser where its sibilance is.
fn of_dialogue(
    timeline: &Timeline,
    track: &Track,
    heard: Heard,
    changes: &mut Vec<Value>,
    told: &mut Value,
) {
    let strip = &track.audio.strip;
    let sound = strip.sound_ai.as_ref();
    let mut items = Map::new();
    let levels = sound
        .and_then(|sound| sound.dialogue_leveler)
        .is_some_and(|leveler| leveler.on);
    if !levels {
        items.insert("dialogue_leveler".to_owned(), json!({"on": true}));
    }
    let isolates = sound
        .and_then(|sound| sound.voice_isolation)
        .is_some_and(|isolation| isolation.on);
    if heard.noisy() && !isolates {
        items.insert("voice_isolation".to_owned(), json!({"on": true}));
    }
    if !items.is_empty() {
        changes.push(json!({
            "op": "set_track_audio",
            "timeline": timeline.id,
            "track": track.id,
            "patch": {"strip": {"sound_ai": items}},
        }));
    }
    let de_essed = strip
        .inserts
        .iter()
        .any(|insert| matches!(insert.effect, Effect::DeEsser(_)));
    if heard.sibilant() && !de_essed && strip.inserts.len() < MOST_INSERTS {
        changes.push(json!({
            "op": "add_insert",
            "timeline": timeline.id,
            "of": {"track": track.id},
            "insert": {"id": "", "on": true, "effect": {"kind": "de_esser"}},
        }));
    }
    told["leveler"] = json!(true);
    told["voice_isolation"] = json!(heard.noisy() || isolates);
    told["de_esser"] = json!(heard.sibilant() || de_essed);
    told["noise_db"] = json!(heard.noise_db);
    told["sibilance_db"] = json!(heard.sibilance_db);
}

/// The changes of a track of music: its Ducker, driven by the tracks of `dialogue`.
fn of_music(
    timeline: &Timeline,
    track: &Track,
    dialogue: &[Id],
    changes: &mut Vec<Value>,
    told: &mut Value,
) {
    let sources: Vec<SourceRef> = dialogue
        .iter()
        .filter(|id| **id != track.id)
        .map(|id| SourceRef::Track(id.clone()))
        .collect();
    if sources.is_empty() {
        return;
    }
    let ducks = track
        .audio
        .strip
        .track_fx
        .as_ref()
        .is_some_and(|ducker| ducker.on && ducker.sources == sources);
    if !ducks {
        changes.push(json!({
            "op": "set_track_audio",
            "timeline": timeline.id,
            "track": track.id,
            "patch": {"strip": {"track_fx": {"on": true, "sources": sources}}},
        }));
    }
    told["ducker"] = json!(dialogue
        .iter()
        .filter(|id| **id != track.id)
        .collect::<Vec<_>>());
}

/// The bus that the sound of `timeline` is heard on: the one monitored, else its first.
pub(super) fn main_bus(timeline: &Timeline) -> Option<&Bus> {
    timeline
        .audio
        .monitor
        .as_ref()
        .and_then(|id| timeline.buses.iter().find(|bus| bus.id == *id))
        .or_else(|| timeline.buses.first())
}

/// The gains of the main bus: its fader, and the input gain of its Limiter, in dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Gains {
    pub(super) fader_db: f64,
    pub(super) input_db: f64,
}

/// The gains that bring a bus measured at `measured` LUFS, with its fader and its Limiter's input
/// at 0 dB, to `target`: a cut by its fader, a boost by its Limiter's input, at most
/// [`MOST_INPUT_DB`]. None for a bus that is silent.
pub(super) fn gains(measured: f64, target: f64) -> Option<Gains> {
    if !measured.is_finite() {
        return None;
    }
    let gain = target - measured;
    Some(if gain <= 0.0 {
        Gains {
            fader_db: gain.max(LEAST_FADER_DB),
            input_db: 0.0,
        }
    } else {
        Gains {
            fader_db: 0.0,
            input_db: gain.min(MOST_INPUT_DB),
        }
    })
}

/// `gains` of a boost, measured at `measured` with them: the boost moved by what the bus still
/// lacks of `target` (what the Limiter took away), within its range.
pub(super) fn refined(gains: Gains, measured: f64, target: f64) -> Gains {
    if !measured.is_finite() || gains.input_db <= 0.0 {
        return gains;
    }
    Gains {
        input_db: (gains.input_db + target - measured).clamp(0.0, MOST_INPUT_DB),
        ..gains
    }
}

/// The changes of the main bus `bus` of `timeline` of `gains`: its Limiter at [`CEILING_DB`] of
/// their input (the first it has, set on with its id kept, or one added at the end of its inserts
/// where there is room for one), and its fader where it moves.
pub(super) fn bus_changes(timeline: &Timeline, bus: &Bus, gains: Gains) -> Vec<Value> {
    let mut changes = Vec::new();
    let limiter = bus
        .strip
        .inserts
        .iter()
        .enumerate()
        .find_map(|(slot, insert)| match &insert.effect {
            Effect::Limiter(settings) => Some((slot, insert, settings)),
            _ => None,
        });
    if let Some((slot, insert, settings)) = limiter {
        let effect = Effect::Limiter(LimiterFx {
            input_db: gains.input_db,
            ceiling_db: CEILING_DB,
            ..settings.clone()
        });
        let insert = Insert {
            id: insert.id.clone(),
            on: true,
            effect,
        };
        changes.push(json!({
            "op": "set_insert",
            "timeline": timeline.id,
            "of": {"bus": bus.id},
            "slot": slot,
            "insert": insert,
        }));
    } else if bus.strip.inserts.len() < MOST_INSERTS {
        let effect = Effect::Limiter(LimiterFx {
            input_db: gains.input_db,
            ceiling_db: CEILING_DB,
            ..LimiterFx::default()
        });
        changes.push(json!({
            "op": "add_insert",
            "timeline": timeline.id,
            "of": {"bus": bus.id},
            "insert": {"id": "", "on": true, "effect": effect},
        }));
    }
    if (bus.strip.fader_db - gains.fader_db).abs() > 1e-9 {
        changes.push(json!({
            "op": "set_bus",
            "timeline": timeline.id,
            "id": bus.id,
            "patch": {"strip": {"fader_db": gains.fader_db}},
        }));
    }
    changes
}

/// What the assistant does to the main bus: its changes, and what it tells of them.
#[derive(Debug, Default)]
struct Mastered {
    changes: Vec<Value>,
    told: Value,
}

/// The measure of the main bus of a timeline with the changes of its tracks.
struct Mastering<'a> {
    project: &'a Project,
    /// The place of the timeline in the project.
    at: usize,
    timeline: &'a Timeline,
    bus: &'a Bus,
    tracks: &'a [Value],
    hooks: Hooks,
}

impl Mastering<'_> {
    /// The changes of the main bus that bring the timeline to `target` (see the head of this
    /// module).
    ///
    /// # Errors
    /// The changes are refused or the sound cannot be measured (`failed`); the job was cancelled.
    fn master(
        &self,
        context: &mut VideoJobContext<'_>,
        target: f64,
    ) -> Result<Mastered, JobFailure> {
        let flat = Gains {
            fader_db: 0.0,
            input_db: 0.0,
        };
        let measured = context.portion(0.45, 0.75, |job| self.loudness(flat, job))?;
        let Some(mut set) = gains(measured, target) else {
            return Ok(Mastered {
                changes: Vec::new(),
                told: json!({"bus": self.bus.id, "measured": null, "target": target}),
            });
        };
        let limiter = self.bus.strip.inserts.len() < MOST_INSERTS
            || self
                .bus
                .strip
                .inserts
                .iter()
                .any(|item| matches!(&item.effect, Effect::Limiter(_)));
        let mut adjusted = measured + set.fader_db;
        if set.input_db > 0.0 && limiter {
            let boosted = context.portion(0.75, 0.89, |job| self.loudness(set, job))?;
            let before = set.input_db;
            set = refined(set, boosted, target);
            adjusted = if (before - set.input_db).abs() > 0.05 {
                context.portion(0.89, 0.99, |job| self.loudness(set, job))?
            } else {
                boosted
            };
        }
        let mut told = json!({
            "bus": self.bus.id, "measured": measured, "target": target,
            "fader_db": set.fader_db, "adjusted": adjusted,
            "short_by_db": (target - adjusted).max(0.0),
        });
        if limiter {
            told["input_db"] = json!(set.input_db);
            told["ceiling_db"] = json!(CEILING_DB);
        } else {
            told["reason"] = json!("no_limiter_slot");
        }
        Ok(Mastered {
            changes: bus_changes(self.timeline, self.bus, set),
            told,
        })
    }

    /// The integrated loudness of the main bus of the project with the tracks' changes and the
    /// bus's of `gains` made, in LUFS (−∞ for silence).
    ///
    /// # Errors
    /// The changes are refused or the sound cannot be measured (`failed`); the job was cancelled.
    fn loudness(&self, gains: Gains, context: &mut VideoJobContext<'_>) -> Result<f64, JobFailure> {
        let mut changes = self.tracks.to_vec();
        changes.extend(bus_changes(self.timeline, self.bus, gains));
        let tried = Arc::new(simulated(self.project, &changes).map_err(failed)?);
        context.portion(0.0, 0.4, |job| ready_mix(job, &tried, self.at))?;
        let cancel = &context.cancel;
        let stop = AtomicBool::new(false);
        let done = AtomicBool::new(false);
        let measured = std::thread::scope(|scope| {
            struct Finish<'a>(&'a AtomicBool);
            impl Drop for Finish<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::Release);
                }
            }
            scope.spawn(|| watch(cancel, &stop, &done));
            let _finish = Finish(&done);
            crate::session::measured_bus(
                &tried,
                self.at,
                &self.bus.id,
                None,
                &self.hooks,
                &stop,
                |share| (context.progress)(progress(READING, 0.4 + 0.6 * share)),
            )
        });
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        measured.map_err(failed)
    }
}

/// Resolve precisely the dependencies that export and playback consume, before reading the
/// proposed bus. Cache warmth changes only the work done, never the sound used for mastering.
fn ready_mix(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    at: usize,
) -> Result<(), JobFailure> {
    use super::super::{dialogue, plan, stems};

    let mut jobs = Vec::new();
    plan::needed(
        project,
        &project.timelines[at],
        (i64::MIN, i64::MAX),
        true,
        &mut jobs,
    );
    for job in jobs {
        if context.cancelled() {
            return Err(cancelled());
        }
        match job.get("kind").and_then(Value::as_str) {
            Some("stems") => {
                stems::of_project(context, &job, project)?;
            }
            Some("leveler") => {
                dialogue::leveler_of(context, &job, project)?;
            }
            _ => return Err(failed("the sound plan named an unknown dependency")),
        }
    }
    Ok(())
}

/// Set `stop` once `cancel` is set, looking every [`WATCH`], until `done`.
fn watch(cancel: &Cancel, stop: &AtomicBool, done: &AtomicBool) {
    while !done.load(Ordering::Acquire) {
        if cancel.is_cancelled() {
            stop.store(true, Ordering::Release);
            return;
        }
        std::thread::sleep(WATCH);
    }
}

/// What the job hears of each track of dialogue of `taken` (see the head of this module).
///
/// # Errors
/// The sound of a clip cannot be read (`failed`); Silero failed (`model`); the job was cancelled.
fn listened(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    timeline: &Timeline,
    taken: &[Taken],
) -> Result<BTreeMap<Id, Heard>, JobFailure> {
    let dialogue: Vec<&Track> = taken
        .iter()
        .filter(|one| one.category == TrackCategory::Dialogue)
        .filter_map(|one| timeline.tracks.iter().find(|track| track.id == one.track))
        .map(|track| &**track)
        .collect();
    let mut voices: BTreeMap<Id, Option<Series>> = BTreeMap::new();
    let mut heard = BTreeMap::new();
    for (at, track) in dialogue.iter().enumerate() {
        (context.progress)(progress(FINDING, share_of(at, dialogue.len(), 0.0)));
        let mut blocks: Vec<(Block, Option<bool>)> = Vec::new();
        for clip in &track.clips {
            let Some((media, range)) = heard_range(project, timeline, clip) else {
                continue;
            };
            if !voices.contains_key(&media.id) {
                let voice = match transcribe::vad_of(context, media) {
                    Ok(series) => Some(series),
                    Err(failure) if matches!(failure.reason, "model" | "no_speech") => None,
                    Err(failure) => return Err(failure),
                };
                voices.insert(media.id.clone(), voice);
            }
            let voice = voices.get(&media.id).and_then(Option::as_ref);
            (context.progress)(progress(READING, share_of(at, dialogue.len(), 0.5)));
            listen(context, media, range, voice, &mut blocks)?;
        }
        heard.insert(track.id.clone(), judged(&blocks));
    }
    Ok(heard)
}

/// The media of `clip` of `timeline` where it is cut from media that has sound, and the
/// microseconds of its media that it plays (at its speed; along its speed points as at its
/// speed, which is then 1).
fn heard_range<'a>(
    project: &'a Project,
    timeline: &Timeline,
    clip: &Clip,
) -> Option<(&'a Media, [i64; 2])> {
    let Source::Media { media, source_in } = &clip.source else {
        return None;
    };
    let media = project
        .media
        .iter()
        .find(|one| one.id == *media)
        .map(|one| &**one)?;
    media.facts.audio.as_ref()?;
    let from = micros(*source_in);
    let rate = f64::from(timeline.rate.den) / f64::from(timeline.rate.num.max(1));
    let speed = f64::from(clip.speed.num) / f64::from(clip.speed.den.max(1));
    let span = (clip.length.max(0) as f64 * rate * speed * 1e6).round() as i64;
    Some((media, [from, from.saturating_add(span)]))
}

/// A time of the model in microseconds, rounded down.
fn micros(time: Time) -> i64 {
    let micros = i128::from(time.ticks) * 1_000_000 / i128::from(time.scale.max(1));
    i64::try_from(micros).unwrap_or(if micros < 0 { i64::MIN } else { i64::MAX })
}

/// The blocks of the VAD of the sound of `media` from `from` to `to` (microseconds of its media
/// time), each heard by an [`Ear`] and told speech or not by `voice` where it holds the block,
/// added to `blocks`.
///
/// # Errors
/// The sound cannot be read (`failed`); the job was cancelled.
fn listen(
    context: &VideoJobContext<'_>,
    media: &Media,
    [from, to]: [i64; 2],
    voice: Option<&Series>,
    blocks: &mut Vec<(Block, Option<bool>)>,
) -> Result<(), JobFailure> {
    if to <= from {
        return Ok(());
    }
    let mut sound = Sound::open(media, RATE, 1).map_err(from_fault)?;
    let mut ear = Ear::new(RATE);
    let last = (to - 1).div_euclid(BLOCK_US) + 1;
    let mut block = from.div_euclid(BLOCK_US);
    while block < last {
        if context.cancelled() {
            return Err(cancelled());
        }
        let end = (block + READ_BLOCKS).min(last);
        let samples = sound
            .read(block * BLOCK_US, end * BLOCK_US)
            .map_err(from_fault)?;
        for (number, piece) in (block..).zip(samples.chunks(BLOCK_SAMPLES)) {
            let speech = voice.and_then(|series| spoken(series, number));
            blocks.push((ear.block(piece), speech));
        }
        block = end;
    }
    Ok(())
}

/// Whether the block `number` of a VAD series is speech; none where the series does not hold it.
fn spoken(series: &Series, number: i64) -> Option<bool> {
    let item = series.get(number).ok().flatten()?;
    item.first().map(|probability| *probability >= SPEECH)
}

/// What a block of sound holds: the mean of its K-weighted power, of its power, and of the power
/// of its band of sibilance.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Block {
    pub(super) weighted: f64,
    pub(super) whole: f64,
    pub(super) high: f64,
}

/// The noise and the sibilance of the dialogue of `blocks`, each told speech or not where the VAD
/// told it (see the head of this module).
pub(super) fn judged(blocks: &[(Block, Option<bool>)]) -> Heard {
    let told = blocks.iter().any(|(_, speech)| speech.is_some());
    let (speech, floor): (Vec<&Block>, Option<f64>) = if told {
        let speech: Vec<&Block> = blocks
            .iter()
            .filter(|(_, said)| *said == Some(true))
            .map(|(block, _)| block)
            .collect();
        let mut rest: Vec<f64> = blocks
            .iter()
            .filter(|(_, said)| *said != Some(true))
            .map(|(block, _)| block.weighted)
            .collect();
        rest.sort_by(f64::total_cmp);
        let floor = rest.get(rest.len() / 2).copied();
        (speech, floor)
    } else {
        let mut sorted: Vec<&Block> = blocks.iter().map(|(block, _)| block).collect();
        sorted.sort_by(|one, other| one.weighted.total_cmp(&other.weighted));
        let floor = sorted.get(sorted.len() / 10).map(|block| block.weighted);
        let speech = sorted.split_off(sorted.len() / 2);
        (speech, floor)
    };
    if speech.is_empty() {
        return Heard::default();
    }
    let level = speech.iter().map(|block| block.weighted).sum::<f64>() / speech.len() as f64;
    let whole: f64 = speech.iter().map(|block| block.whole).sum();
    let high: f64 = speech.iter().map(|block| block.high).sum();
    Heard {
        noise_db: floor.and_then(|floor| decibels(level / floor)),
        sibilance_db: decibels(high / whole),
    }
}

/// A ratio of powers in dB; none where it is not above nought and finite.
fn decibels(ratio: f64) -> Option<f64> {
    (ratio > 0.0 && ratio.is_finite()).then(|| 10.0 * ratio.log10())
}

/// The filters that the dialogue is heard through: the K filter of loudness (its shelf and its
/// high pass, as BS.1770 gives them at any rate), and the band of sibilance (two high passes at
/// 5 kHz and a low pass at 10 kHz, each of the second order), their states carried from one block
/// to the next.
pub(super) struct Ear {
    weighting: [Biquad; 2],
    band: [Biquad; 3],
}

impl Ear {
    /// The filters at `rate`.
    pub(super) fn new(rate: u32) -> Ear {
        let filter = KFilter::new(rate);
        Ear {
            weighting: [Biquad::of(filter.shelf), Biquad::of(filter.high_pass)],
            band: [
                Biquad::pass(rate, SIBILANCE_LOW_HZ, Pass::High),
                Biquad::pass(rate, SIBILANCE_LOW_HZ, Pass::High),
                Biquad::pass(rate, SIBILANCE_HIGH_HZ, Pass::Low),
            ],
        }
    }

    /// What the block `samples` holds, heard on from the block before.
    pub(super) fn block(&mut self, samples: &[f32]) -> Block {
        if samples.is_empty() {
            return Block::default();
        }
        let (mut weighted, mut whole, mut high) = (0.0, 0.0, 0.0);
        for sample in samples {
            let input = f64::from(*sample);
            let shelved = self.weighting[0].push(input);
            let loud = self.weighting[1].push(shelved);
            let filtered = self.band[0].push(input);
            let above = self.band[1].push(filtered);
            let band = self.band[2].push(above);
            weighted += loud * loud;
            whole += input * input;
            high += band * band;
        }
        let count = samples.len() as f64;
        Block {
            weighted: weighted / count,
            whole: whole / count,
            high: high / count,
        }
    }
}

/// Which side of its frequency a filter of [`Biquad::pass`] lets through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    High,
    Low,
}

/// A filter of the second order (direct form I): its numerator, its denominator (of a0 = 1, a1 and
/// a2), and its last two inputs and outputs.
#[derive(Clone, Copy, Debug)]
struct Biquad {
    numerator: [f64; 3],
    denominator: [f64; 2],
    inputs: [f64; 2],
    outputs: [f64; 2],
}

impl Biquad {
    /// The filter of a numerator and a denominator whose first is 1.
    fn of((numerator, denominator): ([f64; 3], [f64; 3])) -> Biquad {
        Biquad {
            numerator,
            denominator: [denominator[1], denominator[2]],
            inputs: [0.0; 2],
            outputs: [0.0; 2],
        }
    }

    /// The high or low pass of the second order at `hz`, of a Q of 1/√2 (the cookbook of
    /// R. Bristow-Johnson).
    fn pass(rate: u32, hz: f64, kind: Pass) -> Biquad {
        let turn = std::f64::consts::TAU * hz / f64::from(rate.max(1));
        let (sine, cosine) = turn.sin_cos();
        let alpha = sine * std::f64::consts::FRAC_1_SQRT_2;
        let first = 1.0 + alpha;
        let (outer, middle) = match kind {
            Pass::High => (f64::midpoint(1.0, cosine), -(1.0 + cosine)),
            Pass::Low => ((1.0 - cosine) / 2.0, 1.0 - cosine),
        };
        Biquad {
            numerator: [outer / first, middle / first, outer / first],
            denominator: [-2.0 * cosine / first, (1.0 - alpha) / first],
            inputs: [0.0; 2],
            outputs: [0.0; 2],
        }
    }

    /// The next output, of `input`.
    fn push(&mut self, input: f64) -> f64 {
        let [b0, b1, b2] = self.numerator;
        let [a1, a2] = self.denominator;
        let output = b0 * input + b1 * self.inputs[0] + b2 * self.inputs[1]
            - a1 * self.outputs[0]
            - a2 * self.outputs[1];
        // What is below any sound is nought, so that a silence costs no denormal numbers.
        let output = if output.abs() < 1e-30 { 0.0 } else { output };
        self.inputs = [input, self.inputs[0]];
        self.outputs = [output, self.outputs[0]];
        output
    }
}
