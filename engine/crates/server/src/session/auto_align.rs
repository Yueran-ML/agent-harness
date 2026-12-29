//! `timeline.auto_align`: Auto Align Clips (Reference Manual 20, pp. 809–810). Clips of a
//! timeline, at most one on a track, are moved by whole frames so that each runs in step with
//! the one whose track comes first: by the timecode of their sources, at once, or by the sound
//! of their media, as a job ([`super::sync_job`]). The moves are one transaction, one step of
//! undo; a clip that cannot be aligned stays where it is, told with why.

use std::collections::HashSet;
use std::time::Instant;

use clavilux_model::project::{Clip, Media, Timeline};
use clavilux_model::{Change, Edit, Project, Speed, Time};
use clavilux_sync::{by_timecode, flicks_of, Alignment, Clock, Outcome, Pair, Reason, FLICKS};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::sync_job::{self, Teller, Unsynced};
use super::{tell_when_due, Connection, Engine, Kind, PreparedResult, Reply, WorkedOutError};
use crate::rpc::{self, Fault};

/// What `timeline.auto_align` takes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Align {
    timeline: String,
    clips: Vec<String>,
    by: By,
    #[serde(default)]
    revision: Option<u64>,
}

/// What the clips are aligned by.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum By {
    Timecode,
    Waveform,
}

/// How `timeline.auto_align` is called, as an error says it.
const TAKES: &str =
    r#"{"timeline": "t1", "clips": ["c1", "c2"], "by": "timecode" | "waveform", "revision"?: 12}"#;

/// The most clips aligned at once (we decide).
const MOST_CLIPS: usize = 64;

/// A clip asked to be aligned, as it is: the first is the reference.
#[derive(Clone, Debug)]
struct Asked {
    earliest: i64,
    id: String,
    start: i64,
    length: i64,
    /// Where it starts in its media.
    source_in: Time,
    link: Option<String>,
    /// Its media, at its place in the list of media read; none where it cannot be aligned.
    media: Option<usize>,
    /// Why it cannot be aligned, where it cannot.
    why: Option<&'static str>,
}

/// The clips asked of `timeline`, the reference first (the clip whose track comes first), and
/// the media that they are cut from, each once.
///
/// # Errors
/// A clip that the timeline does not have, or two on one track.
fn asked_of(
    project: &Project,
    timeline: &Timeline,
    clips: &[String],
) -> Result<(Vec<Asked>, Vec<Media>), Fault> {
    let mut found: Vec<(usize, &Clip)> = Vec::with_capacity(clips.len());
    for wanted in clips {
        let place = timeline.tracks.iter().enumerate().find_map(|(at, track)| {
            track
                .clips
                .iter()
                .find(|clip| clip.id == *wanted)
                .map(|clip| (at, &**clip))
        });
        let Some((track, clip)) = place else {
            let fault = Fault::params(format!("there is no clip {wanted} on the timeline"));
            return Err(fault.with_data(json!({"reason": "missing", "clip": wanted})));
        };
        if found.iter().any(|(other, _)| *other == track) {
            let fault = Fault::params(format!("two of the clips are on one track ({wanted})"));
            return Err(fault.with_data(json!({"reason": "same_track", "clip": wanted})));
        }
        found.push((track, clip));
    }
    // The reference first; the others in the order asked.
    let first = found
        .iter()
        .enumerate()
        .min_by_key(|(_, (track, _))| *track)
        .map_or(0, |(at, _)| at);
    found.swap(0, first);
    let mut media: Vec<Media> = Vec::new();
    let asked = found
        .into_iter()
        .map(|(_, clip)| {
            let retimed = clip.speed != Speed::ONE || clip.reverse || clip.retime.is_some();
            let of = clip
                .media()
                .and_then(|id| project.media.iter().find(|one| one.id == *id));
            let at = of.map(|one| {
                media
                    .iter()
                    .position(|kept| kept.id == one.id)
                    .unwrap_or_else(|| {
                        media.push(Media::clone(one));
                        media.len() - 1
                    })
            });
            let why = if of.is_none() {
                Some("not_media")
            } else if retimed {
                Some("retimed")
            } else {
                None
            };
            let earliest = clip
                .link
                .as_ref()
                .and_then(|link| {
                    timeline
                        .tracks
                        .iter()
                        .flat_map(|t| &t.clips)
                        .filter(|c| c.link.as_ref() == Some(link))
                        .map(|c| c.start)
                        .min()
                })
                .unwrap_or(clip.start);
            Asked {
                earliest,
                id: clip.id.clone(),
                start: clip.start,
                length: clip.length,
                source_in: clip.source_in().unwrap_or(Time { ticks: 0, scale: 1 }),
                link: clip.link.clone(),
                media: if why.is_none() { at } else { None },
                why,
            }
        })
        .collect();
    Ok((asked, media))
}

