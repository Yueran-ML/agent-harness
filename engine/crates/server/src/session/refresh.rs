//! `media.refresh`: the files of media of the project read again, for what an older engine did
//! not read of them (the turn and the mirror of a photo that its EXIF turns, the whole of an
//! image of HEIF whose grid was read as one tile), set as one step that the user asked for.
//!
//! The files are read with the state let go, as `media.import` reads them; what differs is then
//! found against the project as it is once the state is held, so that a change made meanwhile
//! is neither lost nor made again. Each `set_media` is tried on a copy of the project first, in
//! the order given: one that is refused (a still with photos whose frames would not fit) is told
//! as failed, and the others are applied together, as one transaction.

use std::collections::HashSet;
use std::sync::Arc;

use columbina_media::MediaError;
use columbina_model::{apply_done, Media, Op, Project, VideoFacts};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

use super::{Connection, Engine, Kind, Reply};
use crate::rpc::{self, Fault};

/// The params of `media.refresh`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refresh {
    ids: Vec<String>,
}

/// A `set_media`, and the new value of each setting that it changes.
type Change = (Op, Map<String, Value>);

/// A media item that was refreshed: its id, and the new value of each setting that changed.
#[derive(Serialize)]
struct Refreshed {
    id: String,
    changed: Map<String, Value>,
}

/// A media item that was not refreshed, and why.
#[derive(Serialize)]
struct Failed {
    id: String,
    reason: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

impl Failed {
    fn new(id: &str, reason: &str, message: impl Into<String>) -> Self {
        Self {
            id: id.to_owned(),
            reason: reason.to_owned(),
            message: message.into(),
            error: None,
        }
    }
}

/// The answer to `media.refresh`.
#[derive(Serialize)]
struct Answer {
    revision: u64,
    refreshed: Vec<Refreshed>,
    failed: Vec<Failed>,
}

/// What a file was read as, or why it could not be.
enum Read {
    Media(Box<Media>),
    Failed(Failed),
}

/// `media.refresh`: see the module's doc and `PROTOCOL.md`.
pub(super) async fn media_refresh(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let ids = ids_of(params)?;
    let read = read_each(engine, &ids).await;
    let mut state = engine.state.lock().await;
    let mut checked = state.history.project().clone();
    let mut ops = Vec::new();
    let mut refreshed = Vec::new();
    let mut failed = Vec::new();
    for (media, found) in ids.iter().zip(read) {
        match refresh_one(&mut checked, media, found) {
            Ok(None) => {}
            Ok(Some((op, changed))) => {
                ops.push(op);
                refreshed.push(Refreshed {
                    id: media.clone(),
                    changed,
                });
            }
            Err(why) => failed.push(why),
        }
    }
    // Nothing differs: no step is made, and the revision is the one there was.
    let revision = if ops.is_empty() {
        state.history.revision()
    } else {
        let applied = state
            .history
            .apply(ops, kind.as_str())
            .map_err(|error| Fault::refused(&error))?;
        state.publish(&applied);
        applied.revision
    };
    let answer = Answer {
        revision,
        refreshed,
        failed,
    };
    let line = rpc::result_line(id, &answer);
    Ok(engine.finish(state, connection, line))
}

/// The ids of the params of `media.refresh`: at least one, and none twice.
fn ids_of(params: Option<&RawValue>) -> Result<Vec<String>, Fault> {
    let refresh: Refresh = rpc::params("media.refresh", r#"{"ids": ["m1", ...]}"#, params)?;
    if refresh.ids.is_empty() {
        return Err(Fault::params("media.refresh takes at least one id"));
    }
    {
        let mut seen = HashSet::new();
        if let Some(twice) = refresh.ids.iter().find(|id| !seen.insert(id.as_str())) {
            return Err(
                Fault::params(format!("media.refresh names {twice} more than once"))
                    .with_data(json!({"reason": "twice", "id": twice})),
            );
        }
    }
    Ok(refresh.ids)
}

/// The file of each media item of `ids` read again, where the project says it is now, with the
/// state let go as it is read.
async fn read_each(engine: &Engine, ids: &[String]) -> Vec<Read> {
    let paths: Vec<Option<String>> = {
        let state = engine.state.lock().await;
        let project = state.history.project();
        ids.iter()
            .map(|id| {
                project
                    .media
                    .iter()
                    .find(|media| media.id == *id)
                    .map(|media| media.path.clone())
            })
            .collect()
    };
    let mut read = Vec::with_capacity(paths.len());
    for (id, path) in ids.iter().zip(paths) {
        read.push(match path {
            Some(path) => read_again(engine, id, path).await,
            None => Read::Failed(Failed::new(
                id,
                "missing",
                format!("there is no media {id}"),
            )),
        });
    }
    read
}

/// The `set_media` that sets media `id` of `checked` as its file was `found` again, and what it
/// changes, applied to `checked` so that the next is tried after it; none where nothing differs,
/// or why it is not set.
fn refresh_one(checked: &mut Project, id: &str, found: Read) -> Result<Option<Change>, Failed> {
    let fresh = match found {
        Read::Media(media) => media,
        Read::Failed(why) => return Err(why),
    };
    let Some(media) = checked.media.iter().find(|media| media.id == id) else {
        return Err(Failed::new(
            id,
            "missing",
            format!("there is no media {id}"),
        ));
    };
    if media.identity.digest != fresh.identity.digest {
        return Err(Failed::new(
            id,
            "other_file",
            format!("the file at {} is another one now", media.path),
        ));
    }
    let (Some(now), Some(read)) = (&media.facts.video, &fresh.facts.video) else {
        // Sound alone, as it was: there is no picture to read again.
        if media.facts.video.is_none() && fresh.facts.video.is_none() {
            return Ok(None);
        }
        return Err(Failed::new(
            id,
            "no_picture",
            "the media or its file has no picture",
        ));
    };
    let Some((op, changed)) = set_media(id, now, read) else {
        return Ok(None);
    };
    match apply_done(checked, op.clone()) {
        Ok(_) => Ok(Some((op, changed))),
        Err(error) => Err(Failed {
            error: serde_json::to_value(&error).ok(),
            ..Failed::new(id, "refused", error.to_string())
        }),
    }
}

/// Read the file of media `id` at `path` again, as `media.import` reads it, with the state let
/// go.
async fn read_again(engine: &Engine, id: &str, path: String) -> Read {
    let permit = Arc::clone(&engine.reading)
        .acquire_owned()
        .await
        .expect("the semaphore is never closed");
    let gate = engine.read_gate.clone();
    let reading = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if let Some(gate) = gate {
            super::wait_for(&gate);
        }
        super::read(&path)
    })
    .await;
    match reading {
        Ok(Ok(media)) => Read::Media(Box::new(media)),
        Ok(Err(error)) => Read::Failed(cannot(id, &error)),
        Err(error) => Read::Failed(Failed::new(
            id,
            "failed",
            format!("the engine failed to read it: {error}"),
        )),
    }
}

