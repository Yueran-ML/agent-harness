//! `media.auto_sync_audio`: Auto Sync Audio (Reference Manual 20, pp. 438–443), the sound of
//! a recorder synced with the pictures of the cameras that it was recorded beside. Each picture
//! is synced with the recording that overlaps it most by timecode (the time reference of a
//! Broadcast Wave file), at once, or that its sound matches surest, as a job
//! ([`super::sync_job`]). A synced picture becomes a synced clip: the same container as a
//! multicam clip ([`columbina_model::multicam`]), a timeline of the picture on `V1` and the
//! recording where it was found, one angle that has both; with `append` the picture's own sound
//! is kept as a second angle of sound alone. The media are not changed. All the synced clips
//! are added in one transaction, one step of undo.

use std::time::Instant;

use columbina_model::multicam::LONGEST_ANGLE_NAME;
use columbina_model::project::{Clip, Media, Timeline, Track, TrackKind};
use columbina_model::shared::shared;
use columbina_model::span::frames_for_span;
use columbina_model::{Angle, Change, Multicam, Op, Rate, Shared, Speed, SyncBy, Time, Timecode};
use columbina_sync::{
    by_timecode, flicks_of, framed, overlap, Clock, Outcome, Pair, Reason, FLICKS,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::sync_job::{self, Teller, Unsynced};
use super::{tell_when_due, Connection, Engine, Kind, PreparedResult, Reply, WorkedOutError};
use crate::rpc::{self, Fault};

/// What `media.auto_sync_audio` takes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncAudio {
    media: Vec<String>,
    by: By,
    #[serde(default)]
    audio: Keep,
    #[serde(default)]
    bin: Option<String>,
    #[serde(default)]
    revision: Option<u64>,
}

/// What the media are synced by.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum By {
    Timecode,
    Waveform,
}

/// Whether a synced clip keeps the picture's own sound (Retain embedded audio, p. 438).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Keep {
    /// As a second angle of sound alone.
    #[default]
    Append,
    /// Left out.
    Replace,
}

/// How `media.auto_sync_audio` is called, as an error says it.
const TAKES: &str = r#"{"media": ["m1", "m2"], "by": "timecode" | "waveform", "audio"?: "append" | "replace", "bin"?: "b1", "revision"?: 12}"#;

/// The most media synced at once (we decide).
const MOST_MEDIA: usize = 64;

/// A picture synced with a recording: their places in the list of media, where the recording
/// starts after the picture (below 0 where before), and how surely.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Matched {
    picture: usize,
    recording: usize,
    lag: Time,
    confidence: f64,
}

/// What a sync is made of: the media, those of them that are pictures and those that are
/// recordings, and how the synced clips are made.
struct Plan {
    media: Vec<Media>,
    pictures: Vec<usize>,
    recordings: Vec<usize>,
    keep: Keep,
    bin: Option<String>,
    revision: Option<u64>,
}

impl Plan {
    /// The pictures and the recordings of `media`: those that move, and those of sound alone.
    ///
    /// # Errors
    /// None of either.
    fn of(
        media: Vec<Media>,
        keep: Keep,
        bin: Option<String>,
        revision: Option<u64>,
    ) -> Result<Self, Fault> {
        let moves = |one: &Media| one.facts.video.as_ref().is_some_and(|video| !video.still);
        let pictures: Vec<usize> = (0..media.len()).filter(|at| moves(&media[*at])).collect();
        let recordings: Vec<usize> = (0..media.len())
            .filter(|at| media[*at].facts.video.is_none() && media[*at].facts.audio.is_some())
            .collect();
        if pictures.is_empty() || recordings.is_empty() {
            let fault = Fault::params(
                "Auto Sync Audio takes pictures and recordings of sound alone, one of each at least"
                    .to_owned(),
            );
            return Err(fault.with_data(json!({"reason": "media"})));
        }
        Ok(Plan {
            media,
            pictures,
            recordings,
            keep,
            bin,
            revision,
        })
    }

