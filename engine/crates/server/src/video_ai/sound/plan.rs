//! What the mixer reads of a clip whose sound is processed by models (video spec §15.1, D9,
//! D10): its plan. The sound by models in force for a clip on a track is the clip's own of each
//! item over its track's (`sound_ai::in_force`; a track's are its Track FX, p. 3937). Of it, one
//! of Music Remixer, Dialogue Separator and Voice Isolation (in that order of precedence) is
//! made of stems of the clip's media, which the mixer mixes as its settings say
//! (`clavilux_ai::sound::mix`); and the Dialogue Leveler is an envelope of gains after that mix.
//! Both are series of the derived cache (§6.3), whose ids are made here alone, so that the job
//! that makes the stems (`stems.rs`), the mixer that reads them (`play/mix/stems.rs`) and the
//! leveler's job (`dialogue.rs`) meet:
//!
//! - `stems`: the media's sound at [`RATE`] in the channels that the clip's track has, mixed as
//!   the mixer mixes a clip whose channels are not mapped (libav's default layout of that many),
//!   in blocks of [`BLOCK`] samples (10 s) counted in media time; each block holds, per stem in
//!   the process's order, its samples as `f32` interleaved over the channels. Voice Isolation
//!   makes the voice; the Dialogue Separator the dialogue and its dry version; the Music Remixer
//!   the vocals, the drums and the bass, the other being the original less them.
//! - `leveler`: the gain in dB of each 100 ms of the media.
//!
//! A clip whose channels are mapped one by one (`Clip.channels`) has no stems this round: the
//! stems are of the media mixed to its track's channels, not of the channels it picks, and a
//! series key holds the count of its channels alone. Its Dialogue Leveler is in force all the
//! same. Where a clip has nothing in force, it has no plan, and the mixer reads it as it always
//! did.
//!
//! Before an export's sound, [`ensure_for_export`] asks the jobs of what its range needs and
//! waits for them, so that an export never mixes a clip without its stems (§2, Stand-in).

use clavilux_ai::sound::mix::Mix;
use clavilux_infer::Cancel;
use clavilux_model::audio::sound_ai::{self, DialogueLeveler, SoundAi};
use clavilux_model::{resolve, Clip, Media, Project, Timeline, Track, TrackKind};
use serde_json::{json, Value};

use crate::photo::jobs::JobFailure;
use crate::session::Kind;
use crate::video_ai::store::{Encoding, SeriesId};
use crate::video_ai::Hooks;

/// The rate of the stems and of the measure of the leveler: samples a second (§6.3).
pub const RATE: u32 = 48_000;

/// The samples of a channel of a block of the stems: 10 s at [`RATE`] (§6.3).
pub const BLOCK: i64 = 480_000;

/// The blocks of a chunk of a series of stems (§6.3).
pub const STEMS_CHUNK: u32 = 6;

/// The blocks of 100 ms of a chunk of a series of the leveler (§6.3).
pub const LEVELER_CHUNK: u32 = 4096;

/// How the items of both kinds are kept (§6.3).
pub const ENCODING: Encoding = Encoding::Packed;

/// The version of how the stems are made beside their models': a change of how the job cuts,
/// overlaps or mixes the sound to its models raises it, and with it every key of the kind.
const STEMS_VERSION: u32 = 1;

/// The version of how the envelope of the leveler is made: raised by a change of it (V3-12a).
const LEVELER_VERSION: u32 = 1;

/// The version of the models of the stems, as the registry gives each of them (§8.2).
const MODELS_VERSION: &str = "1";

/// At or below this, a level of the Dialogue Separator or of the Music Remixer is off (§3.10:
/// −60 is off).
const OFF_DB: f64 = -60.0;

/// What the stems of a clip are made by (§15.1).
#[derive(Clone, Debug, PartialEq)]
pub enum Process {
    /// Voice Isolation: the voice, by `DeepFilterNet3`, after UVR's `Voc_FT` where `strong`.
    Voice {
        /// `Voc_FT` first.
        strong: bool,
    },
    /// Dialogue Separator: the dialogue and its dry version.
    Separate,
    /// Music Remixer: the vocals, the drums and the bass.
    Remix,
}

