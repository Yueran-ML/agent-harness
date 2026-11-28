//! `project.summary`, `timeline.clips` and `media.list`: a project in short, and its clips and
//! its media a page at a time, for a client that does not keep the project whole (the agent,
//! whose `video_info` tells a large project by an overview and by pages).
//!
//! `project.get` of a film is hundreds of megabytes; these answer with an amount that does not
//! grow with the clips and the media of the project (the summary grows with its timelines, its
//! tracks and its bins only), and a page holds [`MOST`] rows at most. The project is read by the
//! pointer that it is shared by, taken with its revision while the state is locked and read once
//! the state is let go: nothing of it is copied, and only the rows of a page are written as
//! JSON. Nothing of the project changes.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use columbina_model::project::{Media, Project, Timeline, Track, TrackKind};
use columbina_model::Shared;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

use super::{Connection, Engine, Reply};
use crate::rpc::{self, Fault};

/// The rows of a page at most, and of a page whose `limit` is left out.
pub(super) const MOST: usize = 200;

/// Whether a method is one of this module.
pub(super) fn is_method(method: &str) -> bool {
    matches!(method, "project.summary" | "timeline.clips" | "media.list")
}

/// The params of `timeline.clips`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clips {
    timeline: String,
    track: Option<String>,
    range: Option<Frames>,
    search: Option<String>,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

/// Frames of a timeline, `from` and up to `to`, which is not one of them.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frames {
    from: i64,
    to: i64,
}

/// The params of `media.list`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    bin: Option<String>,
    search: Option<String>,
    /// A smart bin, or an automatic collection, whose members alone are listed.
    smart_bin: Option<String>,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

/// A kind of track as the project writes it.
fn kind_name(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "video",
        TrackKind::Audio => "audio",
        TrackKind::Subtitle => "subtitle",
    }
}

/// The first frame and the frame after the last of what starts and ends at `spans`, or none
/// where there is nothing.
fn extent(spans: impl Iterator<Item = (i64, i64)>) -> Option<(i64, i64)> {
    spans.fold(None, |extent: Option<(i64, i64)>, (start, end)| {
        Some(extent.map_or((start, end), |(from, to)| (from.min(start), to.max(end))))
    })
}

/// A track in short: how many clips it has, or cues if it is of subtitles, and the frames that
/// they lie within; `enabled` only where it is not, and `locked` only where it is.
fn track_row(track: &Track) -> Value {
    let subtitle = track.kind == TrackKind::Subtitle;
    let (count, within) = if subtitle {
        let spans = track
            .cues
            .iter()
            .map(|cue| (cue.start, cue.start.saturating_add(cue.length)));
        (track.cues.len(), extent(spans))
    } else {
        let spans = track.clips.iter().map(|clip| (clip.start, clip.end()));
        (track.clips.len(), extent(spans))
    };
    let mut row = Map::new();
    row.insert("id".to_owned(), json!(track.id));
    row.insert("kind".to_owned(), json!(kind_name(track.kind)));
    row.insert("name".to_owned(), json!(track.name));
    let counted = if subtitle { "cues" } else { "clips" };
    row.insert(counted.to_owned(), json!(count));
    if let Some((from, to)) = within {
        row.insert("from".to_owned(), json!(from));
        row.insert("to".to_owned(), json!(to));
    }
    if !track.enabled {
        row.insert("enabled".to_owned(), json!(false));
    }
    if track.locked {
        row.insert("locked".to_owned(), json!(true));
    }
    Value::Object(row)
}

/// A timeline in short, with its tracks in short: `frames` is how long it lasts, `markers` how
/// many markers it has of its own, and `start_timecode` is there only where the project writes
/// it; `multicam`, the bin and the names of the angles of a multicam clip, only on one.
fn timeline_row(timeline: &Timeline, tracks: Vec<Value>) -> Value {
    let mut row = Map::new();
    row.insert("id".to_owned(), json!(timeline.id));
    row.insert("name".to_owned(), json!(timeline.name));
    row.insert("rate".to_owned(), json!(timeline.rate));
    row.insert("width".to_owned(), json!(timeline.width));
    row.insert("height".to_owned(), json!(timeline.height));
    row.insert(
        "frames".to_owned(),
        json!(columbina_model::resolve::duration(timeline)),
    );
    if !timeline.start_timecode.is_zero() {
        row.insert("start_timecode".to_owned(), json!(timeline.start_timecode));
    }
    row.insert("markers".to_owned(), json!(timeline.markers.len()));
    if let Some(multicam) = &timeline.multicam {
        let names: Vec<&str> = multicam.angles.iter().map(|a| a.name.as_str()).collect();
        let shown = json!({"bin": multicam.bin, "angles": names});
        row.insert("multicam".to_owned(), shown);
    }
    row.insert("tracks".to_owned(), Value::Array(tracks));
    Value::Object(row)
}

