//! The AI Music Editor's job (video spec §15.7, D27; Reference Manual 20, p. 977): `music_edit
//! {timeline, clip, length}` works out how a clip of music is cut to `length` frames, as up to four
//! plans of changes that the page applies by `transaction.apply`, one step.
//!
//! - **The clip** is one of a track of sound, cut from media that has sound, played at its own
//!   speed and forward, that ends in no transition (the edit could not keep it): its music is the
//!   stretch of its media that it plays.
//! - **Beats.** The media's own (`media.ai.beats`, where its analysis is of the file that the media
//!   is now), else found in the job as the job `beats` finds them (Beat This, else the DSP) and
//!   committed as that job commits them, `set_media_ai {beats}`, one step, so that the next ask (as
//!   Live Trim is dragged) finds them; the options then hold at the revision of that commit, which
//!   `video.job.finished` tells, as it changes no clip and no id. Of beats that tell no downbeats,
//!   one is taken every bar of the meter. A clip of fewer than two beats fails as `no_beats`.
//! - **Plans.** The stretch's sound at 22 050 Hz, mono, read a block at a time into the features of
//!   `clavilux_ai::sound::music`, whose jumps and plans are asked for `length` in seconds.
//! - **Laid on the timeline** ([`laid`], [`changes_of`]): the pieces one after another from the
//!   clip's start, each starting where the music has played to by then, to the nearest frame;
//!   each but the last from its beat in the media (the first from the clip's own start), and the
//!   last laid back from where it ends in its media (the clip's own end where the plan keeps the
//!   ending), so that the ending is played to its last tick. The clip itself is the first piece
//!   (`trim_clip`, its fade out moved to the last piece by `set_clip`), and each other piece a copy
//!   of it (`insert_clip`, named `$music1`, `$music2`, … within the transaction, in no group,
//!   without its markers, with no fade but the last's fade out). At each seam where the next
//!   piece's media holds as much before it, a crossfade (`add_transition`, `crossfade`) of the
//!   frames nearest to 20 ms (at least one) ends at the seam, so that the next piece's downbeat is
//!   heard whole. Each plan is tried on the snapshot that the job read (`super::simulated`): one
//!   that a transaction would refuse (no room after the clip on its track, a handle that the media
//!   lacks) is left out, and at most four are given.
//! - **Result**: `{options: [{length, jumps, ending, changes}], revision, bpm, meter, made}`:
//!   `length` the frames that the clip's pieces then last, `revision` that of the snapshot, `made`
//!   whether the job found the beats. Its check: the project's next id, the clip's track and the
//!   media (its file and its beats) are as the job read them.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "frames, ticks and samples are counted in floats and back, far below where f64 loses \
              one"
)]

use clavilux_ai::sound::music::{self, Features, Music, Plan};
use clavilux_model::beats::{Beats, BeatsRef, BEATS_VERSION};
use clavilux_model::{Clip, Media, Project, Rate, Source, Time, Timeline, Track, TrackKind};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    cancelled, failed, fields, from_fault, progress, simulated, timeline_of, READING, WRITING,
};
use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::video_ai::edit::bins;
use crate::video_ai::jobs::VideoJobContext;
use crate::video_ai::media_io::Sound;
use crate::video_ai::store::analyses;

/// The sound read at a time (30 s).
const READ_US: i64 = 30_000_000;

/// How long a crossfade at a seam is meant to be (it lasts the frames nearest to it, at least
/// one).
const CROSSFADE_SECONDS: f64 = 0.020;

/// `music_edit` of `clip` of `timeline` to `length` frames (see the head of this module).
///
/// # Errors
/// As [`super::run_music_edit`].
pub(super) fn run(
    context: &mut VideoJobContext<'_>,
    timeline: &str,
    clip: &str,
    length: i64,
) -> Result<JobOutcome, JobFailure> {
    if length < 1 {
        return Err(fields("a clip of music is cut to one frame or more"));
    }
    let (project, revision) = {
        let state = context.parts.state.blocking_lock();
        (state.snapshot(), state.revision())
    };
    let found = Found::of(&project, timeline, clip)?;
    let (beats, reference, made) = beats_of(context, found.media)?;
    let music = found.music(&beats, reference.meter);
    if music.beats.len() < 2 {
        return Err(no_beats(
            &found.media.id,
            "the clip plays fewer than two of them",
        ));
    }
    let vectors = vectors(context, found.media, &music)?;
    let jumps = music::jumps(&music, &vectors);
    let target = seconds(length, found.timeline.rate);
    let plans = music::planned(&music, &jumps, target, music::MOST_PLANS * 2, &mut || {
        !context.cancelled()
    })
    .ok_or_else(cancelled)?;
    (context.progress)(progress(WRITING, 0.0));
    let options = options(&project, &found, &plans);
    (context.progress)(progress(WRITING, 1.0));
    let mut result = json!({
        "options": options,
        "revision": revision,
        "bpm": reference.bpm,
        "meter": reference.meter,
        "made": made.is_some(),
    });
    if options.is_empty() && !plans.is_empty() {
        result["reason"] = json!("no_room");
    }
    Ok(JobOutcome {
        changes: made.into_iter().collect(),
        check: found.check(&project),
        result,
        unrecorded: false,
    })
}