    /// Each picture synced by timecode with the recording that it overlaps most; those that
    /// are not, with why.
    fn by_clock(&self) -> (Vec<Matched>, Vec<Unsynced>) {
        let mut matched = Vec::new();
        let mut unsynced = Vec::new();
        for &picture in &self.pictures {
            let facts = &self.media[picture].facts;
            let Some(clock) = Clock::of_facts(facts) else {
                unsynced.push((picture, "no_timecode"));
                continue;
            };
            let best = self
                .recordings
                .iter()
                .filter_map(|&recording| {
                    let theirs = &self.media[recording].facts;
                    let other = Clock::of_facts(theirs)?;
                    let aligned = by_timecode(clock, facts.duration, other, theirs.duration);
                    let shared = overlap(aligned.lag, facts.duration, theirs.duration);
                    (shared.ticks > 0).then_some((shared.ticks, recording, aligned.lag))
                })
                .max_by_key(|(shared, _, _)| *shared);
            if let Some((_, recording, lag)) = best {
                matched.push(Matched {
                    picture,
                    recording,
                    lag,
                    confidence: 1.0,
                });
            } else {
                unsynced.push((picture, "no_match"));
            }
        }
        (matched, unsynced)
    }

    /// The pairs of each picture with each recording, for a job to match.
    fn wanted(&self) -> Vec<(usize, usize)> {
        self.pictures
            .iter()
            .flat_map(|&picture| {
                self.recordings
                    .iter()
                    .map(move |&recording| (picture, recording))
            })
            .collect()
    }

    /// Each picture synced by sound with the recording that its sound matched surest, from
    /// what a job found (`pairs`, and `read`, the media whose sound could not be read); those
    /// that are not, with why.
    fn by_sound(&self, pairs: &[Pair], read: &[Unsynced]) -> (Vec<Matched>, Vec<Unsynced>) {
        let mut matched = Vec::new();
        let mut unsynced = Vec::new();
        for &picture in &self.pictures {
            if let Some((_, why)) = read.iter().find(|(at, _)| *at == picture) {
                unsynced.push((picture, *why));
                continue;
            }
            let mine = pairs.iter().filter(|pair| pair.first == picture);
            let best = mine
                .clone()
                .filter_map(|pair| match pair.outcome {
                    Outcome::Aligned(aligned) => Some((pair.second, aligned)),
                    Outcome::Failed(_) => None,
                })
                .max_by(|(_, a), (_, b)| a.confidence.total_cmp(&b.confidence));
            if let Some((recording, aligned)) = best {
                matched.push(Matched {
                    picture,
                    recording,
                    lag: aligned.lag,
                    confidence: aligned.confidence,
                });
                continue;
            }
            let failed = |reason: Reason| {
                mine.clone()
                    .any(|pair| pair.outcome == Outcome::Failed(reason))
            };
            let why = if failed(Reason::LowConfidence) {
                "low_confidence"
            } else if failed(Reason::Silent) {
                "silent"
            } else {
                "no_match"
            };
            unsynced.push((picture, why));
        }
        (matched, unsynced)
    }

