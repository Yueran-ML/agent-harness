//! `multicam.create`: a multicam clip made of media (Create New Multicam Clip, Reference Manual
//! 20, pp. 890–891; see [`clavilux_model::multicam`]). The media are laid on one clock by
//! their timecode, by their In or Out points, or by their sound ([`clavilux_sync`]), each put
//! as an angle of its own on the tracks of a new timeline, which is added in one transaction
//! and so in one step of undo. Media that cannot be laid are told with why, and left out.
//!
//! By sound, the call answers a job at once ([`super::sync_job`]): the sound of each is read on
//! a thread of its own, with progress, and the multicam clip is made as the job ends, unless it
//! was cancelled.

use std::path::Path;
use std::time::Instant;

use clavilux_model::multicam::{make, AngleNames, Laid, MakeMulticam};
use clavilux_model::project::Media;
use clavilux_model::{Change, Op, Project, Rate, SyncBy, Time, Timecode};
use clavilux_sync::{
    by_mark, by_timecode, flicks_of, framed, place, same_camera, Clock, Described, Method, Outcome,
    Pair, PlaceOptions, Placed, Reason, Rules, FLICKS,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::sync_job::{self, Teller, Unsynced};
use super::{tell_when_due, Connection, Engine, Kind, PreparedResult, Reply, WorkedOutError};
use crate::rpc::{self, Fault};

/// What `multicam.create` takes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    #[serde(default)]
    timeline: Option<String>,
    /// The media, in the order of their angles.
    media: Vec<String>,
    /// How they are laid.
    sync: SyncBy,
    /// The name of the multicam clip.
    #[serde(default)]
    name: Option<String>,
    /// The bin that it is kept in.
    #[serde(default)]
    bin: Option<String>,
    /// How its angles are named.
    #[serde(default)]
    angle_names: AngleNames,
    /// Localized prefix for generated names only.
    #[serde(default)]
    angle_label: Option<String>,
    /// How the media of one camera are told, to share an angle (Detect clips from same
    /// camera, p. 891): by their reel, the camera of their slate, their folder; by none where it
    /// is left out, each media an angle of its own.
    #[serde(default)]
    same_camera: Option<Rules>,
    /// The revision that the client saw.
    #[serde(default)]
    revision: Option<u64>,
}

/// How `multicam.create` is called, as an error says it.
const TAKES: &str = r#"{"media": ["m1", "m2"], "sync": "timecode" | "in" | "out" | "sound", "name"?: "Multicam 1", "bin"?: "b1", "angle_names"?: "sequential" | "angle" | "camera" | "name", "same_camera"?: {"reel": true, "camera": true, "folder": true}, "revision"?: 12}"#;

/// The id that the new multicam clip has in the transaction, by which it is found in its names.
const MADE: &str = "$multicam";

/// The most media of one multicam clip.
const MOST_MEDIA: usize = 64;

/// What was found of how media lie against each other, before they are laid: the pairs, the
/// media that the others are laid about where one is, and the media that say nothing.
pub(super) struct Found {
    pub(super) pairs: Vec<Pair>,
    pub(super) about: Option<usize>,
    pub(super) unsynced: Vec<Unsynced>,
}