/// The clip of music that the job cuts, and what it is cut from.
pub(super) struct Found<'a> {
    pub(super) timeline: &'a Timeline,
    pub(super) track: &'a Track,
    pub(super) clip: &'a Clip,
    pub(super) media: &'a Media,
    /// Where the clip begins in its media.
    pub(super) source_in: Time,
}

impl<'a> Found<'a> {
    /// The clip `id` of `timeline` of `project`.
    ///
    /// # Errors
    /// There is no such timeline or clip, or the clip is not of a track of sound, cut from media,
    /// played at its own speed and forward, ending in no transition (`job_fields`); its media is
    /// not in the project (`no_media`), or has no sound (`no_beats`).
    pub(super) fn of(
        project: &'a Project,
        timeline: &str,
        id: &str,
    ) -> Result<Found<'a>, JobFailure> {
        let (_, timeline) = timeline_of(project, timeline)?;
        let held = timeline.tracks.iter().find_map(|track| {
            track
                .clips
                .iter()
                .find(|clip| clip.id == id)
                .map(|clip| (&**track, &**clip))
        });
        let Some((track, clip)) = held else {
            return Err(fields(&format!(
                "there is no clip {id} on the timeline {}",
                timeline.id
            )));
        };
        if track.kind != TrackKind::Audio {
            return Err(fields(&format!("clip {id} is not on a track of sound")));
        }
        let Source::Media { media, source_in } = &clip.source else {
            return Err(fields(&format!("clip {id} is not cut from media")));
        };
        if clip.speed.num != clip.speed.den || clip.reverse || clip.retime.is_some() {
            return Err(fields(&format!(
                "clip {id} plays at another speed than its media's, or backward"
            )));
        }
        if track
            .transitions
            .iter()
            .any(|transition| transition.left == clip.id)
        {
            return Err(fields(&format!(
                "clip {id} ends in a transition, which its music could not keep: take it away first"
            )));
        }
        let media = project
            .media
            .iter()
            .find(|one| one.id == *media)
            .map(|one| &**one)
            .ok_or_else(|| no_media(media))?;
        if media.facts.audio.is_none() {
            return Err(no_beats(&media.id, "it has no sound"));
        }
        Ok(Found {
            timeline,
            track,
            clip,
            media,
            source_in: *source_in,
        })
    }

    /// The music of the clip by `beats` of its media, of `meter` beats a bar where they tell no
    /// downbeats.
    fn music(&self, beats: &Beats, meter: u8) -> Music {
        let start = seconds_of(self.source_in);
        let end = start + seconds(self.clip.length, self.timeline.rate);
        Music::within(&beats.beats_us, &beats.downbeats, meter, start, end)
    }

    /// Whether the project is as the job read it: its next id, the clip's track and the media,
    /// its file and its beats.
    fn check(&self, project: &Project) -> Box<dyn Fn(&Project) -> bool + Send> {
        let next_id = project.next_id;
        let media = self.media.id.clone();
        let identity = self.media.identity.digest.clone();
        let beats = self.media.ai.beats.clone();
        let timeline = self.timeline.id.clone();
        let track = self.track.clone();
        Box::new(move |project: &Project| {
            let media_same = project.media.iter().any(|one| {
                one.id == media && one.identity.digest == identity && one.ai.beats == beats
            });
            let track_same = project
                .timelines
                .iter()
                .filter(|one| one.id == timeline)
                .flat_map(|one| one.tracks.iter())
                .any(|one| **one == track);
            project.next_id == next_id && media_same && track_same
        })
    }
}