    /// The synced clip of `matched`, as a timeline with an empty id, to be added as it is
    /// (`Op::AddTimeline`).
    fn synced(&self, matched: &Matched, by: SyncBy) -> Timeline {
        let picture = &self.media[matched.picture];
        let recording = &self.media[matched.recording];
        let video = picture.facts.video.as_ref();
        let rate = video.map_or(Rate { num: 25, den: 1 }, |video| video.rate);
        let mut timeline = Timeline::new(String::new(), named(&picture.name, ""), rate);
        if let Some(video) = video {
            timeline.width = (video.width & !1).clamp(16, 16384);
            timeline.height = (video.height & !1).clamp(16, 16384);
        }
        timeline.start_timecode = picture
            .facts
            .timecode
            .filter(|timecode| timecode.check(rate, "start_timecode").is_ok())
            .unwrap_or_else(|| Timecode::hour(rate));
        let scale = picture.facts.duration.scale;
        let whole = frames_for_span(picture.facts.duration.ticks, Speed::ONE, rate, scale);
        let from_start = Time { ticks: 0, scale };
        let mut seen = Track::new("V1", TrackKind::Video);
        seen.clips.push(Shared::new(Clip::of_media(
            "",
            picture.id.clone(),
            from_start,
            0,
            whole,
        )));
        let mut tracks = vec![seen];
        let own = (self.keep == Keep::Append && picture.facts.audio.is_some()).then(|| {
            let mut heard = Track::new("A1", TrackKind::Audio);
            heard.clips.push(Shared::new(Clip::of_media(
                "",
                picture.id.clone(),
                from_start,
                0,
                whole,
            )));
            heard
        });
        let sound = if own.is_some() { "A2" } else { "A1" };
        let mut recorded = Track::new(sound, TrackKind::Audio);
        if let Some(clip) = recorded_clip(recording, matched.lag, rate) {
            recorded.clips.push(Shared::new(clip));
        }
        let mut angles = vec![Angle {
            name: named(&picture.name, ""),
            video: Some("V1".to_owned()),
            audio: Some(sound.to_owned()),
        }];
        if let Some(own) = own {
            angles.push(Angle {
                name: named(&picture.name, " camera"),
                video: None,
                audio: Some("A1".to_owned()),
            });
            tracks.push(own);
        }
        tracks.push(recorded);
        timeline.tracks = shared(tracks);
        timeline.multicam = Some(Multicam {
            angles,
            sync: by,
            bin: self.bin.clone().or_else(|| picture.bin.clone()),
        });
        timeline
    }
}

/// The name of an angle: `name` (`Angle` where it has none) and `then`, no longer than an
/// angle's name may be.
fn named(name: &str, then: &str) -> String {
    let name = if name.trim().is_empty() {
        "Angle"
    } else {
        name
    };
    let keep = LONGEST_ANGLE_NAME.saturating_sub(then.chars().count());
    let mut named: String = name.chars().take(keep).collect();
    named.push_str(then);
    named
}

/// The clip of `recording` that starts `lag` after the first frame of a timeline at `rate`
/// (before it where below 0): at the frame at or after where it was laid, what of it lies
/// before that passed over; none where nothing of it is left.
fn recorded_clip(recording: &Media, lag: Time, rate: Rate) -> Option<Clip> {
    let lag = Time {
        ticks: flicks_of(lag),
        scale: FLICKS,
    };
    let (start, skip) = if lag.ticks >= 0 {
        let framed = framed(lag, rate);
        (framed.frame, flicks_of(framed.skip))
    } else {
        (0, -lag.ticks)
    };
    let scale = recording.facts.duration.scale;
    let skipped = i64::try_from(i128::from(skip) * i128::from(scale) / i128::from(FLICKS)).ok()?;
    let length = frames_for_span(
        recording.facts.duration.ticks.saturating_sub(skipped),
        Speed::ONE,
        rate,
        scale,
    );
    let source_in = Time {
        ticks: skipped,
        scale,
    };
    (length > 0).then(|| Clip::of_media("", recording.id.clone(), source_in, start, length))
}

/// The name of the `n`th synced clip in its transaction.
fn local(n: usize) -> String {
    format!("$synced{n}")
}

/// The changes that add a synced clip of each of `matched`.
fn added(plan: &Plan, matched: &[Matched], by: SyncBy) -> Vec<Change> {
    matched
        .iter()
        .enumerate()
        .map(|(n, one)| {
            let mut timeline = plan.synced(one, by);
            timeline.id = local(n);
            Change::Op(Op::AddTimeline {
                timeline,
                index: None,
            })
        })
        .collect()
}