/// What `media` say of where they lie, by their timecode or their marks In or Out; nothing by
/// sound, which a job finds ([`sync_job::matched`]).
fn by_marks(media: &[Media], sync: SyncBy) -> Found {
    let mut unsynced: Vec<Unsynced> = Vec::new();
    // The media that the others are laid about: the first that can be laid.
    let mut about = None;
    let pairs = match sync {
        SyncBy::Timecode => {
            let clocks: Vec<Option<Clock>> =
                media.iter().map(|m| Clock::of_facts(&m.facts)).collect();
            // Put every start on the same side of midnight. The recording day
            // begins after the longest gap in the circular set of start times.
            let mut starts: Vec<i64> = clocks
                .iter()
                .flatten()
                .map(|clock| clock.flicks())
                .collect();
            starts.sort_unstable();
            let day = clocks
                .iter()
                .flatten()
                .next()
                .map_or(0, |clock| clock.day());
            let first = starts.first().copied().unwrap_or(0);
            let last = starts.last().copied().unwrap_or(0);
            let mut gap = day + first - last;
            let mut origin = first;
            for pair in starts.windows(2) {
                if pair[1] - pair[0] > gap {
                    gap = pair[1] - pair[0];
                    origin = pair[1];
                }
            }
            let start = |clock: Clock| {
                let at = clock.flicks();
                if at < origin {
                    at.saturating_add(clock.day())
                } else {
                    at
                }
            };
            about = clocks.iter().position(Option::is_some);
            star(&clocks, &mut unsynced, "no_timecode", |first, second| {
                let (a, b) = (&media[first].facts, &media[second].facts);
                let (Some(x), Some(y)) = (clocks[first], clocks[second]) else {
                    return Outcome::Failed(Reason::NoOverlap);
                };
                let mut aligned = by_timecode(x, a.duration, y, b.duration);
                aligned.lag.ticks = start(y).saturating_sub(start(x));
                Outcome::Aligned(aligned)
            })
        }
        SyncBy::In | SyncBy::Out => {
            let (method, marks): (Method, Vec<Option<Time>>) = if sync == SyncBy::In {
                (Method::In, media.iter().map(|m| m.mark_in).collect())
            } else {
                (Method::Out, media.iter().map(|m| m.mark_out).collect())
            };
            about = marks.iter().position(Option::is_some);
            star(&marks, &mut unsynced, "no_mark", |first, second| {
                let (Some(x), Some(y)) = (marks[first], marks[second]) else {
                    return Outcome::Failed(Reason::NoOverlap);
                };
                Outcome::Aligned(by_mark(method, x, y))
            })
        }
        SyncBy::Sound => Vec::new(),
    };
    Found {
        pairs,
        about,
        unsynced,
    }
}

/// The `count` media laid from what was `found` of them by `sync`: those laid, in the order of
/// the list, each where it starts in [`FLICKS`] from the earliest; and those that are not, with
/// why. By sound, the timeline is that of the most media that are joined to each other;
/// else none can be laid where none says where it lies.
pub(super) fn laid(count: usize, sync: SyncBy, found: Found) -> (Vec<Placed>, Vec<Unsynced>) {
    let Found {
        pairs,
        about,
        mut unsynced,
    } = found;
    if sync != SyncBy::Sound && about.is_none() {
        unsynced.sort_by_key(|(at, _)| *at);
        return (Vec::new(), unsynced);
    }
    let options = PlaceOptions {
        about,
        ..PlaceOptions::default()
    };
    let placement = place(count, &pairs, &options);
    for unplaced in &placement.unplaced {
        if unsynced.iter().any(|(at, _)| *at == unplaced.index) {
            continue;
        }
        let why = match unplaced.reason {
            Reason::NoOverlap => "no_overlap",
            Reason::LowConfidence => "low_confidence",
            Reason::Silent => "silent",
        };
        unsynced.push((unplaced.index, why));
    }
    let mut placed = placement.placed;
    placed.sort_by_key(|placed| placed.index);
    unsynced.sort_by_key(|(at, _)| *at);
    (placed, unsynced)
}

/// The pairs of the first of `said` that says something with each other that does, aligned by
/// `aligned`; each that says nothing is put in `unsynced` with `why`.
fn star<T>(
    said: &[Option<T>],
    unsynced: &mut Vec<Unsynced>,
    why: &'static str,
    aligned: impl Fn(usize, usize) -> Outcome,
) -> Vec<Pair> {
    for (at, one) in said.iter().enumerate() {
        if one.is_none() {
            unsynced.push((at, why));
        }
    }
    let Some(first) = said.iter().position(Option::is_some) else {
        return Vec::new();
    };
    (first + 1..said.len())
        .filter(|second| said[*second].is_some())
        .map(|second| Pair {
            first,
            second,
            outcome: aligned(first, second),
        })
        .collect()
}