/// The beats of `media`: its own where it has them, of the file that it is now; else those that
/// the job `beats` finds, with the change that it commits.
///
/// # Errors
/// What the job `beats` fails with (`no_beats`, `model`, `failed`, `cancelled`); the analysis
/// cannot be read (`failed`).
fn beats_of(
    context: &mut VideoJobContext<'_>,
    media: &Media,
) -> Result<(Beats, BeatsRef, Option<Value>), JobFailure> {
    if let Some(reference) = &media.ai.beats {
        let read = analyses::get_of::<Beats>(
            &context.parts.pixels,
            &reference.digest,
            "beats",
            BEATS_VERSION,
        )
        .ok()
        .filter(|beats| beats.media == media.identity.digest);
        if let Some(beats) = read {
            return Ok((beats, reference.clone(), None));
        }
    }
    let asked = json!({"kind": "beats", "media": media.id});
    let found = bins::run_beats(context, &asked)?;
    let unknown = || failed("the beats were found, and not what they are");
    let change = found.changes.into_iter().next().ok_or_else(unknown)?;
    let reference = change
        .get("beats")
        .and_then(|value| BeatsRef::deserialize(value).ok())
        .ok_or_else(unknown)?;
    let beats = analyses::get_of::<Beats>(
        &context.parts.pixels,
        &reference.digest,
        "beats",
        BEATS_VERSION,
    )
    .map_err(from_fault)?;
    Ok((beats, reference, Some(change)))
}

/// The vector of each beat of `music`, of its media's sound.
///
/// # Errors
/// The sound cannot be read (`failed`); the job was cancelled.
fn vectors(
    context: &mut VideoJobContext<'_>,
    media: &Media,
    music: &Music,
) -> Result<Vec<[f32; music::VECTOR]>, JobFailure> {
    let mut sound = Sound::open(media, music::RATE, 1).map_err(from_fault)?;
    let (from, to) = (micros_of(music.start), micros_of(music.end));
    let mut features = Features::new(music::RATE, from as f64 / 1e6, music);
    let mut at = from;
    while at < to {
        if context.cancelled() {
            return Err(cancelled());
        }
        let next = (at + READ_US).min(to);
        let block = sound.read(at, next).map_err(from_fault)?;
        features.push(&block);
        let share = (next - from) as f64 / (to - from).max(1) as f64;
        (context.progress)(progress(READING, share));
        at = next;
    }
    Ok(features.finish())
}

/// The options of `plans` of the clip of `found`: each laid on the timeline and tried on
/// `project`, those that a transaction would refuse left out, at most four.
fn options(project: &Project, found: &Found<'_>, plans: &[Plan]) -> Vec<Value> {
    let rate = found.timeline.rate;
    let mut options = Vec::new();
    for plan in plans {
        let pieces = laid(found.clip, rate, found.source_in, plan);
        let changes = changes_of(
            &found.timeline.id,
            &found.track.id,
            found.clip,
            &pieces,
            rate,
        );
        if simulated(project, &changes).is_err() {
            continue;
        }
        let length = pieces
            .last()
            .map_or(0, |last| last.start + last.length - found.clip.start);
        options.push(json!({
            "length": length,
            "jumps": plan.jumps.len(),
            "ending": plan.ending,
            "changes": changes,
        }));
        if options.len() == music::MOST_PLANS {
            break;
        }
    }
    options
}

/// A piece of the music laid on the timeline: the frame that it starts at, the frames that it
/// lasts, and where it begins in its media.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Piece {
    pub(super) start: i64,
    pub(super) length: i64,
    pub(super) source_in: Time,
}

/// The pieces of `plan` laid on the timeline of `rate` from the start of `clip`, which begins at
/// `source_in` in its media (see the head of this module).
pub(super) fn laid(clip: &Clip, rate: Rate, source_in: Time, plan: &Plan) -> Vec<Piece> {
    let fps = f64::from(rate.num) / f64::from(rate.den.max(1));
    let scale = source_in.scale;
    let ticks = |seconds: f64| (seconds * f64::from(scale)).round() as i64;
    let count = plan.pieces.len();
    let Some(&[last_from, last_to]) = plan.pieces.last() else {
        return Vec::new();
    };
    // Where each piece starts, and where the last ends: where the music has played to by then.
    let mut bounds: Vec<i64> = Vec::with_capacity(count + 1);
    bounds.push(clip.start);
    let mut played = 0.0;
    for [from, to] in &plan.pieces {
        played += to - from;
        bounds.push(clip.start + (played * fps).round() as i64);
    }
    // The last piece is laid back from where it ends in its media.
    let end = if plan.ending {
        source_in.ticks + rate.ticks_of(clip.length, scale)
    } else {
        ticks(last_to)
    };
    if count > 1 {
        let length = ((last_to - last_from) * fps - 1e-6).ceil().max(1.0) as i64;
        let start = bounds[count] - length;
        if start > bounds[count - 2] {
            bounds[count - 1] = start;
        }
    }
    plan.pieces
        .iter()
        .enumerate()
        .map(|(at, [from, _])| {
            let start = bounds[at];
            let length = (bounds[at + 1] - start).max(1);
            let begins = if at == 0 {
                source_in
            } else if at + 1 == count {
                Time {
                    ticks: end - rate.ticks_of(length, scale),
                    scale,
                }
            } else {
                Time {
                    ticks: ticks(*from),
                    scale,
                }
            };
            Piece {
                start,
                length,
                source_in: begins,
            }
        })
        .collect()
}

