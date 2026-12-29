//! What a client is told of the camera raw of a project: which of its media is camera raw and
//! whether it can be shown (`raw.status`), and what is set of the developing of a clip, with
//! what its source lets be set (`raw.get`); and the refusal of an export of what cannot be read.
//!
//! # Media that cannot be shown
//!
//! A project that uses a file of camera raw whose plugin is not installed is opened as any
//! other: what its file held was written into the project when it was taken in, so its
//! timelines are as they were. Its state is not written anywhere: it is what the plugins are
//! now.
//!
//! - `available`: a source reads the file.
//! - `needs_plugin`: its format is one that a plugin reads, and that plugin is not installed,
//!   or is installed and cannot be used (its `message` says which, and why). The engine knows
//!   the plugins of a few formats by itself ([`raw::KNOWN_RAW`]); of any other, the media says
//!   which source read it when it was taken in (`read_by`, written by [`read_by`]), and it
//!   needs that plugin where no source claims its file now. `ProRes` RAW, which the engine reads
//!   itself (`prores-raw`), is found by the codec of its picture, and needs its source where that
//!   is switched off (`raw.configure`) or libav is before FFmpeg 9.
//! - `plugin_failed`: a plugin claims the file, and failed when the file was last read: it
//!   could not be started, it ended, or it did not answer in the time that its host lets it.
//!   Its process is started again when the file is next read.
//! - `unreadable`: the file itself cannot be read (asked with `probe` alone).
//!
//! When the plugins are found again (`plugins.list` with `rescan`), the next status, and the
//! next frame that is read, are of the plugins that are then there: nothing of the project is
//! opened again.
//!
//! An export never shows such a clip as nothing: one whose range holds a clip of a file whose
//! plugin cannot be used is refused before it starts, by the clip and by the plugin
//! ([`exportable`]); a plugin that fails while frames are read ends the export with an error
//! that names both ([`named`]).
//!
//! # Settings
//!
//! The settings are set by the operations `set_clip_raw`, `set_media_raw` and
//! `set_raw_default` of `transaction.apply`, as every other setting of a clip is, and are
//! taken back by an undo. Writing them into the sidecar of the file beside it is not done
//! here: it is of [`crate::sidecars`], which writes what media sets
//! ([`clavilux_media::raw::RawSource::write_sidecar`]) on a thread of its own, once the
//! changes have stopped, as the session tells it of each revision. Whether it writes at all is
//! the switch of `raw.configure`.

use std::path::Path;

use clavilux_media::raw::{self, RawFacts, Registry, Route};
use clavilux_media::MediaError;
use clavilux_model::project::TrackKind;
use clavilux_model::{Media, Project};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::play::camera_raw::{self, needed, Unavailable};
use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Reply};

/// Whether a method is one of this module.
pub fn is_method(method: &str) -> bool {
    matches!(method, "raw.status" | "raw.get" | "raw.configure")
}

/// Identify the clip, media name and source path for every decoding failure.
pub fn named(clip: &str, media: &Media, error: &MediaError) -> String {
    format!(
        "the clip {clip} ({}, {}) cannot be read: {error}",
        media.name, media.path
    )
}

/// Refuse the export of the frames `range` (the first and the last; all where none) of a
/// timeline that holds, in them, a clip of camera raw whose plugin cannot be used: by the first
/// such clip, in the order of the tracks.
///
/// # Errors
/// There is such a clip: the error names it, its track, its frames and the plugin.
pub fn exportable(
    project: &Project,
    timeline: &str,
    range: Option<(i64, i64)>,
) -> Result<(), Fault> {
    exportable_in(raw::shared(), project, timeline, range)
}