/// The folder that the file of `media` lies in, as two are compared: in one case on a system
/// that tells no cases apart.
fn folder_of(media: &Media) -> String {
    let folder = Path::new(&media.path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default();
    if cfg!(any(windows, target_os = "macos")) {
        folder.to_lowercase()
    } else {
        folder
    }
}

/// The media that are laid, gathered into angles: those of one camera, as `rules` tells them,
/// share one, in the order of their starts; each angle in the order of its first media in the
/// list. A media lies from where it was laid for as long as it lasts.
fn angles_of(media: &[Media], placed: &[(usize, Time)], rules: Rules) -> Vec<Vec<(usize, Time)>> {
    let folders: Vec<String> = placed
        .iter()
        .map(|(at, _)| folder_of(&media[*at]))
        .collect();
    let described: Vec<Described> = placed
        .iter()
        .zip(&folders)
        .map(|((at, start), folder)| {
            let one = &media[*at];
            let video = one.facts.video.as_ref();
            let codec = video.map(|v| v.codec.as_str());
            let codec = codec.or_else(|| one.facts.audio.as_ref().map(|a| a.codec.as_str()));
            let lasts = flicks_of(one.facts.duration);
            let span = (
                Time {
                    ticks: flicks_of(*start),
                    scale: FLICKS,
                },
                Time {
                    ticks: flicks_of(*start).saturating_add(lasts),
                    scale: FLICKS,
                },
            );
            Described {
                reel: one.facts.reel.as_deref(),
                camera: one.slate.camera.as_deref(),
                folder: folder.as_str(),
                codec: codec.unwrap_or(""),
                width: video.map_or(0, |v| v.width),
                height: video.map_or(0, |v| v.height),
                rate: video.map(|v| v.rate),
                span: Some(span),
            }
        })
        .collect();
    same_camera(&described, rules)
        .into_iter()
        .map(|angle| angle.recordings.into_iter().map(|at| placed[at]).collect())
        .collect()
}

/// The rate of a multicam clip of `media`: that of the first that moves, else `otherwise`.
fn rate_of(media: &[Media], placed: &[(usize, Time)], otherwise: Rate) -> Rate {
    placed
        .iter()
        .filter_map(|(at, _)| media[*at].facts.video.as_ref())
        .find(|video| !video.still)
        .map_or(otherwise, |video| video.rate)
}

/// The timecode of the first frame of a multicam clip at `rate` laid by `sync`: by timecode,
/// that of the earliest of the media that are laid, as `DaVinci Resolve` starts one (p. 890);
/// else one hour.
fn start_of(media: &[Media], placed: &[(usize, Time)], sync: SyncBy, rate: Rate) -> Timecode {
    let hour = Timecode::hour(rate);
    if sync != SyncBy::Timecode {
        return hour;
    }
    let earliest = placed.iter().find(|(_, at)| at.ticks == 0);
    let Some(clock) = earliest.and_then(|(at, _)| Clock::of_facts(&media[*at].facts)) else {
        return hour;
    };
    if let Clock::Timecode {
        timecode,
        rate: source,
    } = clock
    {
        if source == rate && timecode.drop_frame && Timecode::drops_at(rate) {
            return timecode;
        }
    }
    let frames = i128::from(clock.flicks()) * i128::from(rate.num)
        / (i128::from(rate.den) * i128::from(FLICKS));
    let timecode = Timecode {
        frame: i64::try_from(frames).unwrap_or(0),
        drop_frame: false,
    };
    if timecode.check(rate, "start_timecode").is_ok() {
        timecode
    } else {
        hour
    }
}

/// What a multicam clip is made of, once its media are laid.
struct Plan {
    name: String,
    bin: Option<String>,
    sync: SyncBy,
    names: AngleNames,
    angle_label: String,
    rules: Rules,
    revision: Option<u64>,
    media: Vec<Media>,
    /// The rate of the first timeline, if there is one.
    first_rate: Option<Rate>,
    sample_rate: u32,
}

impl Plan {
    /// Sources with no simultaneous recording on any other angle, measured
    /// before frame rounding. Adjacent files of one camera do not count.
    fn isolated(&self, placed: &[(usize, Time)]) -> Vec<&str> {
        let angles = angles_of(&self.media, placed, self.rules);
        let span = |(index, start): &(usize, Time)| {
            let first = flicks_of(*start);
            (
                first,
                first.saturating_add(flicks_of(self.media[*index].facts.duration)),
            )
        };
        let mut result = Vec::new();
        for (i, angle) in angles.iter().enumerate() {
            for item in angle {
                let (first, last) = span(item);
                if !angles.iter().enumerate().any(|(j, other)| {
                    i != j
                        && other.iter().any(|next| {
                            let (start, end) = span(next);
                            start < last && first < end
                        })
                }) {
                    result.push(self.media[item.0].id.as_str());
                }
            }
        }
        result
    }

    /// The multicam clip of the media `placed`, where each starts (see [`laid`]).
    fn made(&self, placed: &[(usize, Time)]) -> MakeMulticam {
        let media = &self.media;
        let rate = rate_of(
            media,
            placed,
            self.first_rate.unwrap_or(Rate { num: 25, den: 1 }),
        );
        let angles: Vec<Vec<Laid>> = angles_of(media, placed, self.rules)
            .into_iter()
            .map(|angle| {
                let laid = angle.into_iter().map(|(at, start)| {
                    let framed = framed(start, rate);
                    Laid {
                        media: media[at].id.clone(),
                        frame: framed.frame,
                        skip: framed.skip,
                    }
                });
                laid.collect()
            })
            .collect();
        MakeMulticam {
            name: self.name.clone(),
            bin: self.bin.clone(),
            sync: self.sync,
            names: self.names,
            angle_label: self.angle_label.clone(),
            rate,
            start_timecode: start_of(media, placed, self.sync, rate),
            angles,
        }
    }

    /// The media not synced as they are told: `{media, reason}` each.
    fn told(&self, unsynced: &[Unsynced]) -> Vec<Value> {
        unsynced
            .iter()
            .map(|(at, why)| json!({"media": self.media[*at].id, "reason": why}))
            .collect()
    }

    /// Where each media laid starts and how surely, as they are told: `{media, offset: {ticks,
    /// scale}, confidence}`, the offset in [`FLICKS`] from the earliest.
    fn alignments(&self, placed: &[Placed]) -> Vec<Value> {
        placed
            .iter()
            .map(|placed| {
                json!({
                    "media": self.media[placed.index].id,
                    "offset": {"ticks": placed.at.ticks, "scale": placed.at.scale},
                    "confidence": placed.by.map_or(1.0, |link| link.confidence),
                })
            })
            .collect()
    }
}

/// The change that adds the multicam clip `made` to `project`.
fn added(project: &Project, made: &MakeMulticam, sample_rate: u32) -> Result<Vec<Change>, Fault> {
    let mut timeline = make(project, made)
        .map_err(|error| Fault::new(rpc::REFUSED, error.to_string()).with_data(json!(error)))?;
    timeline.sample_rate = sample_rate;
    MADE.clone_into(&mut timeline.id);
    Ok(vec![Change::Op(Op::AddTimeline {
        timeline,
        index: None,
    })])
}

/// What `multicam.create` answers, or its job tells as it is done, of the transaction `result`.
fn answer(result: &PreparedResult, unsynced: &[Value], alignments: &[Value]) -> Value {
    json!({
        "revision": result.revision,
        "done": result.done,
        "next_id": result.next_id,
        "names": result.names,
        "clamped": result.clamped,
        "timeline": result.names.get(MADE),
        "unsynced": unsynced,
        "alignments": alignments,
    })
}

/// The pairs of `plan`'s media that a job found by their sound, laid and made into a multicam
/// clip: how the job ended.
fn finished(plan: &Plan, teller: &Teller, kind: Kind, found: Found) -> Value {
    let placement = place(plan.media.len(), &found.pairs, &PlaceOptions::default());
    let pairs = found.pairs.clone();
    let (placed, unsynced) = laid(plan.media.len(), SyncBy::Sound, found);
    let mut told = plan.told(&unsynced);
    if plan.media.len() > 1 && placed.len() == 1 {
        told.push(json!({"media":plan.media[placed[0].index].id, "reason":"no_match"}));
    }
    if placed.is_empty() || (plan.media.len() > 1 && placed.len() == 1) {
        return json!({
            "state": "failed",
            "method": "multicam.create",
            "message": "none of the media could be synced",
            "reason": "unsynced",
            "unsynced": told,
        });
    }
    let starts: Vec<(usize, Time)> = placed.iter().map(|one| (one.index, one.at)).collect();
    let made = plan.made(&starts);
    match teller.apply(kind, plan.revision, |project| {
        added(project, &made, plan.sample_rate)
    }) {
        Ok(result) => {
            let mut done = answer(&result, &told, &plan.alignments(&placed));
            if let Some(rows) = done["alignments"].as_array_mut() {
                for (row, item) in rows.iter_mut().zip(&placed) {
                    let Some(link) = item.by else { continue };
                    let Some(pair) = pairs.iter().find(|p| {
                        (p.first == item.index && p.second == link.to)
                            || (p.second == item.index && p.first == link.to)
                    }) else {
                        continue;
                    };
                    if let Outcome::Aligned(aligned) = pair.outcome {
                        sync_job::report_drift(row, aligned, made.rate);
                        row["relative_to"] = json!(plan.media[link.to].id);
                        if pair.first == item.index && row["drift"].is_object() {
                            for key in ["ppm", "seconds", "frames"] {
                                if let Some(value) = row["drift"][key].as_f64() {
                                    row["drift"][key] = json!(-value);
                                }
                            }
                        }
                    }
                }
            }
            let residual = placement.worst();
            #[allow(
                clippy::cast_precision_loss,
                reason = "frame residuals are for display only"
            )]
            let frames = residual.ticks as f64 / f64::from(residual.scale)
                * f64::from(made.rate.num)
                / f64::from(made.rate.den);
            done["residual_frames"] = json!(frames.abs());
            done["isolated"] = json!(plan.isolated(&starts));
            done["state"] = json!("done");
            done["method"] = json!("multicam.create");
            done
        }
        Err(fault) => sync_job::refused("multicam.create", &fault, &told),
    }
}