impl Process {
    /// Its name, as a job's fields and the key of its series write it.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Process::Voice { .. } => "voice",
            Process::Separate => "separate",
            Process::Remix => "remix",
        }
    }

    /// The process of name `name`; `strong` is of Voice Isolation alone, and none of a name that
    /// is not of one, or of a strong process that is not the voice.
    #[must_use]
    pub fn named(name: &str, strong: bool) -> Option<Process> {
        match (name, strong) {
            ("voice", _) => Some(Process::Voice { strong }),
            ("separate", false) => Some(Process::Separate),
            ("remix", false) => Some(Process::Remix),
            _ => None,
        }
    }

    /// Whether it runs `Voc_FT` first.
    #[must_use]
    pub fn strong(&self) -> bool {
        matches!(self, Process::Voice { strong: true })
    }

    /// How many stems it makes: the stems that a block of its series holds, in their order.
    #[must_use]
    pub fn stems(&self) -> usize {
        match self {
            Process::Voice { .. } => 1,
            Process::Separate => 2,
            Process::Remix => 3,
        }
    }

    /// The models that it runs (§15.2), the one that decides where its job runs first (§7.3).
    #[must_use]
    pub fn models(&self) -> &'static [&'static str] {
        match self {
            Process::Voice { strong: true } => &["uvr_mdx_voc_ft", "deepfilternet3"],
            Process::Voice { strong: false } | Process::Separate => &["deepfilternet3"],
            Process::Remix => &["spleeter_4stems"],
        }
    }
}

/// What the mixer reads for a clip: its stems' series and the mix of them, from the sound by
/// models in force (`sound_ai::in_force` of the clip's and its track's): one of Remixer,
/// Separator, Voice Isolation (in that order of precedence), then the Leveler.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// What makes its stems; none where only its Leveler is in force.
    pub process: Option<Process>,
    /// The series of its stems ([`stems_id`]), where it has a process.
    pub stems: Option<SeriesId>,
    /// The series of the Leveler's envelope ([`leveler_id`]), where it is in force.
    pub leveler: Option<SeriesId>,
    /// How its stems are mixed: [`Mix::None`] where it has no process.
    pub mix: Mix,
}

/// The plan of `clip` on `track` of `timeline` of `project`, of `media`, read in `channels`
/// channels (its track's): none where the track is not of sound, the media has none, or nothing
/// of the sound by models is in force (see the module). `clip` is the clip whose media is read:
/// of the track, or of a timeline that a clip of the track is cut from (`resolve::Outer`), whose
/// sound is mixed through `track`, as the graph mixes it. The project and the timeline decide
/// nothing of a plan today.
#[must_use]
pub fn plan(
    _project: &Project,
    _timeline: &Timeline,
    track: &Track,
    clip: &Clip,
    media: &Media,
    channels: u16,
) -> Option<Plan> {
    if track.kind != TrackKind::Audio || media.facts.audio.is_none() || channels == 0 {
        return None;
    }
    let forced = forced(track, clip);
    let (process, mix) = match processed(&forced) {
        Some((process, mix)) if clip.channels.is_none() => (Some(process), mix),
        _ => (None, Mix::None),
    };
    let stems = process
        .as_ref()
        .map(|process| stems_id(media, process, RATE, channels));
    let leveler = forced
        .dialogue_leveler
        .as_ref()
        .map(|settings| leveler_id(media, settings, RATE));
    if stems.is_none() && leveler.is_none() {
        return None;
    }
    Some(Plan {
        process,
        stems,
        leveler,
        mix,
    })
}

/// The sound by models in force for `clip` on `track`: each item of the clip's own over the
/// track's, none that is off.
fn forced(track: &Track, clip: &Clip) -> SoundAi {
    sound_ai::in_force(clip.ai.sound.as_ref(), track.audio.strip.sound_ai.as_ref())
}