/// As [`exportable`], by the sources of `registry`.
///
/// # Errors
/// As [`exportable`].
pub fn exportable_in(
    registry: &Registry,
    project: &Project,
    timeline: &str,
    range: Option<(i64, i64)>,
) -> Result<(), Fault> {
    let Some(timeline) = project.timelines.iter().find(|t| t.id == timeline) else {
        return Ok(());
    };
    let (from, to) = range.unwrap_or((i64::MIN, i64::MAX));
    let pictures = timeline
        .tracks
        .iter()
        .filter(|track| track.enabled && track.kind == TrackKind::Video);
    let mut missing = Vec::new();
    for track in pictures {
        let shown = track
            .clips
            .iter()
            .filter(|clip| clip.enabled && clip.start <= to && clip.end() > from);
        for clip in shown {
            let Some(media) = clip
                .media()
                .and_then(|id| project.media.iter().find(|media| media.id == *id))
            else {
                continue;
            };
            if let (Route::Libav, Some(plugin)) =
                (registry.route_of(media), media.read_by.as_deref())
            {
                let detail = gone(registry, media, plugin);
                let why = detail["message"]
                    .as_str()
                    .unwrap_or("source plugin unavailable");
                return Err(
                    Fault::new(rpc::CANNOT_READ, format!("clip {}: {why}", clip.id)).with_data(
                        json!({
                            "reason": "needs_plugin", "clip": clip.id, "media": media.id,
                            "track": track.id, "from": clip.start, "to": clip.end() - 1,
                            "plugin": plugin, "name": plugin, "format": detail["format"],
                        }),
                    ),
                );
            }
            let Route::Needs(known, problem) = registry.route_of(media) else {
                if !std::path::Path::new(&media.path).is_file() {
                    missing.push(format!("{} ({}, {})", clip.id, media.name, media.path));
                }
                continue;
            };
            let error = needed(known, problem);
            let message = format!(
                "the clip {} ({}) of track {}, at frames {} to {}, cannot be exported: {error}",
                clip.id,
                clip.name_in(project).unwrap_or(&media.name),
                track.id,
                clip.start,
                clip.end() - 1,
            );
            return Err(Fault::new(rpc::CANNOT_READ, message).with_data(json!({
                "reason": "needs_plugin",
                "clip": clip.id,
                "media": media.id,
                "track": track.id,
                "from": clip.start,
                "to": clip.end() - 1,
                "plugin": known.plugin,
                "name": known.plugin_name,
                "format": known.format,
            })));
        }
    }
    if !missing.is_empty() {
        let message = format!("Missing source media: {}", missing.join(", "));
        return Err(Fault::new(rpc::CANNOT_READ, message)
            .with_data(json!({"reason":"not_found", "missing":missing})));
    }
    Ok(())
}

/// The id of the source of `registry` that reads the file at `path`, whose picture is of the
/// codec `codec` (of its facts; `ProRes` RAW is read by a source of its own), to be kept with the
/// media that is made of it (`read_by`); none of a file that the engine reads by itself.
pub fn read_by(registry: &Registry, path: &Path, codec: Option<&str>) -> Option<String> {
    if let Route::Raw(source) = registry.route_media(path, codec) {
        Some(source.id().to_owned())
    } else {
        None
    }
}

/// What is told of media that the plugin `plugin` read when it was taken in, and that no source
/// claims now: the plugin is known by its id alone, and the format by the extension of the
/// file, since what named them is gone.
fn gone(registry: &Registry, media: &Media, plugin: &str) -> Value {
    let lacks = registry.problem_of(plugin).map_or_else(
        || "is not installed".to_owned(),
        |why| format!("cannot be used: {why}"),
    );
    json!({
        "id": media.id,
        "state": "needs_plugin",
        "plugin": {"id": plugin, "name": plugin},
        "format": raw::extension_of(Path::new(&media.path)).unwrap_or_default(),
        "message": format!(
            "it was read by the plugin {plugin} when it was taken in, and that plugin {lacks}"
        ),
    })
}