/// `multicam.create`.
#[allow(
    clippy::too_many_lines,
    reason = "the media read, laid by marks or handed to a job, and the transaction made of them"
)]
pub(super) async fn create(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: Create = rpc::params("multicam.create", TAKES, params)?;
    if asked.media.is_empty() || asked.media.len() > MOST_MEDIA {
        let fault = Fault::params(format!(
            "a multicam clip is made of 1 to {MOST_MEDIA} media"
        ));
        return Err(fault.with_data(json!({"reason": "media"})).into());
    }
    let name = asked
        .name
        .as_deref()
        .map_or("Multicam 1", str::trim)
        .to_owned();
    if name.is_empty() {
        let fault = Fault::params("the name of the multicam clip is empty".to_owned());
        return Err(fault.with_data(json!({"reason": "name"})).into());
    }
    // The media as they are now, and the rate of the first timeline.
    let (media, first_rate, sample_rate) = {
        let state = engine.state.lock().await;
        let project = state.history.project();
        let mut media = Vec::with_capacity(asked.media.len());
        for wanted in &asked.media {
            let Some(found) = project.media.iter().find(|m| m.id == *wanted) else {
                let fault = Fault::params(format!("there is no media {wanted} in the project"));
                return Err(fault
                    .with_data(json!({"reason": "missing", "media": wanted}))
                    .into());
            };
            media.push(Media::clone(found));
        }
        let rate = project.timelines.first().map(|timeline| timeline.rate);
        let sample_rate = project
            .timelines
            .iter()
            .find(|t| Some(&t.id) == asked.timeline.as_ref())
            .or_else(|| project.timelines.first())
            .map_or(48_000, |t| t.sample_rate);
        (media, rate, sample_rate)
    };
    let plan = Plan {
        name,
        bin: asked.bin,
        sync: asked.sync,
        names: asked.angle_names,
        angle_label: asked
            .angle_label
            .filter(|label| !label.trim().is_empty() && label.chars().count() <= 24)
            .unwrap_or_else(|| "Angle".into()),
        rules: asked.same_camera.unwrap_or(Rules::NONE),
        revision: asked.revision,
        media,
        first_rate,
        sample_rate,
    };
    // By sound, a job reads the sound of each and makes the multicam clip as it ends.
    if plan.sync == SyncBy::Sound {
        let wanted = sync_job::every_pair(plan.media.len());
        let media = plan.media.clone();
        let finish: sync_job::Finish = Box::new(
            move |teller: &Teller, kind: Kind, pairs: Vec<Pair>, unsynced: Vec<Unsynced>| {
                let found = Found {
                    pairs,
                    about: None,
                    unsynced,
                };
                finished(&plan, teller, kind, found)
            },
        );
        return sync_job::start(engine, connection, kind, id, media, wanted, finish);
    }
    let (placed, unsynced) = laid(
        plan.media.len(),
        plan.sync,
        by_marks(&plan.media, plan.sync),
    );
    let told = plan.told(&unsynced);
    if placed.is_empty() {
        let fault = Fault::new(rpc::REFUSED, "none of the media could be synced".to_owned());
        let data = json!({"reason": "unsynced", "unsynced": told});
        return Err(fault.with_data(data).into());
    }
    let starts: Vec<(usize, Time)> = placed.iter().map(|one| (one.index, one.at)).collect();
    let made = plan.made(&starts);
    let mut state = engine.state.lock().await;
    let applied =
        state.apply_changes_locked(kind, plan.revision, None, Instant::now(), |project| {
            added(project, &made, plan.sample_rate)
        });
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
    let mut response = answer(&result, &told, &plan.alignments(&placed));
    response["isolated"] = json!(plan.isolated(&starts));
    let line = rpc::result_line(id, &response);
    Ok(engine.finish(state, connection, line))
}

