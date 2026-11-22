//! `timeline.sync_bin`: what the Sync Bin of the Cut page shows (Reference Manual 20,
//! pp. 572–575), the media of the pool in sync by their source timecode with the clip under the
//! playhead, each with its frame there ([`columbina_model::sync_bin`]).
//!
//! The answer is bounded: it counts every medium in sync and writes [`MOST`] at most, or
//! `limit`. The project is read by the pointer that it is shared by, taken with its revision
//! while the state is locked and read once the state is let go. Nothing of the project changes.

use columbina_model::project::{Project, Timeline};
use columbina_model::sync_bin::{reference, synced, Coded, NoReference, Reference};
use columbina_model::Time;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

use super::{Connection, Engine, Reply};
use crate::rpc::{self, Fault};

/// The media of an answer at most, and of one whose `limit` is left out.
pub(super) const MOST: usize = 100;

/// Whether a method is one of this module.
pub(super) fn is_method(method: &str) -> bool {
    method == "timeline.sync_bin"
}

/// The params of `timeline.sync_bin`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    timeline: String,
    at: i64,
    limit: Option<usize>,
}

/// The clip under the playhead as the answer writes it.
fn reference_row(timeline: &Timeline, under: &Reference) -> Value {
    json!({
        "track": timeline.tracks.get(under.track).map(|track| track.id.clone()),
        "clip": under.clip,
        "media": under.media,
        "timecode": {"frame": under.stamp.number, "nominal": under.stamp.nominal},
    })
}

/// What the Sync Bin shows at frame `at` of the timeline asked for.
fn answer(revision: u64, project: &Project, asked: &Asked) -> Result<Value, Fault> {
    let timeline = project
        .timelines
        .iter()
        .find(|timeline| timeline.id == asked.timeline)
        .ok_or_else(|| {
            Fault::params(format!(
                "there is no timeline {} in the project",
                asked.timeline
            ))
            .with_data(json!({"reason": "missing", "timeline": asked.timeline}))
        })?;
    let under = match reference(project, timeline, asked.at) {
        Ok(under) => under,
        Err(why) => {
            let (why, of) = match why {
                NoReference::NothingAt => ("nothing_at", None),
                NoReference::NoTimecode(of) => ("no_timecode", Some(of)),
            };
            return Ok(json!({
                "revision": revision, "reference": null, "why": why, "of": of,
                "total": 0, "media": [],
            }));
        }
    };
    let found = synced(project, &under);
    let most = asked.limit.unwrap_or(MOST).min(MOST);
    let rows: Vec<Value> = found
        .iter()
        .take(most)
        .map(|one| {
            let mut row = Map::new();
            row.insert("media".to_owned(), json!(one.media.id));
            row.insert("name".to_owned(), json!(one.media.name));
            row.insert("frame".to_owned(), json!(one.frame));
            if let Some(coded) = Coded::of(one.media) {
                let at = Time {
                    ticks: coded.tick_of(one.frame),
                    scale: coded.duration.scale,
                };
                row.insert("at".to_owned(), json!(at));
            }
            if let Some(camera) = &one.media.slate.camera {
                row.insert("camera".to_owned(), json!(camera));
            }
            if let Some(angle) = &one.media.slate.angle {
                row.insert("angle".to_owned(), json!(angle));
            }
            if one.current {
                row.insert("current".to_owned(), json!(true));
            }
            Value::Object(row)
        })
        .collect();
    Ok(json!({
        "revision": revision,
        "reference": reference_row(timeline, &under),
        "total": found.len(),
        "media": rows,
    }))
}

/// `timeline.sync_bin`.
pub(super) async fn call(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    // The revision and the project that is at it are taken together; the project is read once
    // the state is let go, by its pointer.
    let (revision, project) = {
        let state = engine.state.lock().await;
        (state.history.revision(), state.history.snapshot())
    };
    let takes = r#"{"timeline": "t1", "at": 120, "limit"?: 100}"#;
    let asked: Asked = rpc::params(method, takes, params)?;
    let answer = answer(revision, &project, &asked)?;
    Ok(match connection.queue(rpc::result_line(id, &answer)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use columbina_model::Timecode;

    /// The sample, its m1 at `01:00:00:00`, with m2 like it 25 frames later on the clock, of
    /// camera `B`.
    fn coded() -> Project {
        let mut project = Project::sample();
        project.media[0].facts.timecode = Some(Timecode {
            frame: 90_000,
            drop_frame: false,
        });
        let mut other = project.media[0].clone();
        other.id = "m2".into();
        other.name = "angle.mp4".into();
        other.path = "C:/media/angle.mp4".into();
        other.slate.camera = Some("B".into());
        other.facts.timecode = Some(Timecode {
            frame: 90_025,
            drop_frame: false,
        });
        project.media.push(other);
        project
    }

    fn asked(at: i64, limit: Option<usize>) -> Asked {
        Asked {
            timeline: "t1".into(),
            at,
            limit,
        }
    }

    #[test]
    fn the_sync_bin_lists_the_media_in_sync_with_their_frames_and_the_clip_under_the_playhead() {
        let told = answer(3, &coded(), &asked(40, None)).unwrap();
        assert_eq!(told["revision"], 3);
        assert_eq!(told["reference"]["clip"], "c1");
        assert_eq!(told["reference"]["track"], "V1");
        assert_eq!(told["total"], 2);
        let media = told["media"].as_array().unwrap();
        // Camera B is before m1, which has no camera; m2 began 25 frames after m1.
        assert_eq!(media[0]["media"], "m2");
        assert_eq!(media[0]["frame"], 15);
        assert_eq!(media[0]["camera"], "B");
        assert_eq!(media[1]["media"], "m1");
        assert_eq!(media[1]["frame"], 40);
        assert_eq!(media[1]["current"], true);
        assert_eq!(media[0].get("current"), None);
    }

    #[test]
    fn the_sync_bin_says_why_it_has_no_clip_to_follow_and_is_bounded() {
        let told = answer(1, &coded(), &asked(500, None)).unwrap();
        assert_eq!(told["reference"], Value::Null);
        assert_eq!(told["why"], "nothing_at");
        let told = answer(1, &Project::sample(), &asked(40, None)).unwrap();
        assert_eq!(told["why"], "no_timecode");
        assert_eq!(told["of"], "m1");
        let told = answer(1, &coded(), &asked(40, Some(1))).unwrap();
        assert_eq!(told["total"], 2);
        assert_eq!(told["media"].as_array().map(Vec::len), Some(1));
        let missing = answer(
            1,
            &coded(),
            &Asked {
                timeline: "t9".into(),
                at: 0,
                limit: None,
            },
        );
        assert_eq!(missing.unwrap_err().code, rpc::INVALID_PARAMS);
    }
}
