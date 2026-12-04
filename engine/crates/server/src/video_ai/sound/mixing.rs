//! The AI Audio Assistant and the AI Music Editor (video spec §15.6, §15.7): the jobs
//! `audio_assistant`, which mixes a timeline to a standard of loudness in one transaction, and
//! `music_edit`, which works out four ways of cutting a clip of music to a length and commits
//! none of them.
//!
//! - **`audio_assistant {timeline, standard}`** ([`assistant`]): each track of sound that is on
//!   and has clips is taken for dialogue, music, effects or other, by its Track Category where it
//!   is set, else by the classes of its clips' sound (those missing found by `YAMNet` in the job),
//!   and given the colour of its category; a track of dialogue its Dialogue Leveler, Voice
//!   Isolation where its noise is high and a De-Esser where its sibilance is; a track of music
//!   the Ducker, driven by the tracks of dialogue; and the main bus a Limiter at −1 dBTP and the
//!   gain that brings the timeline to the standard (EBU R128 −23, ATSC A/85 −24, streaming −14
//!   LUFS), measured with all of that done by the analysis of the session's sound. One
//!   transaction of the client that asked, one step.
//! - **`music_edit {timeline, clip, length}`** ([`music_edit`]): the beats of the clip's media
//!   (found in the job where it has none) and a vector of chroma and cepstrum of each, the plans of
//!   `columbina_ai::sound::music`, and each plan laid on the timeline as the changes that a
//!   transaction applies (the clip cut to the plan's first piece, a copy of it for each other
//!   piece, a crossfade at each seam), worked out on the snapshot that the job read and tried on
//!   it, so that the ids it names are those that the transaction gives. The page applies the one
//!   chosen.
//!
//! Both run on the processor (`YAMNet`, Beat This and Silero are models of the processor only,
//! §8.2), make no series, and are never the engine's own.

mod assistant;
mod music_edit;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use columbina_model::{Id, Op, Project, Timeline};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// The stages of the jobs, as the page has words for them.
const READING: &str = "reading_sound";
const FINDING: &str = "finding_speech";
const WRITING: &str = "writing";

/// What a job of this module is asked: its fields as `video.job` gives them, its kind among them.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Asked {
    AudioAssistant {
        timeline: Id,
        standard: assistant::Standard,
    },
    MusicEdit {
        timeline: Id,
        clip: Id,
        length: i64,
    },
}

/// `audio_assistant {timeline, standard}` (see the head of this module and [`assistant`]).
///
/// # Errors
/// The params are not of the job, or name no timeline of the project (`job_fields`); classes are
/// missing and `YAMNet` is not installed (`model`); the sound of a clip cannot be read (`failed`);
/// `YAMNet` failed (`model`); the job was cancelled (`cancelled`).
pub fn run_audio_assistant(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let Asked::AudioAssistant { timeline, standard } = asked(params)? else {
        return Err(fields(
            "the job audio_assistant names its timeline and its standard: {\"timeline\": id, \
             \"standard\": \"ebu_r128\" | \"atsc_a85\" | \"streaming\"}",
        ));
    };
    assistant::run(context, &timeline, standard)
}

/// `music_edit {timeline, clip, length}` (see the head of this module and [`music_edit`]).
///
/// # Errors
/// The params are not of the job, or name no clip of music that the job can cut (`job_fields`);
/// its media is not in the project (`no_media`); no beats were found in it (`no_beats`); its sound
/// cannot be read (`failed`); Beat This failed (`model`); the job was cancelled (`cancelled`).
pub fn run_music_edit(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let Asked::MusicEdit {
        timeline,
        clip,
        length,
    } = asked(params)?
    else {
        return Err(fields(
            "the job music_edit names its timeline, its clip and the frames that it is to last: \
             {\"timeline\": id, \"clip\": id, \"length\": frames}",
        ));
    };
    music_edit::run(context, &timeline, &clip, length)
}

/// The lane of a job of this module: the processor's, where `YAMNet`, Beat This, Silero and the
/// DSP run; but the card's for the Audio Assistant where a model of stems runs there, as the
/// assistant makes the stems that the mix it measures needs itself, on its own lane
/// (`Voc_FT`, `DeepFilterNet3`, Spleeter: never beside a job of the card's lane).
#[must_use]
pub fn lane(parts: &VideoParts, params: &Value) -> Lane {
    lane_by(params, |model| parts.ai.device_of(model))
}