#[cfg(test)]
mod tests {
    use clavilux_sync::ANALYSIS_RATE;

    use super::*;

    #[test]
    fn desktop_requests_create_a_multicam_clip() {
        use crate::session::desktop_requests::{params, read};

        let _: Create = read("multicam.create");
        let mut typo = params("multicam.create", None);
        let names = typo.as_object_mut().unwrap().remove("angle_names").unwrap();
        typo["angleNames"] = names;
        assert!(serde_json::from_value::<Create>(typo).is_err());
    }

    /// The sample's media `m1`, as `id`, with the timecode `frame` at 25 frames a second.
    fn timed(id: &str, frame: Option<i64>) -> Media {
        let mut media = Media::clone(&Project::sample().media[0]);
        id.clone_into(&mut media.id);
        media.facts.timecode = frame.map(|frame| Timecode {
            frame,
            drop_frame: false,
        });
        media
    }

    /// The media laid by `sync`, of the sound of each where it is by sound: where each starts,
    /// and those not laid.
    fn laid_out(
        media: &[Media],
        sync: SyncBy,
        sounds: Vec<Option<Vec<f32>>>,
    ) -> (Vec<(usize, Time)>, Vec<Unsynced>) {
        let found = if sync == SyncBy::Sound {
            let mut heard = sync_job::InMemory::new(sounds);
            let mut unsynced = Vec::new();
            let wanted = sync_job::every_pair(media.len());
            let pairs = sync_job::matched(media, &mut heard, &wanted, &mut unsynced, &mut || true);
            Found {
                pairs: pairs.unwrap(),
                about: None,
                unsynced,
            }
        } else {
            by_marks(media, sync)
        };
        let (placed, unsynced) = laid(media.len(), sync, found);
        let starts = placed.iter().map(|one| (one.index, one.at)).collect();
        (starts, unsynced)
    }