/// What is told of media that is camera raw, by the sources of `registry` and by what was
/// noted of it when its picture was last read; none of media that is libav's to read.
fn state_in(registry: &Registry, media: &Media, noted: &[Unavailable]) -> Option<Value> {
    match registry.route_of(media) {
        // No source claims it, and the engine knows no plugin of its format: it is camera raw
        // where a source read it when it was taken in, and that source is what it needs.
        Route::Libav => media
            .read_by
            .as_deref()
            .map(|plugin| gone(registry, media, plugin)),
        Route::Needs(known, problem) => Some(json!({
            "id": media.id,
            "state": "needs_plugin",
            "plugin": {"id": known.plugin, "name": known.plugin_name},
            "format": known.format,
            "message": needed(known, problem).to_string(),
        })),
        Route::Raw(source) => {
            let plugin = json!({"id": source.id(), "name": source.name()});
            // What a plugin failed with is told of the plugin that claims the file now: of one
            // that was put in its place since, nothing is known yet.
            let failed = noted.iter().find(|noted| {
                noted.media == media.id && noted.reason == "plugin" && noted.plugin == source.id()
            });
            Some(if let Some(failed) = failed {
                json!({
                    "id": media.id,
                    "state": "plugin_failed",
                    "plugin": plugin,
                    "message": failed.message,
                })
            } else {
                json!({"id": media.id, "state": "available", "plugin": plugin})
            })
        }
    }
}

/// As [`state_in`], asking the source of the file what it holds now: this blocks, for no longer
/// than the host of plugins lets a plugin take.
fn probed_in(registry: &Registry, media: &Media) -> Option<Value> {
    let Route::Raw(source) = registry.route_of(media) else {
        return state_in(registry, media, &[]);
    };
    let plugin = json!({"id": source.id(), "name": source.name()});
    Some(match source.probe(Path::new(&media.path)) {
        Ok(_) => json!({"id": media.id, "state": "available", "plugin": plugin}),
        Err(error) => {
            let state = if matches!(error, MediaError::Plugin { .. }) {
                "plugin_failed"
            } else {
                "unreadable"
            };
            json!({
                "id": media.id,
                "state": state,
                "plugin": plugin,
                "reason": error.reason(),
                "message": error.to_string(),
            })
        }
    })
}

/// The answer to `raw.status`: each media of the project that is camera raw, in its order.
fn status_in(registry: &Registry, project: &Project, probe: bool) -> Value {
    let noted = camera_raw::unavailable();
    let unheard = clavilux_media::unheard();
    let media: Vec<Value> = project
        .media
        .iter()
        .filter_map(|media| {
            let mut state = if probe {
                probed_in(registry, media)
            } else {
                state_in(registry, media, &noted)
            }?;
            crate::play::raw_sound::tell(&mut state, media, &unheard);
            Some(state)
        })
        .collect();
    json!({ "media": media })
}

/// What a source says of a clip, as a client is told it.
fn said(facts: &RawFacts) -> Value {
    let sizes: Vec<Value> = facts
        .sizes
        .iter()
        .map(
            |&(tier, width, height)| json!({"tier": tier.name(), "width": width, "height": height}),
        )
        .collect();
    json!({
        "format": facts.format,
        "frames": facts.frames,
        "sizes": sizes,
        "specs": facts.settings,
        "camera": facts.camera.to_json(),
        "sidecar": facts.sidecar.as_ref().map(clavilux_media::raw::RawSettings::to_json),
        "metadata": facts.metadata,
    })
}

/// The answer to `raw.get`, of `media` as the clip `clip` shows it (as itself, with none).
fn got_in(registry: &Registry, project: &Project, media: &Media, clip: Option<&str>) -> Value {
    let of_clip = clip.and_then(|clip| clavilux_model::raw::clip_of(project, clip));
    let (source, state, facts) = match registry.route_of(media) {
        Route::Libav | Route::Needs(..) => (None, state_in(registry, media, &[]), None),
        Route::Raw(source) => {
            let state = probed_in(registry, media);
            // Asked again only where it answered: a plugin that failed is not waited for twice.
            let facts = state
                .as_ref()
                .filter(|state| state["state"] == "available")
                .and_then(|_| source.probe(Path::new(&media.path)).ok());
            (Some(source.id().to_owned()), state, facts)
        }
    };
    // The id of the source that would read it, for the default of the project: of a plugin that
    // is not there, the one that its format is known to be read by.
    let source = source.or_else(|| state.as_ref()?["plugin"]["id"].as_str().map(str::to_owned));
    let by = source.as_deref().unwrap_or_default();
    json!({
        "media": media.id,
        "clip": of_clip.map(|clip| clip.id.as_str()),
        "raw": state.is_some(),
        "source": source,
        "state": state,
        "settings": {
            "clip": of_clip.and_then(|clip| clip.raw.as_ref()),
            "media": media.raw,
            "project": project.raw.get(by),
            "in_force": clavilux_model::raw::in_force(project, media, of_clip, by),
            "levels": clavilux_model::raw::levels(project, media, of_clip, by),
        },
        "said": facts.as_ref().map(said),
    })
}

