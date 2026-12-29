//! `media.refresh`: the files of media of the project read again, for what an older engine did
//! not read of them (the turn and the mirror of a photo that its EXIF turns, the whole of an
//! image of HEIF whose grid was read as one tile, the timecode of the first frame of a file,
//! the name of its reel and the time reference of its sound), set as one step that the user
//! asked for.
//!
//! The files are read with the state let go, as `media.import` reads them; what differs is then
//! found against the project as it is once the state is held, so that a change made meanwhile
//! is neither lost nor made again. Each `set_media` is tried on a copy of the project first, in
//! the order given: one that is refused (a still with photos whose frames would not fit) is told
//! as failed, and the others are applied together, as one transaction. The timecode, the reel
//! and the time reference are set by a `set_media_timecode` beside it, of media of sound alone
//! too.

use std::collections::HashSet;
use std::sync::Arc;

use clavilux_media::MediaError;
use clavilux_model::{apply_done, Facts, Media, Op, Project, VideoFacts};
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
    #[serde(default)]
    use_changed: bool,
}

/// The operations that set media as its file was read again (a `set_media`, a
/// `set_media_timecode`, or both), and the new value of each setting that they change.
type Change = (Vec<Op>, Map<String, Value>);

/// One operation that sets media as its file was read again, and the new value of each
/// setting that it changes.
type Set = (Op, Map<String, Value>);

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
    let Refresh { ids, use_changed } = ids_of(params)?;
    let read = read_each(engine, &ids).await;
    let mut state = engine.state.lock().await;
    // A project of its own, which what was read is tried on and which is then let go: a copy.
    let mut checked = Project::clone(state.history.project());
    let mut ops = Vec::new();
    let mut refreshed = Vec::new();
    let mut failed = Vec::new();
    for (media, found) in ids.iter().zip(read) {
        let result = match found {
            Read::Media(fresh)
                if use_changed
                    && checked.media.iter().any(|old| {
                        &old.id == media && old.identity.digest != fresh.identity.digest
                    }) =>
            {
                replace_source(&mut checked, media, *fresh)
            }
            other => refresh_one(&mut checked, media, other),
        };
        match result {
            Ok(None) => {}
            Ok(Some((set, changed))) => {
                ops.extend(set);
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
fn ids_of(params: Option<&RawValue>) -> Result<Refresh, Fault> {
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
    Ok(refresh)
}

fn replace_source(checked: &mut Project, id: &str, fresh: Media) -> Result<Option<Change>, Failed> {
    let Some(old) = checked
        .media
        .iter()
        .find(|m| m.id == id && m.path == fresh.path)
    else {
        return Err(Failed::new(
            id,
            "other_file",
            "the source moved during refresh",
        ));
    };
    let mut replacement = Media::clone(old);
    replacement.identity = fresh.identity;
    replacement.facts = fresh.facts;
    replacement.read_by = fresh.read_by;
    replacement.proxy = None;
    replacement.ai = clavilux_model::ai::MediaAi::default();
    if replacement.read_by != old.read_by
        || old.facts.video.as_ref().map(|v| &v.codec)
            != replacement.facts.video.as_ref().map(|v| &v.codec)
    {
        replacement.raw = fresh.raw;
    }
    let op = Op::ReplaceMedia {
        id: id.to_owned(),
        media: replacement,
    };
    apply_done(checked, op.clone()).map_err(|error| Failed {
        error: serde_json::to_value(&error).ok(),
        ..Failed::new(id, "refused", error.to_string())
    })?;
    let mut changed = Map::new();
    changed.insert(
        "identity".into(),
        json!(checked
            .media
            .iter()
            .find(|m| m.id == id)
            .map(|m| &m.identity)),
    );
    Ok(Some((vec![op], changed)))
}

/// The file of each media item of `ids` read again, where the project says it is now, with the
/// state let go as it is read: a sequence of `CinemaDNG` at the rate that its media has, and a
/// raw still as a still.
async fn read_each(engine: &Engine, ids: &[String]) -> Vec<Read> {
    let paths: Vec<Option<Again>> = {
        let state = engine.state.lock().await;
        let project = state.history.project();
        ids.iter()
            .map(|id| {
                project
                    .media
                    .iter()
                    .find(|media| media.id == *id)
                    .map(|media| Again::of(media))
            })
            .collect()
    };
    let mut read = Vec::with_capacity(paths.len());
    for (id, path) in ids.iter().zip(paths) {
        read.push(match path {
            Some(again) => read_again(engine, id, again).await,
            None => Read::Failed(Failed::new(
                id,
                "missing",
                format!("there is no media {id}"),
            )),
        });
    }
    read
}

/// The operations that set media `id` of `checked` as its file was `found` again, and what they
/// change, applied to `checked` so that the next is tried after them; none where nothing
/// differs, or why it is not set.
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
    let picture = match (&media.facts.video, &fresh.facts.video) {
        (Some(now), Some(read)) => set_media(id, now, read),
        // Sound alone, as it was: there is no picture to read again.
        (None, None) => None,
        _ => {
            return Err(Failed::new(
                id,
                "no_picture",
                "the media or its file has no picture",
            ))
        }
    };
    let (mut ops, mut changed) = match picture {
        Some((op, changed)) => (vec![op], changed),
        None => (Vec::new(), Map::new()),
    };
    if let Some((op, timed)) = set_timecode(id, &media.facts, &fresh.facts) {
        ops.push(op);
        changed.extend(timed);
    }
    if ops.is_empty() {
        return Ok(None);
    }
    // All of them, or none: a copy is tried, and taken for the project once each is applied.
    let mut tried = checked.clone();
    for op in &ops {
        if let Err(error) = apply_done(&mut tried, op.clone()) {
            return Err(Failed {
                error: serde_json::to_value(&error).ok(),
                ..Failed::new(id, "refused", error.to_string())
            });
        }
    }
    *checked = tried;
    Ok(Some((ops, changed)))
}

/// The `set_media_timecode` that makes the timecode of the first frame of media `id`, the
/// name of its reel and the time reference of its sound, which are those of `now`, as its
/// file was `read` again, and the new value of each that it changes (`null` for one that the
/// file does not say); none where none of them differs.
fn set_timecode(id: &str, now: &Facts, read: &Facts) -> Option<Set> {
    let mut changed = Map::new();
    if now.timecode != read.timecode {
        changed.insert("timecode".to_owned(), json!(read.timecode));
    }
    if now.reel != read.reel {
        changed.insert("reel".to_owned(), json!(read.reel));
    }
    if now.time_reference != read.time_reference {
        changed.insert("time_reference".to_owned(), json!(read.time_reference));
    }
    if changed.is_empty() {
        return None;
    }
    Some((
        Op::SetMediaTimecode {
            id: id.to_owned(),
            timecode: read.timecode,
            reel: read.reel.clone(),
            time_reference: read.time_reference,
        },
        changed,
    ))
}

/// What media is read again as: its path, the rate of a sequence of `CinemaDNG` (which its
/// frames may not say), and whether it is a raw still (which a DNG is only where it was taken
/// in as one).
struct Again {
    path: String,
    rate: Option<clavilux_model::Rate>,
    stills: bool,
}

impl Again {
    fn of(media: &Media) -> Again {
        let video = media.facts.video.as_ref();
        Again {
            path: media.path.clone(),
            rate: video
                .filter(|video| video.codec == clavilux_media::cinema_dng::CODEC)
                .map(|video| video.rate),
            stills: video.is_some_and(|video| video.codec == clavilux_media::raw_still::CODEC),
        }
    }
}

/// Read the file of media `id` again, as `media.import` reads it, with the state let go.
async fn read_again(engine: &Engine, id: &str, again: Again) -> Read {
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
        super::read_as(&again.path, again.rate, again.stills)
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
fn set_media(id: &str, now: &VideoFacts, read: &VideoFacts) -> Option<Set> {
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

    #[test]
    fn the_timecode_and_the_reel_of_media_are_set_as_its_file_says_them_now() {
        use clavilux_model::Timecode;
        let now = Project::sample().media[0].facts.clone();
        assert!(set_timecode("m1", &now, &now).is_none());
        let mut read = now.clone();
        read.timecode = Some(Timecode::hour(now.video.as_ref().unwrap().rate));
        read.reel = Some("A001".into());
        let (op, changed) = set_timecode("m1", &now, &read).unwrap();
        assert_eq!(
            op,
            Op::SetMediaTimecode {
                id: "m1".into(),
                timecode: read.timecode,
                reel: Some("A001".into()),
                time_reference: None,
            }
        );
        assert_eq!(
            Value::Object(changed),
            json!({"timecode": {"frame": 90000, "drop_frame": false}, "reel": "A001"})
        );
        // Both are set, whole: the one that does not differ is set to what it is, and only the
        // other is told; one that the file no longer says is told as null.
        let (op, changed) = set_timecode("m1", &read, &now).unwrap();
        assert_eq!(
            op,
            Op::SetMediaTimecode {
                id: "m1".into(),
                timecode: None,
                reel: None,
                time_reference: None,
            }
        );
        assert_eq!(
            Value::Object(changed),
            json!({"timecode": null, "reel": null})
        );
        let mut renamed = read.clone();
        renamed.reel = Some("A002".into());
        let (op, changed) = set_timecode("m1", &read, &renamed).unwrap();
        assert_eq!(
            op,
            Op::SetMediaTimecode {
                id: "m1".into(),
                timecode: read.timecode,
                reel: Some("A002".into()),
                time_reference: None,
            }
        );
        assert_eq!(Value::Object(changed), json!({"reel": "A002"}));
    }

    #[test]
    fn sound_alone_read_again_gains_the_time_reference_that_its_file_says() {
        use clavilux_model::Time;
        // Sound alone, of a recorder: probed before its time reference was read.
        let mut project = Project::sample();
        project.timelines.clear();
        project.media[0].facts.video = None;
        let now = project.media[0].facts.clone();
        let hour = Time {
            ticks: 172_800_000,
            scale: 48000,
        };
        let mut fresh = Media::clone(&project.media[0]);
        fresh.facts.time_reference = Some(hour);
        let (op, changed) = set_timecode("m1", &now, &fresh.facts).unwrap();
        assert_eq!(
            op,
            Op::SetMediaTimecode {
                id: "m1".into(),
                timecode: None,
                reel: None,
                time_reference: Some(hour),
            }
        );
        assert_eq!(
            Value::Object(changed),
            json!({"time_reference": {"ticks": 172_800_000, "scale": 48000}})
        );
        let (ops, changed) = refresh_one(&mut project, "m1", Read::Media(Box::new(fresh.clone())))
            .ok()
            .flatten()
            .unwrap();
        assert!(matches!(ops.as_slice(), [Op::SetMediaTimecode { .. }]));
        assert_eq!(
            Value::Object(changed),
            json!({"time_reference": {"ticks": 172_800_000, "scale": 48000}})
        );
        // The copy has it, and read again nothing differs.
        assert_eq!(project.media[0].facts.time_reference, Some(hour));
        assert!(
            refresh_one(&mut project, "m1", Read::Media(Box::new(fresh.clone())))
                .ok()
                .flatten()
                .is_none()
        );
        // A file that says it no more: it is taken away, and told as null; the reel that it
        // says now is set with it.
        fresh.facts.time_reference = None;
        fresh.facts.reel = Some("SOUND 12".into());
        let (_, changed) = refresh_one(&mut project, "m1", Read::Media(Box::new(fresh)))
            .ok()
            .flatten()
            .unwrap();
        assert_eq!(
            Value::Object(changed),
            json!({"time_reference": null, "reel": "SOUND 12"})
        );
        assert_eq!(project.media[0].facts.time_reference, None);
    }

    #[test]
    fn media_read_again_gains_its_timecode_and_its_reel_beside_what_differs_of_its_picture() {
        use clavilux_model::Timecode;
        let mut project = Project::sample();
        let mut fresh = Media::clone(&project.media[0]);
        fresh.facts.timecode = Some(Timecode {
            frame: 107_000,
            drop_frame: false,
        });
        fresh.facts.reel = Some("A001".into());
        fresh.facts.video.as_mut().unwrap().rotation = 90;
        let (ops, changed) = refresh_one(&mut project, "m1", Read::Media(Box::new(fresh.clone())))
            .ok()
            .flatten()
            .unwrap();
        assert!(matches!(
            ops.as_slice(),
            [Op::SetMedia { .. }, Op::SetMediaTimecode { .. }]
        ));
        assert_eq!(
            Value::Object(changed),
            json!({
                "rotation": 90,
                "timecode": {"frame": 107_000, "drop_frame": false},
                "reel": "A001",
            })
        );
        // The copy that the next is tried on has them, and read again nothing differs.
        assert_eq!(project.media[0].facts, fresh.facts);
        assert!(
            refresh_one(&mut project, "m1", Read::Media(Box::new(fresh)))
                .ok()
                .flatten()
                .is_none()
        );
        // Sound alone has no picture to read again, and gains the name of its reel.
        let mut sound = Project::sample();
        sound.timelines.clear();
        sound.media[0].facts.video = None;
        let mut fresh = Media::clone(&sound.media[0]);
        fresh.facts.reel = Some("SOUND 12".into());
        let (ops, changed) = refresh_one(&mut sound, "m1", Read::Media(Box::new(fresh)))
            .ok()
            .flatten()
            .unwrap();
        assert!(matches!(ops.as_slice(), [Op::SetMediaTimecode { .. }]));
        assert_eq!(Value::Object(changed), json!({"reel": "SOUND 12"}));
        // A timecode that the model refuses fails the media, and leaves the copy as it was.
        let mut project = Project::sample();
        let before = project.clone();
        let mut fresh = Media::clone(&project.media[0]);
        fresh.facts.timecode = Some(Timecode {
            frame: 0,
            drop_frame: true,
        });
        fresh.facts.video.as_mut().unwrap().rotation = 90;
        let failed = refresh_one(&mut project, "m1", Read::Media(Box::new(fresh)))
            .err()
            .unwrap();
        assert_eq!(failed.reason, "refused");
        assert_eq!(project, before);
    }
}