    /// Where each that is laid starts, in frames of 25 a second.
    fn frames(placed: &[(usize, Time)]) -> Vec<(usize, i64)> {
        let rate = Rate { num: 25, den: 1 };
        placed
            .iter()
            .map(|(at, start)| (*at, framed(*start, rate).frame))
            .collect()
    }

    #[test]
    fn drop_frame_source_sets_the_multicam_origin() {
        let mut media = timed("m1", Some(107_892));
        let rate = Rate {
            num: 30_000,
            den: 1001,
        };
        media.facts.video.as_mut().unwrap().rate = rate;
        let expected = Timecode {
            frame: 107_892,
            drop_frame: true,
        };
        media.facts.timecode = Some(expected);
        assert_eq!(
            start_of(
                &[media],
                &[(
                    0,
                    Time {
                        ticks: 0,
                        scale: FLICKS
                    }
                )],
                SyncBy::Timecode,
                rate
            ),
            expected
        );
    }

    #[test]
    fn media_are_laid_by_their_timecode_from_the_earliest_and_one_without_is_told() {
        let media = [
            timed("m1", Some(90_050)),
            timed("m2", Some(90_000)),
            timed("m3", None),
        ];
        let (placed, unsynced) = laid_out(&media, SyncBy::Timecode, vec![None, None, None]);
        assert_eq!(frames(&placed), [(0, 50), (1, 0)]);
        assert_eq!(unsynced, [(2, "no_timecode")]);
        let rate = Rate { num: 25, den: 1 };
        assert_eq!(
            start_of(&media, &placed, SyncBy::Timecode, rate).frame,
            90_000
        );
    }