/// Each clip moved, by how many frames and how surely; and those that stay, with why.
type Moves = (Vec<(String, i64, f64)>, Vec<(String, &'static str)>);

/// Where each clip lies against the reference, as the alignments of its media against the
/// reference's media say (`by_media`, by the place of the media; the reference's own media
/// lies at 0), and the moves that put it there: each clip moved, by how many frames and how
/// surely; and those that stay, with why.
fn moves(
    asked: &[Asked],
    rate: clavilux_model::Rate,
    by_media: &[Option<Result<Alignment, &'static str>>],
) -> Moves {
    let reference = &asked[0];
    let mut moved: Vec<(String, i64, f64)> = Vec::new();
    let mut unsynced: Vec<(String, &'static str)> = Vec::new();
    // The groups of linked clips that move, or stay with the reference, by their delta.
    let mut groups: Vec<(String, i64)> = Vec::new();
    if let Some(link) = &reference.link {
        groups.push((link.clone(), 0));
    }
    for clip in &asked[1..] {
        if let Some(why) = clip.why {
            unsynced.push((clip.id.clone(), why));
            continue;
        }
        if let Some((_, delta)) = clip
            .link
            .as_ref()
            .and_then(|link| groups.iter().find(|(group, _)| group == link))
        {
            // It moves with the clip that it is linked to, or stays with the reference.
            moved.push((clip.id.clone(), *delta, 1.0));
            continue;
        }
        let found = clip
            .media
            .and_then(|at| by_media.get(at).copied().flatten());
        let alignment = match found {
            Some(Ok(alignment)) => alignment,
            Some(Err(why)) => {
                unsynced.push((clip.id.clone(), why));
                continue;
            }
            None => {
                unsynced.push((clip.id.clone(), "no_overlap"));
                continue;
            }
        };
        // The clip shows its media at `in + (s − start) / rate` at frame s, and its media
        // starts `lag` after the reference's: they run in step where the starts differ by
        // `(in − in of the reference + lag) × rate`.
        let mut lag = flicks_of(alignment.lag);
        if let Some(drift) = alignment.sound.and_then(|s| s.drift) {
            // The fitted lag is measured at the start of common audio. Use the
            // centre of the part actually present on the timeline.
            let duration = |frames: i64| {
                rounded(
                    i128::from(frames) * i128::from(rate.den) * i128::from(FLICKS),
                    i128::from(rate.num.max(1)),
                )
            };
            let ours = flicks_of(reference.source_in);
            let theirs = flicks_of(clip.source_in).saturating_add(lag);
            let first = ours.max(theirs);
            let last = (ours + duration(reference.length)).min(theirs + duration(clip.length));
            if last > first {
                let elapsed = first + (last - first) / 2 - lag.max(0);
                #[allow(
                    clippy::cast_precision_loss,
                    clippy::cast_possible_truncation,
                    reason = "round the estimated drift in ppm to the nearest integral flick"
                )]
                let shift = (elapsed as f64 * drift.ppm / 1e6).round() as i64;
                lag = lag.saturating_add(shift);
            }
        }
        let apart = i128::from(flicks_of(clip.source_in))
            - i128::from(flicks_of(reference.source_in))
            + i128::from(lag);
        let frames = rounded(
            apart * i128::from(rate.num),
            i128::from(rate.den.max(1)) * i128::from(FLICKS),
        );
        let start = reference.start.saturating_add(frames);
        let overlaps = start < reference.start.saturating_add(reference.length)
            && reference.start < start.saturating_add(clip.length);
        if !overlaps {
            unsynced.push((clip.id.clone(), "no_overlap"));
            continue;
        }
        let delta = start.saturating_sub(clip.start);
        if clip.earliest.saturating_add(delta) < 0 {
            unsynced.push((clip.id.clone(), "before_start"));
            continue;
        }
        if let Some(link) = &clip.link {
            groups.push((link.clone(), delta));
        }
        moved.push((clip.id.clone(), delta, alignment.confidence));
    }
    (moved, unsynced)
}

/// `over / under` to the nearest whole number, half away from 0.
fn rounded(over: i128, under: i128) -> i64 {
    let under = under.max(1);
    let half = under / 2;
    let whole = if over >= 0 {
        (over + half) / under
    } else {
        (over - half) / under
    };
    i64::try_from(whole).unwrap_or(0)
}

/// The alignment of each media of `media` against the first, by their timecode: none of the
/// first itself; why where one has no timecode.
fn by_clock(media: &[Media]) -> Vec<Option<Result<Alignment, &'static str>>> {
    let first = media.first().and_then(|one| Clock::of_facts(&one.facts));
    media
        .iter()
        .enumerate()
        .map(|(at, one)| {
            if at == 0 {
                return Some(Ok(same()));
            }
            let (Some(x), Some(y)) = (first, Clock::of_facts(&one.facts)) else {
                return Some(Err("no_timecode"));
            };
            let duration = media[0].facts.duration;
            Some(Ok(by_timecode(x, duration, y, one.facts.duration)))
        })
        .collect()
}

/// The alignment of each media of `count` against the first, from what a job found of the
/// pairs of the first with each (`pairs`) and what it could not read (`unsynced`).
fn by_sound(
    count: usize,
    pairs: &[Pair],
    unsynced: &[Unsynced],
) -> Vec<Option<Result<Alignment, &'static str>>> {
    (0..count)
        .map(|at| {
            if at == 0 {
                return Some(Ok(same()));
            }
            if let Some((_, why)) = unsynced.iter().find(|(one, _)| *one == at) {
                return Some(Err(*why));
            }
            let pair = pairs
                .iter()
                .find(|pair| pair.first == 0 && pair.second == at)?;
            Some(match pair.outcome {
                Outcome::Aligned(alignment) => Ok(alignment),
                Outcome::Failed(Reason::NoOverlap) => Err("no_overlap"),
                Outcome::Failed(Reason::LowConfidence) => Err("low_confidence"),
                Outcome::Failed(Reason::Silent) => Err("silent"),
            })
        })
        .collect()
}