/// The bins of a project as it writes them, each with how many media and how many bins are
/// directly in it.
fn bin_rows(project: &Project) -> Vec<Value> {
    let mut media: HashMap<&str, usize> = HashMap::new();
    for item in &project.media {
        if let Some(bin) = &item.bin {
            *media.entry(bin.as_str()).or_default() += 1;
        }
    }
    let mut inner: HashMap<&str, usize> = HashMap::new();
    for bin in &project.bins {
        if let Some(parent) = &bin.parent {
            *inner.entry(parent.as_str()).or_default() += 1;
        }
    }
    project
        .bins
        .iter()
        .map(|bin| {
            json!({
                "id": bin.id,
                "name": bin.name,
                "parent": bin.parent,
                "media": media.get(bin.id.as_str()).copied().unwrap_or(0),
                "bins": inner.get(bin.id.as_str()).copied().unwrap_or(0),
            })
        })
        .collect()
}

/// `project.summary`: what the project holds, counted, and its timelines, its tracks and its
/// bins in short. `markers` counts those of the timelines and those of their clips.
fn summary(revision: u64, project: &Project) -> Value {
    let mut tracks: BTreeMap<&'static str, usize> = BTreeMap::new();
    let (mut clips, mut cues, mut markers) = (0_usize, 0_usize, 0_usize);
    let mut timelines = Vec::with_capacity(project.timelines.len());
    for timeline in &project.timelines {
        markers += timeline.markers.len();
        let mut rows = Vec::with_capacity(timeline.tracks.len());
        for track in &timeline.tracks {
            *tracks.entry(kind_name(track.kind)).or_default() += 1;
            if track.kind == TrackKind::Subtitle {
                cues += track.cues.len();
            } else {
                clips += track.clips.len();
                markers += track
                    .clips
                    .iter()
                    .map(|clip| clip.markers.len())
                    .sum::<usize>();
            }
            rows.push(track_row(track));
        }
        timelines.push(timeline_row(timeline, rows));
    }
    let outside = project
        .media
        .iter()
        .filter(|item| item.bin.is_none())
        .count();
    json!({
        "revision": revision,
        "counts": {
            "timelines": project.timelines.len(),
            "tracks": tracks,
            "clips": clips,
            "cues": cues,
            "media": project.media.len(),
            "bins": project.bins.len(),
            "markers": markers,
            "groups": project.groups.len(),
        },
        "timelines": timelines,
        "bins": bin_rows(project),
        "media_outside_bins": outside,
    })
}

/// The text that names are looked for, in lower case and without the space around it; none
/// where no search is asked for.
fn needle(search: Option<&str>) -> Result<Option<String>, Fault> {
    let Some(search) = search else {
        return Ok(None);
    };
    let text = search.trim();
    if text.is_empty() {
        return Err(Fault::params(
            "search is some text of a name; leave it out to list every item",
        ));
    }
    Ok(Some(text.to_lowercase()))
}

/// Whether one of the names holds the text looked for, whatever its case; all, with none.
fn holds(needle: Option<&str>, names: &[Option<&str>]) -> bool {
    needle.is_none_or(|needle| {
        names
            .iter()
            .flatten()
            .any(|name| name.to_lowercase().contains(needle))
    })
}

/// The rows of a page: how many items there are in all, and those from `offset`, `limit` of
/// them at most, each written by `write`. Only the items of the page are written.
fn paged<T>(
    found: impl Iterator<Item = T>,
    offset: usize,
    limit: Option<usize>,
    write: impl Fn(T) -> Value,
) -> (usize, Vec<Value>) {
    let limit = limit.unwrap_or(MOST).min(MOST);
    let mut total = 0_usize;
    let mut rows = Vec::new();
    for one in found {
        if total >= offset && rows.len() < limit {
            rows.push(write(one));
        }
        total += 1;
    }
    (total, rows)
}

/// A clip, a cue or media as the project writes it, with the id of its `track` where it is on
/// one.
fn written<T: Serialize>(row: &T, track: Option<&str>) -> Value {
    let mut value = serde_json::to_value(row).expect("what a project holds is written as JSON");
    if let (Value::Object(fields), Some(track)) = (&mut value, track) {
        fields.insert("track".to_owned(), json!(track));
    }
    value
}

/// What `timeline.clips` finds on a track: a clip or a cue.
#[derive(Clone, Copy)]
struct Found<'a> {
    track: &'a Track,
    /// Its place among the clips of its track, or among the cues of a track of subtitles.
    at: usize,
}