/// The process of the stems and the mix of them that `forced` says: the Music Remixer's where it
/// is in force, else the Dialogue Separator's, else Voice Isolation's; none of none of them.
fn processed(forced: &SoundAi) -> Option<(Process, Mix)> {
    if let Some(remixer) = &forced.music_remixer {
        let level = |gain_db: f64, mute: bool| if mute { 0.0 } else { factor(gain_db) };
        let gains = [
            level(remixer.vocals.gain_db, remixer.vocals.mute),
            level(remixer.drums.gain_db, remixer.drums.mute),
            level(remixer.bass.gain_db, remixer.bass.mute),
            level(remixer.other.gain_db, remixer.other.mute),
        ];
        return Some((Process::Remix, Mix::Remixer { gains }));
    }
    if let Some(separator) = &forced.dialogue_separator {
        let mix = Mix::Separator {
            voice: factor(separator.voice_db),
            background: factor(separator.background_db),
            ambience: factor(separator.ambience_db),
        };
        return Some((Process::Separate, mix));
    }
    forced.voice_isolation.as_ref().map(|voice| {
        let process = Process::Voice {
            strong: voice.strong,
        };
        (
            process,
            Mix::Isolation {
                amount: share(voice.amount),
            },
        )
    })
}

/// The factor of a level in dB of the Separator or the Remixer: 0 at [`OFF_DB`] and below, and
/// of one that is not a number.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the gains of the mix are f32"
)]
fn factor(db: f64) -> f32 {
    if db.is_finite() && db > OFF_DB {
        10.0_f64.powf(db / 20.0) as f32
    } else {
        0.0
    }
}

/// The share of Voice Isolation's amount, 0 to 100: 0 to 1.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the amount of the mix is f32"
)]
fn share(amount: f64) -> f32 {
    if amount.is_finite() {
        (amount / 100.0).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

/// The one maker of the ids of the `stems` and `leveler` series (§6.3): the stems job, the mixer
/// and the leveler job (V3-12a) all take them from here. The settings of the stems are their
/// process, whether it is strong, their rate and their channels, with the models that make them
/// and their versions; not the device that made them, which a reader of them cannot know (the
/// mixer has no runtime), and which no one could tell apart in what is heard: sound is never
/// kept in the render cache.
#[must_use]
pub fn stems_id(media: &Media, process: &Process, rate: u32, channels: u16) -> SeriesId {
    SeriesId::new(
        "stems",
        &media.identity.digest,
        json!({
            "process": process.name(),
            "strong": process.strong(),
            "rate": rate,
            "channels": channels,
            "models": process.models(),
            "models_version": MODELS_VERSION,
            "version": STEMS_VERSION,
        }),
    )
}

/// The id of the series of the envelope of the Dialogue Leveler of `media` with `settings`,
/// measured at `rate` (§6.3; [`stems_id`]).
#[must_use]
pub fn leveler_id(media: &Media, settings: &DialogueLeveler, rate: u32) -> SeriesId {
    SeriesId::new(
        "leveler",
        &media.identity.digest,
        json!({
            "settings": settings,
            "rate": rate,
            "version": LEVELER_VERSION,
        }),
    )
}

/// The fields of the `stems` job that makes the stems of `process` of media `media` in
/// `channels` channels (§7.2).
#[must_use]
pub(crate) fn stems_job(media: &str, process: &Process, channels: u16) -> Value {
    json!({
        "kind": "stems",
        "media": media,
        "process": process.name(),
        "strong": process.strong(),
        "rate": RATE,
        "layout": channels,
    })
}

/// The fields of the `leveler` job that makes the envelope of `settings` of media `media`
/// (§7.2, §15.4).
#[must_use]
pub(crate) fn leveler_job(media: &str, settings: &DialogueLeveler) -> Value {
    json!({
        "kind": "leveler",
        "media": media,
        "settings": settings,
        "rate": RATE,
    })
}

/// Whether anything of the project sets sound by models: a track's strip or a clip. What fills
/// asks nothing of a project that sets none, without looking at its clips' sound.
#[must_use]
pub(crate) fn any_set(project: &Project) -> bool {
    project
        .timelines
        .iter()
        .flat_map(|timeline| &timeline.tracks)
        .any(|track| {
            track.audio.strip.sound_ai.is_some()
                || track.clips.iter().any(|clip| clip.ai.sound.is_some())
        })
}

/// The fields of the jobs that the clips that `timeline` sounds from sample `from` to the one
/// before `to` (at its rate) need made, added to `into` where they are not there yet, in the
/// order of the clips: a `stems` job of each plan with a process, and a `leveler` job of each
/// plan with a Leveler where `leveler` says so. The clips are those that the graph of the
/// timeline mixes (`resolve::sources_between`): of its tracks, and of the timelines that clips of
/// its tracks are cut from, each through the track it sounds on.
pub(crate) fn needed(
    project: &Project,
    timeline: &Timeline,
    (from, to): (i64, i64),
    leveler: bool,
    into: &mut Vec<Value>,
) {
    let mut add = |job: Value| {
        if !into.contains(&job) {
            into.push(job);
        }
    };
    for piece in resolve::sources_between(timeline, project, from, to) {
        let Some(track) = timeline.tracks.iter().find(|track| track.id == piece.track) else {
            continue;
        };
        let Some(clip) = clip_of(project, track, &piece) else {
            continue;
        };
        let Some(media) = project.media.iter().find(|media| media.id == piece.media) else {
            continue;
        };
        let channels = u16::from(track.audio.channels);
        let Some(plan) = plan(project, timeline, track, clip, media, channels) else {
            continue;
        };
        if let Some(process) = &plan.process {
            add(stems_job(&media.id, process, channels));
        }
        if leveler && plan.leveler.is_some() {
            if let Some(settings) = forced(track, clip).dialogue_leveler {
                add(leveler_job(&media.id, &settings));
            }
        }
    }
}

/// The clip of `piece`, which sounds on `track`: of the track, or of the timeline that it is
/// on where it is a clip of another timeline (`resolve::Outer`), by its own id, as the graph
/// finds it.
fn clip_of<'a>(
    project: &'a Project,
    track: &'a Track,
    piece: &resolve::AudioPiece,
) -> Option<&'a Clip> {
    match &piece.outer {
        None => track
            .clips
            .iter()
            .find(|clip| clip.id == piece.clip)
            .map(|clip| &**clip),
        Some(outer) => project
            .timelines
            .iter()
            .find(|other| other.id == outer.timeline)
            .and_then(|other| {
                let mut clips = other.tracks.iter().flat_map(|inner| &inner.clips);
                clips.find(|clip| clip.id == piece.clip)
            })
            .map(|clip| &**clip),
    }
}