/// The params of `raw.status`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Status {
    #[serde(default)]
    probe: bool,
}

/// The params of `raw.get`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Get {
    #[serde(default)]
    clip: Option<String>,
    #[serde(default)]
    media: Option<String>,
}

/// The media that `raw.get` is asked of: the one named, or that of the clip named.
fn asked_media<'a>(project: &'a Project, asked: &Get) -> Result<&'a Media, Fault> {
    let id = match (&asked.media, &asked.clip) {
        (Some(media), _) => media.clone(),
        (None, Some(clip)) => clavilux_model::raw::clip_of(project, clip)
            .ok_or_else(|| Fault::params(format!("there is no clip {clip}")))?
            .media()
            .ok_or_else(|| Fault::params(format!("the clip {clip} is not cut from media")))?
            .clone(),
        (None, None) => return Err(Fault::params("raw.get takes a clip or media")),
    };
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
        .ok_or_else(|| Fault::params(format!("there is no media {id}")))
}

/// The params of `raw.configure`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Configure {
    #[serde(default)]
    sidecars: Option<bool>,
    /// Whether `ProRes` RAW is read ([`Registry::set_prores_raw`]).
    #[serde(default)]
    prores_raw: Option<bool>,
}

/// Switch the reading of `ProRes` RAW of `registry` on or off, where it is said, and answer
/// whether it is read.
fn configure_prores_raw(registry: &Registry, on: Option<bool>) -> bool {
    if let Some(on) = on {
        registry.set_prores_raw(on);
    }
    registry.prores_raw_on()
}

/// `raw.configure`: switch the writing of sidecars and the reading of `ProRes` RAW on or off,
/// where it is said, and answer whether they are.
async fn configure(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: Configure = if params.is_some_and(|params| params.get().trim() != "null") {
        rpc::params(
            method,
            r#"{"sidecars": true, "prores_raw": true} (each optional)"#,
            params,
        )?
    } else {
        Configure::default()
    };
    let on = engine.state.lock().await.configure_sidecars(asked.sidecars);
    let prores_raw = configure_prores_raw(raw::shared(), asked.prores_raw);
    let answer = json!({ "sidecars": on, "prores_raw": prores_raw });
    Ok(match connection.queue(rpc::result_line(id, &answer)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// `raw.status`, `raw.get` and `raw.configure`.
pub async fn call(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if method == "raw.configure" {
        return configure(engine, connection, id, method, params).await;
    }
    let project = session::snapshot(engine).await;
    let answer = if method == "raw.status" {
        let asked: Status = if params.is_some_and(|params| params.get().trim() != "null") {
            rpc::params(method, r#"{"probe": false} (optional)"#, params)?
        } else {
            Status::default()
        };
        tokio::task::spawn_blocking(move || Ok(status_in(raw::shared(), &project, asked.probe)))
    } else {
        let asked: Get = rpc::params(method, r#"{"clip": "c1"} or {"media": "m1"}"#, params)?;
        tokio::task::spawn_blocking(move || {
            let media = asked_media(&project, &asked)?;
            Ok(got_in(
                raw::shared(),
                &project,
                media,
                asked.clip.as_deref(),
            ))
        })
    };
    let answer: Result<Value, Fault> = answer
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?;
    let answer = answer?;
    Ok(match connection.queue(rpc::result_line(id, &answer)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

#[cfg(test)]
#[path = "raw_state_tests.rs"]
mod tests;