/// Why a file could not be read, as `media.import` says it.
fn cannot(id: &str, error: &MediaError) -> Failed {
    Failed::new(id, error.reason(), error.to_string())
}

/// The `set_media` that makes the picture of media `id`, which is `now`, as its file was `read`
/// again, and the new value of each setting that it changes; none where nothing differs.
fn set_media(id: &str, now: &VideoFacts, read: &VideoFacts) -> Option<Change> {
    let mut changed = Map::new();
    let mut differs = |name: &str, before: Value, after: Value| {
        let differ = before != after;
        if differ {
            changed.insert(name.to_owned(), after);
        }
        differ
    };
    let still = differs("still", json!(now.still), json!(read.still)).then_some(read.still);
    let width = differs("width", json!(now.width), json!(read.width)).then_some(read.width);
    let height = differs("height", json!(now.height), json!(read.height)).then_some(read.height);
    let rotation =
        differs("rotation", json!(now.rotation), json!(read.rotation)).then_some(read.rotation);
    let mirror = differs("mirror", json!(now.mirror), json!(read.mirror)).then_some(read.mirror);
    if changed.is_empty() {
        return None;
    }
    Some((
        Op::SetMedia {
            id: id.to_owned(),
            still,
            width,
            height,
            rotation,
            mirror,
            name: None,
            bin: None,
            mark_in: None,
            mark_out: None,
        },
        changed,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_settings_of_the_picture_that_differ_are_set_and_told() {
        let now = Project::sample().media[0].facts.video.clone().unwrap();
        assert!(set_media("m1", &now, &now).is_none());
        let mut read = now.clone();
        read.rotation = 270;
        read.mirror = true;
        let (op, changed) = set_media("m1", &now, &read).unwrap();
        assert_eq!(
            op,
            Op::SetMedia {
                id: "m1".into(),
                still: None,
                width: None,
                height: None,
                rotation: Some(270),
                mirror: Some(true),
                name: None,
                bin: None,
                mark_in: None,
                mark_out: None,
            }
        );
        assert_eq!(
            Value::Object(changed),
            json!({"rotation": 270, "mirror": true})
        );
        let mut whole = now.clone();
        (whole.still, whole.width, whole.height) = (true, 4032, 3024);
        let (_, changed) = set_media("m1", &now, &whole).unwrap();
        assert_eq!(
            Value::Object(changed),
            json!({"still": true, "width": 4032, "height": 3024})
        );
    }
}