impl Found<'_> {
    /// Its first frame and the frame after its last.
    fn span(self) -> (i64, i64) {
        if self.track.kind == TrackKind::Subtitle {
            let cue = &self.track.cues[self.at];
            (cue.start, cue.start.saturating_add(cue.length))
        } else {
            let clip = &self.track.clips[self.at];
            (clip.start, clip.end())
        }
    }

    /// Whether its own name, the name of its media, or its text (a cue's) holds `needle`.
    fn named(self, needle: Option<&str>, media: &HashMap<&str, &str>) -> bool {
        if self.track.kind == TrackKind::Subtitle {
            return holds(needle, &[Some(self.track.cues[self.at].text.as_str())]);
        }
        let clip = &self.track.clips[self.at];
        let of_media = clip.media().and_then(|id| media.get(id.as_str()).copied());
        holds(needle, &[clip.name.as_deref(), of_media])
    }

    /// It as the project writes it, with its track.
    fn row(self) -> Value {
        let track = Some(self.track.id.as_str());
        if self.track.kind == TrackKind::Subtitle {
            written(&self.track.cues[self.at], track)
        } else {
            written(&self.track.clips[self.at], track)
        }
    }
}

/// How many clips a track holds, or cues if it is of subtitles.
fn held(track: &Track) -> usize {
    if track.kind == TrackKind::Subtitle {
        track.cues.len()
    } else {
        track.clips.len()
    }
}

/// `timeline.clips`: the clips and the cues of one timeline that are asked for, in the order of
/// its tracks and within a track as the project holds them, so that each is on one page only.
fn clips(revision: u64, project: &Project, asked: &Clips) -> Result<Value, Fault> {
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
    if let Some(track) = &asked.track {
        if !timeline.tracks.iter().any(|found| &found.id == track) {
            return Err(Fault::params(format!(
                "there is no track {track} on timeline {}",
                timeline.id
            ))
            .with_data(json!({"reason": "missing", "timeline": timeline.id, "track": track})));
        }
    }
    if let Some(range) = asked.range {
        if range.from < 0 || range.to <= range.from {
            return Err(Fault::params(
                "range is timeline frames {from, to}: from 0 or more, and to greater than from",
            ));
        }
    }
    let needle = needle(asked.search.as_deref())?;
    // The names of the media are looked up only where names are looked for.
    let media: HashMap<&str, &str> = if needle.is_some() {
        project
            .media
            .iter()
            .map(|item| (item.id.as_str(), item.name.as_str()))
            .collect()
    } else {
        HashMap::new()
    };
    let found = timeline
        .tracks
        .iter()
        .filter(|track| asked.track.as_ref().is_none_or(|id| &track.id == id))
        .flat_map(|track| (0..held(track)).map(move |at| Found { track, at }))
        .filter(|found| {
            asked.range.is_none_or(|range| {
                let (start, end) = found.span();
                start < range.to && end > range.from
            })
        })
        .filter(|found| found.named(needle.as_deref(), &media));
    let (total, rows) = paged(found, asked.offset, asked.limit, Found::row);
    Ok(json!({"revision": revision, "total": total, "clips": rows}))
}

/// `media.list`: the media of the project that is asked for, in the order of the project.
/// `bin` leaves the media directly in that bin, `root` the media in none; `members`, where a
/// smart bin is asked for, the media that it holds.
fn media(
    revision: u64,
    project: &Project,
    asked: &Listed,
    members: Option<&BTreeSet<String>>,
) -> Result<Value, Fault> {
    let bin = asked.bin.as_deref();
    if let Some(bin) = bin.filter(|bin| *bin != "root") {
        if !project.bins.iter().any(|found| found.id == bin) {
            return Err(Fault::params(format!(
                "there is no bin {bin} in the project; root is the media in no bin"
            ))
            .with_data(json!({"reason": "missing", "bin": bin})));
        }
    }
    let needle = needle(asked.search.as_deref())?;
    let found = project
        .media
        .iter()
        .filter(|item| bin.is_none_or(|bin| item.bin.as_deref().unwrap_or("root") == bin))
        .filter(|item| members.is_none_or(|members| members.contains(&item.id)))
        .filter(|item| {
            holds(
                needle.as_deref(),
                &[Some(item.name.as_str()), Some(item.path.as_str())],
            )
        });
    let (total, rows) = paged(found, asked.offset, asked.limit, |item: &Shared<Media>| {
        written::<Media>(item, None)
    });
    Ok(json!({"revision": revision, "total": total, "media": rows}))
}