/// [`lane`], where each model runs as `device` says.
fn lane_by(params: &Value, device: impl Fn(&str) -> columbina_infer::Device) -> Lane {
    use super::plan::Process;

    let assistant = params.get("kind").and_then(Value::as_str) == Some("audio_assistant");
    // The model that decides where a job of stems of each process runs (`stems::lane`).
    let processes = [
        Process::Voice { strong: true },
        Process::Voice { strong: false },
        Process::Separate,
        Process::Remix,
    ];
    let card = assistant
        && processes.iter().any(|process| {
            process
                .models()
                .first()
                .is_some_and(|model| device(model) == columbina_infer::Device::Gpu)
        });
    if card {
        Lane::Gpu
    } else {
        Lane::Cpu
    }
}

/// The series that a job of this module makes: none, the assistant's results being the
/// project's own and the Music Editor's its result.
///
/// # Errors
/// Never: the signature is that of every file of kinds (§7.9).
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of every file of kinds (§7.9), which video.series asks by the kind"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

/// The params of a job of this module.
///
/// # Errors
/// They are of no kind of this module, or not what it takes (`job_fields`).
fn asked(params: &Value) -> Result<Asked, JobFailure> {
    Asked::deserialize(params).map_err(|error| fields(&format!("the params of the job: {error}")))
}

/// The timeline `id` of `project`, and its place.
///
/// # Errors
/// The project has none (`job_fields`).
fn timeline_of<'a>(project: &'a Project, id: &str) -> Result<(usize, &'a Timeline), JobFailure> {
    project
        .timelines
        .iter()
        .enumerate()
        .find(|(_, timeline)| timeline.id == id)
        .map(|(at, timeline)| (at, &**timeline))
        .ok_or_else(|| fields(&format!("there is no timeline {id} in the project")))
}

/// `project` with `changes` (operations as the wire writes them) applied as a transaction would
/// apply them, each refused as it would refuse it: a clip that an `insert_clip` adds by a name of
/// the transaction (`$music1`) is given an id by the engine, and the transitions after it that
/// name it name that id. What the jobs of this module try their changes on before they give them.
///
/// # Errors
/// A change is not an operation, or the operation is refused: what it says.
fn simulated(project: &Project, changes: &[Value]) -> Result<Project, String> {
    let mut tried = project.clone();
    let mut named: BTreeMap<String, String> = BTreeMap::new();
    for change in changes {
        let mut change = change.clone();
        let name = change
            .pointer("/clip/id")
            .and_then(Value::as_str)
            .filter(|id| id.starts_with('$'))
            .map(str::to_owned);
        if name.is_some() {
            change["clip"]["id"] = json!("");
        }
        if let Some(transition) = change.get_mut("transition") {
            for side in ["left", "right"] {
                let given = transition
                    .get(side)
                    .and_then(Value::as_str)
                    .and_then(|id| named.get(id))
                    .cloned();
                if let Some(given) = given {
                    transition[side] = json!(given);
                }
            }
        }
        let op: Op = serde_json::from_value(change).map_err(|error| error.to_string())?;
        let inverse = columbina_model::apply(&mut tried, op).map_err(|error| error.to_string())?;
        if let (Some(name), Op::RemoveClip { id, .. }) = (name, &inverse) {
            named.insert(name, id.clone());
        }
    }
    Ok(tried)
}

/// What a job tells of how far it has come within `stage`.
fn progress(stage: &'static str, share: f64) -> Progress {
    Progress {
        stage,
        share: share.clamp(0.0, 1.0),
        done: None,
        eta: None,
    }
}

/// The share of a job of `of` items done at a share `within` of its `at`th.
#[allow(clippy::cast_precision_loss, reason = "counts of tracks and of media")]
fn share_of(at: usize, of: usize, within: f64) -> f64 {
    (at as f64 + within) / of.max(1) as f64
}

/// The failure of a job asked with fields that it does not take, or that name what it cannot
/// work on.
fn fields(message: &str) -> JobFailure {
    JobFailure::new("job_fields", message)
}

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of a job that could not do what it was asked.
fn failed(message: impl Into<String>) -> JobFailure {
    JobFailure::new("failed", message)
}

/// The failure of a job whose sound or analysis could not be read: the fault's words, and its
/// data.
fn from_fault(fault: Fault) -> JobFailure {
    JobFailure {
        reason: "failed",
        message: fault.message,
        result: fault.data,
    }
}

/// The failure of a job that needs `model`, which is not installed: the page offers it.
fn model(model: &str) -> JobFailure {
    JobFailure {
        reason: "model",
        message: format!("the model {model} is not installed"),
        result: Some(json!({ "model": model })),
    }
}