/// What `media.auto_sync_audio` answers, or its job tells as it is done, of the transaction
/// `result`.
fn answer(
    plan: &Plan,
    result: &PreparedResult,
    matched: &[Matched],
    unsynced: &[Unsynced],
) -> Value {
    let synced: Vec<Value> = matched
        .iter()
        .enumerate()
        .map(|(n, one)| {
            json!({
                "media": plan.media[one.picture].id,
                "audio": plan.media[one.recording].id,
                "timeline": result.names.get(&local(n)),
                "offset": {"ticks": flicks_of(one.lag), "scale": FLICKS},
                "confidence": one.confidence,
            })
        })
        .collect();
    json!({
        "revision": result.revision,
        "done": result.done,
        "next_id": result.next_id,
        "names": result.names,
        "clamped": result.clamped,
        "synced": synced,
        "unsynced": told(plan, unsynced),
    })
}

/// The media not synced as they are told: `{media, reason}` each.
fn told(plan: &Plan, unsynced: &[Unsynced]) -> Vec<Value> {
    unsynced
        .iter()
        .map(|(at, why)| json!({"media": plan.media[*at].id, "reason": why}))
        .collect()
}

/// The synced clips of what a job found by sound, made: how the job ended.
fn finished(plan: &Plan, teller: &Teller, kind: Kind, pairs: &[Pair], read: &[Unsynced]) -> Value {
    let (matched, unsynced) = plan.by_sound(pairs, read);
    if matched.is_empty() {
        return json!({
            "state": "failed",
            "method": "media.auto_sync_audio",
            "message": "none of the pictures could be synced",
            "reason": "unsynced",
            "unsynced": told(plan, &unsynced),
        });
    }
    let changes = added(plan, &matched, SyncBy::Sound);
    match teller.apply(kind, plan.revision, |_| Ok(changes)) {
        Ok(result) => {
            let mut done = answer(plan, &result, &matched, &unsynced);
            done["state"] = json!("done");
            done["method"] = json!("media.auto_sync_audio");
            done
        }
        Err(fault) => sync_job::refused("media.auto_sync_audio", &fault, &told(plan, &unsynced)),
    }
}

/// `media.auto_sync_audio`.
pub(super) async fn sync_audio(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: SyncAudio = rpc::params("media.auto_sync_audio", TAKES, params)?;
    if asked.media.len() < 2 || asked.media.len() > MOST_MEDIA {
        let fault = Fault::params(format!("2 to {MOST_MEDIA} media are synced at once"));
        return Err(fault.with_data(json!({"reason": "media"})).into());
    }
    let media = {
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
        media
    };
    let plan = Plan::of(media, asked.audio, asked.bin, asked.revision)?;
    if asked.by == By::Waveform {
        let wanted = plan.wanted();
        let media = plan.media.clone();
        let finish: sync_job::Finish = Box::new(
            move |teller: &Teller, kind: Kind, pairs: Vec<Pair>, read: Vec<Unsynced>| {
                finished(&plan, teller, kind, &pairs, &read)
            },
        );
        return sync_job::start(engine, connection, kind, id, media, wanted, finish);
    }
    let (matched, unsynced) = plan.by_clock();
    if matched.is_empty() {
        let fault = Fault::new(
            rpc::REFUSED,
            "none of the pictures could be synced".to_owned(),
        );
        let data = json!({"reason": "unsynced", "unsynced": told(&plan, &unsynced)});
        return Err(fault.with_data(data).into());
    }
    let changes = added(&plan, &matched, SyncBy::Timecode);
    let mut state = engine.state.lock().await;
    let applied =
        state.apply_changes_locked(kind, plan.revision, None, Instant::now(), |_| Ok(changes));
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
    let said = answer(&plan, &result, &matched, &unsynced);
    Ok(engine.finish(state, connection, rpc::result_line(id, &said)))
}

#[cfg(test)]
#[path = "auto_sync_tests.rs"]
mod tests;