/// The sample of `timeline` at the start of its frame `frame`, to the sample below (as an export
/// counts it).
fn sample_at(timeline: &Timeline, frame: i64) -> i64 {
    let rate = &timeline.rate;
    let samples = i128::from(frame) * i128::from(timeline.sample_rate) * i128::from(rate.den);
    i64::try_from(samples / i128::from(rate.num.max(1))).unwrap_or(i64::MAX)
}

/// Before an export's sound: the stems and envelopes that the range needs, asked as `asker` and
/// waited for. `range` is the frames of timeline `timeline` exported, the first and the one after
/// the last (the whole timeline where none). Nothing is asked where the hooks are not attached,
/// nor of a timeline that is not there; an export whose clips need none waits for nothing.
///
/// # Errors
/// A job that failed, as it failed (a model missing: `model`, with the model's id); the export
/// cancelled (`cancelled`).
#[allow(
    dead_code,
    reason = "called by an export before its sound (`render.rs`), which V2-09 writes"
)]
pub fn ensure_for_export(
    hooks: &Hooks,
    project: &Project,
    timeline: &str,
    range: Option<(i64, i64)>,
    asker: Kind,
    cancel: &Cancel,
) -> Result<(), JobFailure> {
    let Some(parts) = hooks.parts() else {
        return Ok(());
    };
    let Some(of) = project.timelines.iter().find(|of| of.id == timeline) else {
        return Ok(());
    };
    if !any_set(project) {
        return Ok(());
    }
    let samples = range.map_or((i64::MIN, i64::MAX), |(from, to)| {
        (sample_at(of, from), sample_at(of, to))
    });
    let mut jobs = Vec::new();
    needed(project, of, samples, true, &mut jobs);
    for mut job in jobs {
        if cancel.is_cancelled() {
            return Err(JobFailure::new("cancelled", "the export was cancelled"));
        }
        if job["kind"] == "stems" {
            job["export_range"] = json!([timeline, samples.0, samples.1]);
        }
        parts.jobs.ask_and_wait(asker, job, cancel)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clavilux_model::audio::sound_ai::{
        DialogueSeparator, MusicRemixer, StemLevel, VoiceIsolation,
    };

    use super::*;

    /// The sample project: media `m1` of 10 s of stereo sound, and its clip `c2` on track A1, of
    /// two channels.
    fn sample() -> Project {
        Project::sample()
    }

    /// The plan of the clip of track A1 of `project`, in two channels.
    fn plan_of(project: &Project) -> Option<Plan> {
        let timeline = &project.timelines[0];
        let track = &timeline.tracks[1];
        plan(
            project,
            timeline,
            track,
            &track.clips[0],
            &project.media[0],
            2,
        )
    }

    /// Voice Isolation of `amount`, on.
    fn isolation(amount: f64) -> VoiceIsolation {
        VoiceIsolation {
            on: true,
            amount,
            strong: false,
        }
    }

    /// The Dialogue Separator at `voice_db` of its voice, its other levels at 0 dB.
    fn separator(voice_db: f64) -> DialogueSeparator {
        DialogueSeparator {
            on: true,
            voice_db,
            background_db: 0.0,
            ambience_db: 0.0,
        }
    }

    /// The Music Remixer with its vocals muted.
    fn remixer() -> MusicRemixer {
        let level = |mute| StemLevel { gain_db: 0.0, mute };
        MusicRemixer {
            on: true,
            vocals: level(true),
            drums: level(false),
            bass: level(false),
            other: level(false),
        }
    }

    /// The Dialogue Leveler of `preset` default but its output gain.
    fn leveler(output_gain_db: f64) -> DialogueLeveler {
        DialogueLeveler {
            output_gain_db,
            ..DialogueLeveler::default()
        }
    }

    /// `project` with the sound by models of track A1's strip and of its clip set so.
    fn with(project: &Project, strip: Option<SoundAi>, clip: Option<SoundAi>) -> Project {
        let mut project = project.clone();
        let track = &mut project.timelines[0].tracks[1];
        track.audio.strip.sound_ai = strip;
        track.clips[0].ai.sound = clip;
        project
    }

    #[test]
    fn a_clip_with_nothing_of_the_sound_by_models_has_no_plan() {
        assert_eq!(plan_of(&sample()), None);
        // Nor where what is set is off.
        let off = SoundAi {
            voice_isolation: Some(VoiceIsolation {
                on: false,
                ..isolation(100.0)
            }),
            ..SoundAi::default()
        };
        assert_eq!(plan_of(&with(&sample(), Some(off), None)), None);
    }

    #[test]
    fn the_remixer_comes_before_the_separator_and_the_separator_before_voice_isolation() {
        let all = SoundAi {
            voice_isolation: Some(isolation(100.0)),
            dialogue_separator: Some(separator(0.0)),
            music_remixer: Some(remixer()),
            ..SoundAi::default()
        };
        let plan = plan_of(&with(&sample(), Some(all.clone()), None)).unwrap();
        assert_eq!(plan.process, Some(Process::Remix));
        assert_eq!(
            plan.mix,
            Mix::Remixer {
                gains: [0.0, 1.0, 1.0, 1.0]
            }
        );
        let two = SoundAi {
            music_remixer: None,
            ..all.clone()
        };
        let plan = plan_of(&with(&sample(), Some(two), None)).unwrap();
        assert_eq!(plan.process, Some(Process::Separate));
        assert_eq!(
            plan.mix,
            Mix::Separator {
                voice: 1.0,
                background: 1.0,
                ambience: 1.0
            }
        );
        let one = SoundAi {
            voice_isolation: Some(isolation(75.0)),
            ..SoundAi::default()
        };
        let plan = plan_of(&with(&sample(), Some(one), None)).unwrap();
        assert_eq!(plan.process, Some(Process::Voice { strong: false }));
        assert_eq!(plan.mix, Mix::Isolation { amount: 0.75 });
        assert_eq!(plan.leveler, None);
    }

    #[test]
    fn each_item_of_the_clip_is_taken_over_the_tracks_and_the_others_of_the_track_stay() {
        let track = SoundAi {
            voice_isolation: Some(isolation(100.0)),
            dialogue_leveler: Some(leveler(0.0)),
            ..SoundAi::default()
        };
        let clip = SoundAi {
            voice_isolation: Some(isolation(20.0)),
            ..SoundAi::default()
        };
        let project = with(&sample(), Some(track), Some(clip));
        let plan = plan_of(&project).unwrap();
        // The clip's amount, the track's Leveler.
        assert_eq!(plan.mix, Mix::Isolation { amount: 0.2 });
        let media = &project.media[0];
        assert_eq!(plan.leveler, Some(leveler_id(media, &leveler(0.0), RATE)));
        assert_eq!(
            plan.stems,
            Some(stems_id(media, &Process::Voice { strong: false }, RATE, 2))
        );
        // The clip's Separator comes before the track's Voice Isolation.
        let clip = SoundAi {
            dialogue_separator: Some(separator(-60.0)),
            ..SoundAi::default()
        };
        let track = SoundAi {
            voice_isolation: Some(isolation(100.0)),
            ..SoundAi::default()
        };
        let plan = plan_of(&with(&sample(), Some(track), Some(clip))).unwrap();
        assert_eq!(plan.process, Some(Process::Separate));
        assert_eq!(
            plan.mix,
            Mix::Separator {
                voice: 0.0,
                background: 1.0,
                ambience: 1.0
            }
        );
    }

    #[test]
    fn the_leveler_alone_is_a_plan_without_stems() {
        let alone = SoundAi {
            dialogue_leveler: Some(leveler(3.0)),
            ..SoundAi::default()
        };
        let plan = plan_of(&with(&sample(), None, Some(alone))).unwrap();
        assert_eq!(plan.process, None);
        assert_eq!(plan.stems, None);
        assert_eq!(plan.mix, Mix::None);
        assert!(plan.leveler.is_some());
    }

    #[test]
    fn a_clip_whose_channels_are_mapped_has_no_stems_but_keeps_its_leveler() {
        let set = SoundAi {
            voice_isolation: Some(isolation(100.0)),
            dialogue_leveler: Some(leveler(0.0)),
            ..SoundAi::default()
        };
        let mut project = with(&sample(), Some(set), None);
        let map = clavilux_model::ChannelMap {
            remix: None,
            source: clavilux_model::ChannelSources(vec![clavilux_model::ChannelSource {
                stream: 0,
                channel: 0,
            }]),
            enabled: true,
            mute: false,
            level_db: 0.0,
        };
        project.timelines[0].tracks[1].clips[0].channels = Some(vec![map.clone(), map]);
        let plan = plan_of(&project).unwrap();
        assert_eq!((plan.process, plan.stems), (None, None));
        assert!(plan.leveler.is_some());
    }

    #[test]
    fn a_track_of_picture_and_media_without_sound_have_no_plan() {
        let set = SoundAi {
            voice_isolation: Some(isolation(100.0)),
            ..SoundAi::default()
        };
        let project = with(&sample(), None, Some(set.clone()));
        let timeline = &project.timelines[0];
        let mut picture = Track::clone(&timeline.tracks[0]);
        picture.clips[0].ai.sound = Some(set);
        let media = &project.media[0];
        let clip = &picture.clips[0];
        assert_eq!(plan(&project, timeline, &picture, clip, media, 2), None);
        let mut silent = Media::clone(media);
        silent.facts.audio = None;
        let track = &timeline.tracks[1];
        assert_eq!(
            plan(&project, timeline, track, &track.clips[0], &silent, 2),
            None
        );
        assert_eq!(
            plan(&project, timeline, track, &track.clips[0], media, 0),
            None
        );
    }

    #[test]
    fn the_ids_of_the_stems_are_stable_and_differ_by_each_of_their_fields() {
        let project = sample();
        let media = &project.media[0];
        let voice = Process::Voice { strong: false };
        let id = stems_id(media, &voice, RATE, 2);
        assert_eq!(id, stems_id(media, &voice, RATE, 2));
        assert_eq!(id.kind, "stems");
        assert_eq!(id.media, media.identity.digest);
        let others = [
            stems_id(media, &Process::Voice { strong: true }, RATE, 2),
            stems_id(media, &Process::Separate, RATE, 2),
            stems_id(media, &Process::Remix, RATE, 2),
            stems_id(media, &voice, 44_100, 2),
            stems_id(media, &voice, RATE, 1),
        ];
        for (at, other) in others.iter().enumerate() {
            assert_ne!(other.key, id.key, "{at}");
            for later in &others[at + 1..] {
                assert_ne!(other.key, later.key);
            }
        }
        // Another file at the same path is other media.
        let mut moved = Media::clone(media);
        moved.identity.digest = "1".repeat(64);
        assert_ne!(stems_id(&moved, &voice, RATE, 2).key, id.key);
    }

    #[test]
    fn the_ids_of_the_leveler_are_stable_and_differ_by_its_settings_and_rate() {
        let project = sample();
        let media = &project.media[0];
        let id = leveler_id(media, &leveler(0.0), RATE);
        assert_eq!(id, leveler_id(media, &leveler(0.0), RATE));
        assert_eq!(id.kind, "leveler");
        assert_ne!(leveler_id(media, &leveler(2.0), RATE).key, id.key);
        assert_ne!(leveler_id(media, &leveler(0.0), 44_100).key, id.key);
        let lifted = DialogueLeveler {
            lift_soft: !leveler(0.0).lift_soft,
            ..leveler(0.0)
        };
        assert_ne!(leveler_id(media, &lifted, RATE).key, id.key);
        // Never the key of the stems of the same media.
        let stems = stems_id(media, &Process::Voice { strong: false }, RATE, 2);
        assert_ne!(stems.key, id.key);
    }

    #[test]
    fn a_process_is_named_as_its_jobs_ask_it_and_only_the_voice_is_strong() {
        for process in [
            Process::Voice { strong: false },
            Process::Voice { strong: true },
            Process::Separate,
            Process::Remix,
        ] {
            let again = Process::named(process.name(), process.strong());
            assert_eq!(again.as_ref(), Some(&process));
        }
        assert_eq!(Process::named("remix", true), None);
        assert_eq!(Process::named("separate", true), None);
        assert_eq!(Process::named("louder", false), None);
        assert_eq!(Process::Remix.stems(), 3);
        assert_eq!(
            Process::Voice { strong: true }.models()[0],
            "uvr_mdx_voc_ft"
        );
    }

    #[test]
    fn an_export_needs_the_stems_and_the_envelope_of_each_media_once() {
        let set = SoundAi {
            voice_isolation: Some(isolation(100.0)),
            dialogue_leveler: Some(leveler(0.0)),
            ..SoundAi::default()
        };
        let mut project = with(&sample(), Some(set), None);
        // A second clip of the same media on the track: its jobs are the same.
        let track = &mut project.timelines[0].tracks[1];
        let mut second = Clip::clone(&track.clips[0]);
        second.id = "c9".into();
        second.start = 100;
        track.clips.push(second.into());
        let mut jobs = Vec::new();
        let timeline = &project.timelines[0];
        needed(&project, timeline, (i64::MIN, i64::MAX), true, &mut jobs);
        assert_eq!(
            jobs,
            [
                json!({"kind": "stems", "media": "m1", "process": "voice", "strong": false,
                    "rate": 48000, "layout": 2}),
                json!({"kind": "leveler", "media": "m1", "settings": leveler(0.0),
                    "rate": 48000}),
            ]
        );
        // What fills asks is the stems alone (the leveler's job asks its own).
        let mut stems = Vec::new();
        needed(&project, timeline, (i64::MIN, i64::MAX), false, &mut stems);
        assert_eq!(stems, jobs[..1]);
        // Past the end of the clips, nothing.
        let mut after = Vec::new();
        let end = sample_at(timeline, 400);
        needed(&project, timeline, (end, end + 48_000), true, &mut after);
        assert_eq!(after, [] as [Value; 0]);
        assert!(any_set(&project));
        assert!(!any_set(&sample()));
    }

    #[test]
    fn an_export_waits_for_nothing_while_the_hooks_are_off() {
        let set = SoundAi {
            voice_isolation: Some(isolation(100.0)),
            ..SoundAi::default()
        };
        let project = with(&sample(), Some(set), None);
        let cancel = Cancel::new();
        let off = Hooks::default();
        assert_eq!(
            ensure_for_export(&off, &project, "t1", Some((0, 50)), Kind::Desktop, &cancel),
            Ok(())
        );
    }
}