    #[test]
    fn media_are_laid_by_their_marks_in_or_out_so_that_the_marks_meet() {
        let at = |ticks| Time {
            ticks,
            scale: 15360,
        };
        let mut first = timed("m1", None);
        let mut second = timed("m2", None);
        // A second into the first, three into the second: the second starts two seconds
        // before the first.
        (first.mark_in, second.mark_in) = (Some(at(15360)), Some(at(3 * 15360)));
        let unmarked = timed("m3", None);
        let media = [first, second, unmarked];
        let (placed, unsynced) = laid_out(&media, SyncBy::In, vec![None, None, None]);
        assert_eq!(frames(&placed), [(0, 50), (1, 0)]);
        assert_eq!(unsynced, [(2, "no_mark")]);
        let (_, by_out) = laid_out(&media, SyncBy::Out, vec![None, None, None]);
        assert_eq!(by_out, [(0, "no_mark"), (1, "no_mark"), (2, "no_mark")]);
    }

    #[test]
    fn media_of_one_folder_and_kind_that_do_not_run_together_share_an_angle_where_asked() {
        let media = [timed("m1", None), timed("m2", None)];
        let at = |seconds: i64| Time {
            ticks: seconds * i64::from(FLICKS),
            scale: FLICKS,
        };
        // The second starts an hour after the first: one camera stopped and started again.
        let placed = [(0, at(0)), (1, at(3600))];
        let indices = |rules| {
            let angles = angles_of(&media, &placed, rules);
            angles
                .into_iter()
                .map(|angle| angle.into_iter().map(|(at, _)| at).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        assert_eq!(indices(Rules::default()), [vec![0, 1]]);
        assert_eq!(indices(Rules::NONE), [vec![0], vec![1]]);
    }

    /// A sound of `seconds` seconds at [`ANALYSIS_RATE`] that rises sharply here and there, as
    /// speech does: bursts of a tone, each of its own length, between silences.
    #[allow(clippy::cast_precision_loss, reason = "the phase of a tone of a test")]
    fn bursts(seconds: usize) -> Vec<f32> {
        let rate = usize::try_from(ANALYSIS_RATE).unwrap();
        let mut sound = vec![0.0_f32; seconds * rate];
        let mut at = rate / 10;
        let mut n: usize = 1;
        while at < sound.len() {
            let long = rate / 20 + (n * 7919) % (rate / 5);
            for (k, sample) in sound.iter_mut().skip(at).take(long).enumerate() {
                let phase = (k * (300 + n % 7 * 90)) as f32 / rate as f32;
                *sample = 0.5 * (phase * std::f32::consts::TAU).sin();
            }
            at += long + rate / 10 + (n * 104_729) % (rate / 3);
            n += 1;
        }
        sound
    }

    #[test]
    fn media_are_laid_by_their_sound_at_the_lag_that_it_is_found_at_and_one_silent_is_told() {
        let event = bursts(40);
        let rate = usize::try_from(ANALYSIS_RATE).unwrap();
        // The second recording starts 7 s and 400 samples into the first.
        let later = 7 * rate + 400;
        let second = event[later..].to_vec();
        let media = [timed("m1", None), timed("m2", None), timed("m3", None)];
        let sounds = [Some(event), Some(second), Some(vec![0.0; 30 * rate])];
        let (placed, unsynced) = laid_out(&media, SyncBy::Sound, Vec::from(sounds));
        let starts: Vec<(usize, i64)> = placed
            .iter()
            .map(|(at, start)| (*at, clavilux_sync::in_scale(*start, ANALYSIS_RATE).ticks))
            .collect();
        // Bound (a guess until run): to a sample or two of where the second was cut.
        assert_eq!(starts[0], (0, 0));
        assert_eq!(starts[1].0, 1);
        let off = starts[1].1 - i64::try_from(later).unwrap();
        assert!(off.abs() <= 2, "{off}");
        assert_eq!(unsynced.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [2]);
    }
}
