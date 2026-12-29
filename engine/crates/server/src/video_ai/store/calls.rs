//! `video.cache`, `video.cache.clear` and `video.series` (video spec §6.2): what the derived cache
//! of the project holds, by kind; its series deleted, by kind and by media; and the runs held of
//! each series that a job would make, without running it. The page never makes a key: the
//! server asks the kind's file (`series_ids`, §7.9), which alone knows its settings.
//!
//! Each is answered off the engine's tasks (the cache's files are listed and deleted there), from
//! the project as it is when it is asked.

use clavilux_model::Project;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::room::{Stores, ROOM};
use super::series::SERIES_KINDS;
use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Kind, Reply};
use crate::video_ai::VideoParts;

/// Whether `method` is one of this module's.
pub fn is_method(method: &str) -> bool {
    matches!(method, "video.cache" | "video.cache.clear" | "video.series")
}

/// The params of `video.cache.clear`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Clearing {
    /// The kind of series (§6.3); every kind where none.
    #[serde(default)]
    kind: Option<String>,
    /// The id of the media; every media where none.
    #[serde(default)]
    media: Option<String>,
}

/// The params of `video.series`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// What `video.job` would be asked: the job, its `kind` among its fields.
    job: Value,
}

/// `video.cache`, `video.cache.clear` and `video.series`.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    _kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let parts = engine.video_parts();
    let project = session::snapshot(engine).await;
    let method_owned = method.to_owned();
    let params_owned: Option<Box<RawValue>> = params.map(ToOwned::to_owned);
    let answered = tokio::task::spawn_blocking(move || {
        answer(&parts, &project, &method_owned, params_owned.as_deref())
    })
    .await
    .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?;
    let answered = answered?;
    Ok(match connection.queue(rpc::result_line(id, &answered)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// What a method of this module answers, worked out apart from the runtime.
fn answer(
    parts: &VideoParts,
    project: &Project,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Value, Fault> {
    match method {
        "video.cache" => {
            rpc::no_params(method, params)?;
            Ok(usage(&parts.stores))
        }
        "video.cache.clear" => clear(&parts.stores, project, params),
        _ => held(parts, project, params),
    }
}

/// What `video.cache` answers: `{bytes, room, kinds: [{kind, bytes, series}]}`.
fn usage(stores: &Stores) -> Value {
    let kinds: Vec<Value> = stores
        .kinds()
        .into_iter()
        .map(|used| json!({ "kind": used.kind, "bytes": used.bytes, "series": used.series }))
        .collect();
    json!({ "bytes": stores.bytes(), "room": ROOM, "kinds": kinds })
}

/// `video.cache.clear {kind?, media?}`: the series of a kind, of a media, or all, deleted;
/// `{bytes}`, what was.
fn clear(stores: &Stores, project: &Project, params: Option<&RawValue>) -> Result<Value, Fault> {
    let asked: Clearing = if params.is_some_and(|params| params.get().trim() != "null") {
        rpc::params(
            "video.cache.clear",
            r#"{"kind"?: "depth", "media"?: "m1"}"#,
            params,
        )?
    } else {
        Clearing::default()
    };
    let kind = kind_of(asked.kind.as_deref())?;
    let digest = asked
        .media
        .as_deref()
        .map(|media| digest_of(project, media))
        .transpose()?;
    let (bytes, skipped) = stores
        .clear_available(kind, digest.as_deref())
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?;
    Ok(json!({ "bytes": bytes, "skipped": skipped }))
}

/// The kind of series asked for, where it is one (§6.3).
///
/// # Errors
/// It is no kind of series (`-32602`, `kind`).
fn kind_of(kind: Option<&str>) -> Result<Option<&str>, Fault> {
    match kind {
        Some(kind) if !SERIES_KINDS.contains(&kind) => Err(Fault::params(format!(
            "there is no series of kind {kind}: the kinds are {}",
            SERIES_KINDS.join(", ")
        ))
        .with_data(json!({ "reason": "kind" }))),
        _ => Ok(kind),
    }
}

/// The identity digest of the media `media` of `project`, which names its series.
///
/// # Errors
/// The project has no such media (`-32602`, `media`).
fn digest_of(project: &Project, media: &str) -> Result<String, Fault> {
    project
        .media
        .iter()
        .find(|found| found.id == media)
        .map(|found| found.identity.digest.clone())
        .ok_or_else(|| {
            Fault::params(format!("there is no media {media}"))
                .with_data(json!({ "reason": "media" }))
        })
}

/// `video.series {job}`: `{series: [{media, done: [[first, last], …]}]}`, the runs held of each
/// series that a job of those fields makes; none of a kind that makes no series.
fn held(parts: &VideoParts, project: &Project, params: Option<&RawValue>) -> Result<Value, Fault> {
    let asked: Asked = rpc::params("video.series", r#"{"job": {"kind": "depth", ...}}"#, params)?;
    if !asked.job.is_object() {
        return Err(Fault::params(
            "the job of video.series is an object of the fields of video.job, its kind among them",
        )
        .with_data(json!({ "reason": "job_kind" })));
    }
    let made = crate::video_ai::jobs::series_of_kind(parts, project, &asked.job)?;
    let series: Vec<Value> = made
        .iter()
        .map(|(media, id)| json!({ "media": media, "done": parts.stores.done_of(id).runs() }))
        .collect();
    Ok(json!({ "series": series }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_ai::store::{Encoding, Series, SeriesId};

    #[test]
    fn a_kind_of_series_is_taken_and_one_that_is_none_refused() {
        assert_eq!(kind_of(Some("depth")).map_err(|_| ()), Ok(Some("depth")));
        assert_eq!(kind_of(None).map_err(|_| ()), Ok(None));
        let refused = kind_of(Some("../render")).unwrap_err();
        assert_eq!(refused.code, rpc::INVALID_PARAMS);
        assert_eq!(refused.data, Some(json!({ "reason": "kind" })));
    }

    #[test]
    fn a_media_is_named_by_its_identity_digest_and_one_not_in_the_project_refused() {
        let project = Project::sample();
        assert_eq!(digest_of(&project, "m1").unwrap(), "0".repeat(64));
        let refused = digest_of(&project, "m9").unwrap_err();
        assert_eq!(refused.data, Some(json!({ "reason": "media" })));
    }

    #[test]
    fn the_cache_tells_its_bytes_its_room_and_each_kind_held() {
        let stores = Stores::in_memory();
        let told = usage(&stores);
        assert_eq!(told["bytes"], 0);
        assert_eq!(told["room"], ROOM);
        assert_eq!(told["kinds"], json!([]));
    }

    /// Params of a method, as a request carries them.
    fn params(text: &str) -> Box<RawValue> {
        RawValue::from_string(text.to_owned()).unwrap()
    }

    #[test]
    fn clearing_without_params_clears_everything_and_refuses_what_it_does_not_know() {
        let stores = Stores::in_memory();
        let project = Project::sample();
        assert_eq!(
            clear(&stores, &project, None).unwrap(),
            json!({ "bytes": 0, "skipped": 0 })
        );
        for refused in [
            r#"{"what": "all"}"#,
            r#"{"kind": "render"}"#,
            r#"{"media": "m9"}"#,
        ] {
            let asked = params(refused);
            assert_eq!(
                clear(&stores, &project, Some(&*asked))
                    .map_err(|fault| fault.code)
                    .unwrap_err(),
                rpc::INVALID_PARAMS,
                "{refused}"
            );
        }
    }

    #[test]
    fn clearing_a_kind_of_a_media_deletes_its_series_by_the_identity_of_the_media() {
        let stores = Stores::in_memory();
        let project = Project::sample();
        let of_m1 = SeriesId::new("depth", &"0".repeat(64), json!({"quality": "faster"}));
        let of_other = SeriesId::new("depth", &"1".repeat(64), json!({"quality": "faster"}));
        for id in [&of_m1, &of_other] {
            let series = Series::open(&stores, id, 1, Encoding::Raw).unwrap();
            series.put(0, &[7; 100]).unwrap();
        }
        let asked = params(r#"{"kind": "depth", "media": "m1"}"#);
        let cleared = clear(&stores, &project, Some(&*asked)).unwrap();
        assert_ne!(cleared["bytes"], 0);
        assert_eq!(stores.done_of(&of_m1).runs(), [] as [[i64; 2]; 0]);
        assert_eq!(stores.done_of(&of_other).runs(), [[0, 0]]);
        let told = usage(&stores);
        assert_eq!(told["kinds"][0]["kind"], "depth");
        assert_eq!(told["kinds"][0]["series"], 1);
    }
}