/// The alignment of a media with itself.
fn same() -> Alignment {
    Alignment {
        method: clavilux_sync::Method::Timecode,
        lag: Time {
            ticks: 0,
            scale: FLICKS,
        },
        confidence: 1.0,
        sound: None,
    }
}

/// The edits that make `moved`: one `move` of each clip that moves, its linked clips with it;
/// a clip that moves with another, or by nothing, has none of its own.
fn edits(timeline: &str, asked: &[Asked], moved: &[(String, i64, f64)]) -> Vec<Change> {
    let mut groups: HashSet<&str> = HashSet::new();
    if let Some(link) = &asked[0].link {
        groups.insert(link.as_str());
    }
    let mut changes = Vec::new();
    for (id, delta, _) in moved {
        let clip = asked.iter().find(|one| one.id == *id);
        let link = clip.and_then(|one| one.link.as_deref());
        if let Some(link) = link {
            if !groups.insert(link) {
                continue;
            }
        }
        if *delta == 0 {
            continue;
        }
        changes.push(Change::Edit(Edit::Move {
            timeline: timeline.to_owned(),
            clips: vec![id.clone()],
            delta: *delta,
            to_track: None,
            overwrite: false,
            linked: true,
            grouped: false,
        }));
    }
    changes
}

/// What `timeline.auto_align` answers, or its job tells as it is done.
fn answer(
    reference: &str,
    applied: Option<&PreparedResult>,
    revision: u64,
    moved: &[(String, i64, f64)],
    unsynced: &[(String, &'static str)],
) -> Value {
    let aligned: Vec<Value> = moved
        .iter()
        .map(|(clip, delta, confidence)| json!({"clip": clip, "delta": delta, "confidence": confidence}))
        .collect();
    let told: Vec<Value> = unsynced
        .iter()
        .map(|(clip, why)| json!({"clip": clip, "reason": why}))
        .collect();
    let mut answer = json!({
        "revision": revision,
        "done": [],
        "next_id": null,
        "names": {},
        "clamped": [],
        "reference": reference,
        "aligned": aligned,
        "unsynced": told,
    });
    if let Some(result) = applied {
        answer["revision"] = json!(result.revision);
        answer["done"] = json!(result.done);
        answer["next_id"] = json!(result.next_id);
        answer["names"] = json!(result.names);
        answer["clamped"] = json!(result.clamped);
    }
    answer
}

/// The refusal of an alignment where nothing could be aligned.
fn none_aligned(unsynced: &[(String, &'static str)]) -> Fault {
    let told: Vec<Value> = unsynced
        .iter()
        .map(|(clip, why)| json!({"clip": clip, "reason": why}))
        .collect();
    Fault::new(
        rpc::REFUSED,
        sync_job::failures(
            "none of the clips could be aligned",
            unsynced.iter().map(|(_, why)| *why),
        ),
    )
    .with_data(json!({"reason": "unsynced", "unsynced": told}))
}

/// The alignment that a job found by sound, made: how the job ended.
fn finished(
    plan: &Plan,
    teller: &Teller,
    kind: Kind,
    pairs: &[Pair],
    unsynced: &[Unsynced],
) -> Value {
    let failed = |fault: Fault| {
        let items = fault
            .data
            .as_ref()
            .and_then(|data| data["unsynced"].as_array())
            .cloned()
            .unwrap_or_default();
        let mut ended = sync_job::refused("timeline.auto_align", &fault, &items);
        if let Some(data) = fault.data {
            ended["reason"] = data["reason"].clone();
        }
        ended
    };
    if let Some((_, why)) = unsynced.iter().find(|(index, _)| *index == 0) {
        return failed(none_aligned(&[(plan.asked[0].id.clone(), *why)]));
    }
    // Recompute offsets against the current clip positions. The version guard
    // below prevents another edit between this snapshot and applying the batch.
    let (revision, project) = teller.snapshot();
    let stale = || {
        Fault::new(rpc::REFUSED, "the clips or media changed during alignment")
            .with_data(json!({"reason": "stale_revision"}))
    };
    let Some(timeline) = project.timelines.iter().find(|t| t.id == plan.timeline) else {
        return failed(stale());
    };
    let ids: Vec<_> = plan.asked.iter().map(|item| item.id.clone()).collect();
    let (current, media) = match asked_of(&project, timeline, &ids) {
        Ok(value) => value,
        Err(fault) => return failed(fault),
    };
    if timeline.rate != plan.rate
        || current
            .iter()
            .zip(&plan.asked)
            .any(|(a, b)| a.id != b.id || a.media != b.media || a.why != b.why)
        || media.len() != plan.media.len()
        || media
            .iter()
            .zip(&plan.media)
            .any(|(a, b)| a.id != b.id || a.identity != b.identity || a.path != b.path)
    {
        return failed(stale());
    }
    let by_media = by_sound(plan.media.len(), pairs, unsynced);
    let (moved, unsynced) = moves(&current, plan.rate, &by_media);
    if moved.is_empty() {
        return failed(none_aligned(&unsynced));
    }
    let changes = edits(&plan.timeline, &current, &moved);
    let reference = current[0].id.as_str();
    let done = if changes.is_empty() {
        Ok(answer(reference, None, revision, &moved, &unsynced))
    } else {
        teller
            .apply(kind, plan.revision.or(Some(revision)), |_| Ok(changes))
            .map(|result| answer(reference, Some(&result), result.revision, &moved, &unsynced))
    };
    match done {
        Ok(mut done) => {
            if let Some(rows) = done["aligned"].as_array_mut() {
                for row in rows {
                    if let Some(index) = plan
                        .asked
                        .iter()
                        .find(|c| row["clip"] == c.id)
                        .and_then(|c| c.media)
                    {
                        if let Some(Some(Ok(aligned))) = by_media.get(index) {
                            sync_job::report_drift(row, *aligned, plan.rate);
                        }
                    }
                }
            }
            done["state"] = json!("done");
            done["method"] = json!("timeline.auto_align");
            done
        }
        Err(fault) => {
            let told: Vec<Value> = unsynced
                .iter()
                .map(|(clip, why)| json!({"clip": clip, "reason": why}))
                .collect();
            sync_job::refused("timeline.auto_align", &fault, &told)
        }
    }
}

/// What an alignment by sound is made of, kept for the end of its job.
struct Plan {
    timeline: String,
    revision: Option<u64>,
    rate: clavilux_model::Rate,
    asked: Vec<Asked>,
    media: Vec<Media>,
}

/// `timeline.auto_align`.
pub(super) async fn align(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: Align = rpc::params("timeline.auto_align", TAKES, params)?;
    if asked.clips.len() < 2 || asked.clips.len() > MOST_CLIPS {
        let fault = Fault::params(format!("2 to {MOST_CLIPS} clips are aligned at once"));
        return Err(fault.with_data(json!({"reason": "clips"})).into());
    }
    let (clips, media, rate, snapshot) = {
        let state = engine.state.lock().await;
        let project = state.history.project();
        let Some(timeline) = project.timelines.iter().find(|t| t.id == asked.timeline) else {
            let fault = Fault::params(format!("there is no timeline {}", asked.timeline));
            return Err(fault
                .with_data(json!({"reason": "missing", "timeline": asked.timeline}))
                .into());
        };
        let (clips, media) = asked_of(project, timeline, &asked.clips)?;
        (clips, media, timeline.rate, state.history.revision())
    };
    let reference = &clips[0];
    if let Some(why) = reference.why {
        return Err(none_aligned(&[(reference.id.clone(), why)]).into());
    }
    if asked.by == By::Waveform {
        if media[0].facts.audio.is_none() {
            return Err(none_aligned(&[(reference.id.clone(), "no_audio")]).into());
        }
        let wanted: Vec<(usize, usize)> = (1..media.len()).map(|at| (0, at)).collect();
        let plan = Plan {
            timeline: asked.timeline,
            revision: asked.revision,
            rate,
            asked: clips,
            media: media.clone(),
        };
        let finish: sync_job::Finish = Box::new(
            move |teller: &Teller, kind: Kind, pairs: Vec<Pair>, unsynced: Vec<Unsynced>| {
                finished(&plan, teller, kind, &pairs, &unsynced)
            },
        );
        return sync_job::start(engine, connection, kind, id, media, wanted, finish);
    }
    if Clock::of_facts(&media[0].facts).is_none() {
        return Err(none_aligned(&[(reference.id.clone(), "no_timecode")]).into());
    }
    let (moved, unsynced) = moves(&clips, rate, &by_clock(&media));
    if moved.is_empty() {
        return Err(none_aligned(&unsynced).into());
    }
    let changes = edits(&asked.timeline, &clips, &moved);
    let mut state = engine.state.lock().await;
    if changes.is_empty() {
        let revision = state.history.revision();
        let line = rpc::result_line(id, &answer(&clips[0].id, None, revision, &moved, &unsynced));
        return Ok(engine.finish(state, connection, line));
    }
    let applied = state.apply_changes_locked(
        kind,
        asked.revision.or(Some(snapshot)),
        None,
        Instant::now(),
        |_| Ok(changes),
    );
    let result = match applied {
        Ok(result) => result,
        Err(WorkedOutError::Input(fault)) => return Err(fault.into()),
        Err(WorkedOutError::Apply(fault)) => {
            return Ok(engine.finish(state, connection, rpc::error_line(Some(id), &fault)));
        }
    };
    if let Some(due) = result.due {
        tell_when_due(engine, due);
    }
    let said = answer(
        &clips[0].id,
        Some(&result),
        result.revision,
        &moved,
        &unsynced,
    );
    Ok(engine.finish(state, connection, rpc::result_line(id, &said)))
}

#[cfg(test)]
#[path = "auto_align_tests.rs"]
mod tests;