/// `project.summary`, `timeline.clips` and `media.list`.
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
    let answer = match method {
        "project.summary" => {
            rpc::no_params(method, params)?;
            summary(revision, &project)
        }
        "timeline.clips" => {
            let takes = r#"{"timeline": "t1", "track"?: "V1", "range"?: {"from": 0, "to": 250}, "search"?: "text", "offset"?: 0, "limit"?: 200}"#;
            let asked: Clips = rpc::params(method, takes, params)?;
            clips(revision, &project, &asked)?
        }
        _ => {
            let takes = r#"{"bin"?: "b1" or "root", "search"?: "text", "smart_bin"?: "f1", "offset"?: 0, "limit"?: 200} (optional)"#;
            let asked: Listed = if params.is_some_and(|params| params.get().trim() != "null") {
                rpc::params(method, takes, params)?
            } else {
                Listed::default()
            };
            // The members of a smart bin are worked out by the engine (video spec §13.3), on a
            // thread of their own: its rules may read the transcripts of media.
            let members = if let Some(bin) = &asked.smart_bin {
                let pixels = std::sync::Arc::clone(engine.pixels());
                let project = std::sync::Arc::clone(&project);
                Some(crate::video_ai::edit::bins::members_of(project, pixels, bin.clone()).await?)
            } else {
                None
            };
            media(revision, &project, &asked, members.as_ref())?
        }
    };
    Ok(match connection.queue(rpc::result_line(id, &answer)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_counts_every_item_and_writes_only_those_from_its_offset_up_to_its_limit() {
        let (total, rows) = paged(0..10, 3, Some(4), |one| json!(one));
        assert_eq!(total, 10);
        assert_eq!(rows, [json!(3), json!(4), json!(5), json!(6)]);
        let (total, rows) = paged(0..10, 12, Some(4), |one| json!(one));
        assert_eq!((total, rows), (10, Vec::new()));
        let (total, rows) = paged(0..MOST + 50, 0, Some(MOST + 50), |one| json!(one));
        assert_eq!((total, rows.len()), (MOST + 50, MOST));
        let (total, rows) = paged(0..MOST + 50, 0, None, |one| json!(one));
        assert_eq!((total, rows.len()), (MOST + 50, MOST));
    }

    #[test]
    fn a_search_is_trimmed_and_of_no_case_and_one_of_nothing_is_refused() {
        assert_eq!(needle(None), Ok(None));
        assert_eq!(needle(Some("  Reel ")), Ok(Some("reel".to_owned())));
        assert_eq!(needle(Some("  ")).unwrap_err().code, rpc::INVALID_PARAMS);
        assert!(holds(None, &[None]));
        assert!(holds(Some("reel"), &[None, Some("A REEL of film")]));
        assert!(!holds(Some("reel"), &[None, Some("real")]));
    }

    #[test]
    fn the_summary_of_the_sample_counts_what_the_sample_holds() {
        let project = Project::sample();
        let told = summary(7, &project);
        assert_eq!(told["revision"], 7);
        assert_eq!(told["counts"]["timelines"], project.timelines.len());
        assert_eq!(told["counts"]["media"], project.media.len());
        let clips: usize = project
            .timelines
            .iter()
            .flat_map(|timeline| &timeline.tracks)
            .map(|track| track.clips.len())
            .sum();
        assert_eq!(told["counts"]["clips"], clips);
        let rows = told["timelines"].as_array().unwrap();
        assert_eq!(rows.len(), project.timelines.len());
        assert_eq!(
            rows[0]["tracks"].as_array().unwrap().len(),
            project.timelines[0].tracks.len()
        );
    }

    #[test]
    fn a_list_of_the_media_of_a_smart_bin_holds_its_members_alone_in_the_order_of_the_project() {
        let mut project = Project::sample();
        let mut other = (*project.media[0]).clone();
        other.id = "m2".to_owned();
        project.media.push(Shared::new(other.clone()));
        other.id = "m3".to_owned();
        project.media.push(Shared::new(other));
        let asked = Listed {
            smart_bin: Some("f1".to_owned()),
            ..Listed::default()
        };
        let members: BTreeSet<String> = ["m3".to_owned(), "m1".to_owned()].into();
        let told = media(4, &project, &asked, Some(&members)).unwrap();
        let ids: Vec<&str> = told["media"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["m1", "m3"]);
        assert_eq!(told["total"], 2);
        let none = media(4, &project, &asked, Some(&BTreeSet::new())).unwrap();
        assert_eq!(none["total"], 0);
        let all = media(4, &project, &Listed::default(), None).unwrap();
        assert_eq!(all["total"], 3);
    }
}