/// The frames of a crossfade at a seam on a timeline of `rate`: those nearest to 20 ms, at least
/// one.
pub(super) fn crossfade(rate: Rate) -> i64 {
    let fps = f64::from(rate.num) / f64::from(rate.den.max(1));
    ((CROSSFADE_SECONDS * fps).round() as i64).max(1)
}

/// The changes that lay `pieces` of `clip` on `track` of `timeline` (of `rate`), as a transaction
/// applies them (see the head of this module): none where the pieces are the clip as it is.
pub(super) fn changes_of(
    timeline: &str,
    track: &str,
    clip: &Clip,
    pieces: &[Piece],
    rate: Rate,
) -> Vec<Value> {
    let mut changes = Vec::new();
    let Some(first) = pieces.first() else {
        return changes;
    };
    let several = pieces.len() > 1;
    if several && (clip.fade_out != 0 || clip.audio_fade_out.is_some()) {
        changes.push(json!({
            "op": "set_clip",
            "timeline": timeline,
            "id": clip.id,
            "fade_out": 0,
            "audio_fade_out": null,
        }));
    }
    if first.start != clip.start || first.length != clip.length {
        changes.push(json!({
            "op": "trim_clip",
            "timeline": timeline,
            "id": clip.id,
            "start": first.start,
            "length": first.length,
        }));
    }
    let names: Vec<String> = (0..pieces.len())
        .map(|at| {
            if at == 0 {
                clip.id.clone()
            } else {
                format!("$music{at}")
            }
        })
        .collect();
    let copy = copied(clip);
    for (at, piece) in pieces.iter().enumerate().skip(1) {
        let mut made = copy.clone();
        made["id"] = json!(names[at]);
        made["start"] = json!(piece.start);
        made["length"] = json!(piece.length);
        made["source"]["in"] = json!(piece.source_in);
        if at + 1 == pieces.len() {
            made["fade_out"] = json!(clip.fade_out);
            made["audio_fade_out"] = json!(clip.audio_fade_out);
        }
        changes.push(json!({
            "op": "insert_clip",
            "timeline": timeline,
            "track": track,
            "clip": made,
        }));
    }
    let fade = crossfade(rate);
    for (at, pair) in pieces.windows(2).enumerate() {
        let (left, right) = (pair[0], pair[1]);
        let handle = rate.ticks_of(fade, right.source_in.scale);
        if left.length >= fade && right.length >= fade && right.source_in.ticks >= handle {
            changes.push(json!({
                "op": "add_transition",
                "timeline": timeline,
                "track": track,
                "transition": {
                    "id": "",
                    "kind": "crossfade",
                    "left": names[at],
                    "right": names[at + 1],
                    "length": fade,
                    "align": "end",
                },
            }));
        }
    }
    changes
}

/// `clip` as a copy of it is added: in no group, faded neither in nor out, without its markers.
fn copied(clip: &Clip) -> Value {
    let mut copy = serde_json::to_value(clip).unwrap_or(Value::Null);
    if let Value::Object(fields) = &mut copy {
        fields.insert("link".to_owned(), Value::Null);
        fields.insert("fade_in".to_owned(), json!(0));
        fields.insert("fade_out".to_owned(), json!(0));
        fields.insert("audio_fade_in".to_owned(), Value::Null);
        fields.insert("audio_fade_out".to_owned(), Value::Null);
        fields.remove("markers");
    }
    copy
}

/// Frames of a timeline of `rate` in seconds.
fn seconds(frames: i64, rate: Rate) -> f64 {
    frames as f64 * f64::from(rate.den) / f64::from(rate.num.max(1))
}

/// A time of the model in seconds.
fn seconds_of(time: Time) -> f64 {
    time.ticks as f64 / f64::from(time.scale.max(1))
}

/// Seconds as whole microseconds.
fn micros_of(seconds: f64) -> i64 {
    (seconds * 1e6).round() as i64
}

/// The failure of a job whose media `id` is not in the project.
fn no_media(id: &str) -> JobFailure {
    JobFailure {
        reason: "no_media",
        message: format!("there is no media {id} in the project"),
        result: Some(json!({ "media": id })),
    }
}

/// The failure of a job on media `id` in which no beats are found.
fn no_beats(id: &str, why: &str) -> JobFailure {
    JobFailure {
        reason: "no_beats",
        message: format!("no beats were found in media {id}: {why}"),
        result: Some(json!({ "media": id })),
    }
}
