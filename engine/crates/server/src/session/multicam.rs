//! `multicam.create`: a multicam clip made of media (Create New Multicam Clip, Reference Manual
//! 20, pp. 890–891; see [`columbina_model::multicam`]). The media are laid on one clock by
//! their timecode, by their In or Out points, or by their sound ([`columbina_sync`]), each put
//! as an angle of its own on the tracks of a new timeline, which is added in one transaction
//! and so in one step of undo. Media that cannot be laid are told with why, and left out.
//!
//! By sound, the sound of each is read first, with the state let go, as a timeline that is
//! imported is: the call answers once all of it was read.

use std::path::Path;
use std::time::Instant;

use columbina_media::{AudioDecoder, AudioFormat};
use columbina_model::multicam::{make, AngleNames, Laid, MakeMulticam};
use columbina_model::project::Media;
use columbina_model::{Change, Op, Rate, SyncBy, Time, Timecode};
use columbina_sync::{
    by_mark, by_sound, by_timecode, coarse, features, fine, flicks_of, framed, judged, place,
    same_camera, Clock, CoarseOptions, Described, Feature, FineOptions, Method, Outcome, Pair,
    PlaceOptions, Reason, Rules, ANALYSIS_RATE, FLICKS,
};
use serde::Deserialize;
use serde_json::json;
use serde_json::value::RawValue;

use super::{tell_when_due, Connection, Engine, Kind, Reply, WorkedOutError};
use crate::rpc::{self, Fault};

/// What `multicam.create` takes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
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

/// Media of the list that is not laid, by its place in the list, and why.
type Unsynced = (usize, &'static str);

/// Where each of `media` that is laid starts, in [`FLICKS`] from the earliest, by its place in
/// the list; and those that are not, with why. By sound, `sounds` holds the sound of each,
/// mono at [`ANALYSIS_RATE`], where it was read.
fn laid_out(
    media: &[Media],
    sync: SyncBy,
    sounds: &[Option<Vec<f32>>],
) -> (Vec<(usize, Time)>, Vec<Unsynced>) {
    let mut unsynced: Vec<Unsynced> = Vec::new();
    // The media that the others are laid about: the first that can be laid.
    let mut about = None;
    let pairs = match sync {
        SyncBy::Timecode => {
            let clocks: Vec<Option<Clock>> =
                media.iter().map(|m| Clock::of_facts(&m.facts)).collect();
            about = clocks.iter().position(Option::is_some);
            star(&clocks, &mut unsynced, "no_timecode", |first, second| {
                let (a, b) = (&media[first].facts, &media[second].facts);
                let (Some(x), Some(y)) = (clocks[first], clocks[second]) else {
                    return Outcome::Failed(Reason::NoOverlap);
                };
                Outcome::Aligned(by_timecode(x, a.duration, y, b.duration))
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
        SyncBy::Sound => by_their_sound(media, sounds, &mut unsynced),
    };
    // By sound, the timeline is that of the most media that are joined to each other; else
    // none can be laid where none says where it lies.
    if sync != SyncBy::Sound && about.is_none() {
        return (Vec::new(), unsynced);
    }
    let options = PlaceOptions {
        about,
        ..PlaceOptions::default()
    };
    let placement = place(media.len(), &pairs, &options);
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
    let mut placed: Vec<(usize, Time)> = placement
        .placed
        .iter()
        .map(|placed| (placed.index, placed.at))
        .collect();
    placed.sort_by_key(|(at, _)| *at);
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

/// Every pair of the media whose sound was read, aligned by it as the crate of sync does: the
/// features of each made once, each pair judged, and the windows of those that are taken
/// measured. Media whose sound was not read is put in `unsynced`.
fn by_their_sound(
    media: &[Media],
    sounds: &[Option<Vec<f32>>],
    unsynced: &mut Vec<Unsynced>,
) -> Vec<Pair> {
    let rises: Vec<Option<columbina_sync::Features>> = sounds
        .iter()
        .map(|sound| {
            sound
                .as_ref()
                .and_then(|sound| features(sound, ANALYSIS_RATE, Feature::SpectralFlux).ok())
        })
        .collect();
    for (at, rise) in rises.iter().enumerate() {
        if rise.is_none() {
            let why = if media[at].facts.audio.is_none() {
                "no_audio"
            } else {
                "cannot_read"
            };
            unsynced.push((at, why));
        }
    }
    let mut pairs = Vec::new();
    for first in 0..media.len() {
        for second in first + 1..media.len() {
            let (Some(ours), Some(theirs)) = (&rises[first], &rises[second]) else {
                continue;
            };
            let (Some(a), Some(b)) = (&sounds[first], &sounds[second]) else {
                continue;
            };
            let found = coarse(ours, theirs, &CoarseOptions::default());
            let outcome = match judged(found) {
                Ok(found) => {
                    let track = found.in_samples(ANALYSIS_RATE);
                    let refined = fine(a, b, ANALYSIS_RATE, &track, &FineOptions::default());
                    let count = |len: usize| u64::try_from(len).unwrap_or(u64::MAX);
                    let (long, other) = (count(a.len()), count(b.len()));
                    let aligned = by_sound(ANALYSIS_RATE, long, other, &found, refined.as_ref());
                    Outcome::Aligned(aligned)
                }
                Err(why) => Outcome::Failed(why),
            };
            pairs.push(Pair {
                first,
                second,
                outcome,
            });
        }
    }
    pairs
}

/// The sound of `media`, mono at [`ANALYSIS_RATE`], from its time 0; none of media without
/// sound, or whose sound cannot be read.
fn sound_of(media: &Media) -> Option<Vec<f32>> {
    media.facts.audio.as_ref()?;
    let format = AudioFormat {
        rate: ANALYSIS_RATE,
        channels: 1,
    };
    let mut decoder = AudioDecoder::open(Path::new(&media.path), Some(format)).ok()?;
    let mut sound: Vec<f32> = Vec::new();
    while let Some(samples) = decoder.next().ok()? {
        let at = usize::try_from(samples.start).unwrap_or(0);
        if at > sound.len() {
            sound.resize(at, 0.0);
        }
        sound.extend_from_slice(&samples.data);
    }
    Some(sound)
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

/// `multicam.create`.
#[allow(
    clippy::too_many_lines,
    reason = "the media read, laid, and the transaction made of them, in turn"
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
    let (media, first_rate) = {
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
            media.push(found.clone());
        }
        let rate = project.timelines.first().map(|timeline| timeline.rate);
        (media, rate)
    };
    // By sound, the sound of each is read with the state let go.
    let sync = asked.sync;
    let read = tokio::task::spawn_blocking(move || {
        let sounds: Vec<Option<Vec<f32>>> = if sync == SyncBy::Sound {
            media.iter().map(sound_of).collect()
        } else {
            vec![None; media.len()]
        };
        let (placed, unsynced) = laid_out(&media, sync, &sounds);
        (media, placed, unsynced)
    });
    let (media, placed, unsynced) = read
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, format!("the engine failed: {error}")))?;
    let told: Vec<serde_json::Value> = unsynced
        .iter()
        .map(|(at, why)| json!({"media": media[*at].id, "reason": why}))
        .collect();
    if placed.is_empty() {
        let fault = Fault::new(rpc::REFUSED, "none of the media could be synced".to_owned());
        let data = json!({"reason": "unsynced", "unsynced": told});
        return Err(fault.with_data(data).into());
    }
    let rate = rate_of(
        &media,
        &placed,
        first_rate.unwrap_or(Rate { num: 25, den: 1 }),
    );
    let rules = asked.same_camera.unwrap_or(Rules::NONE);
    let angles: Vec<Vec<Laid>> = angles_of(&media, &placed, rules)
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
    let made = MakeMulticam {
        name,
        bin: asked.bin.clone(),
        sync,
        names: asked.angle_names,
        rate,
        start_timecode: start_of(&media, &placed, sync, rate),
        angles,
    };
    let mut state = engine.state.lock().await;
    let applied =
        state.apply_changes_locked(kind, asked.revision, None, Instant::now(), |project| {
            let mut timeline = make(project, &made).map_err(|error| {
                Fault::new(rpc::REFUSED, error.to_string()).with_data(json!(error))
            })?;
            MADE.clone_into(&mut timeline.id);
            Ok(vec![Change::Op(Op::AddTimeline {
                timeline,
                index: None,
            })])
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
    let answer = json!({
        "revision": result.revision,
        "done": result.done,
        "next_id": result.next_id,
        "names": result.names,
        "clamped": result.clamped,
        "timeline": result.names.get(MADE),
        "unsynced": told,
    });
    let line = rpc::result_line(id, &answer);
    Ok(engine.finish(state, connection, line))
}

#[cfg(test)]
mod tests {
    use columbina_model::Project;

    use super::*;

    /// The sample's media `m1`, as `id`, with the timecode `frame` at 25 frames a second.
    fn timed(id: &str, frame: Option<i64>) -> Media {
        let mut media = Project::sample().media[0].clone();
        id.clone_into(&mut media.id);
        media.facts.timecode = frame.map(|frame| Timecode {
            frame,
            drop_frame: false,
        });
        media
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
    fn media_are_laid_by_their_timecode_from_the_earliest_and_one_without_is_told() {
        let media = [
            timed("m1", Some(90_050)),
            timed("m2", Some(90_000)),
            timed("m3", None),
        ];
        let (placed, unsynced) = laid_out(&media, SyncBy::Timecode, &[None, None, None]);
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
        let (placed, unsynced) = laid_out(&media, SyncBy::In, &[None, None, None]);
        assert_eq!(frames(&placed), [(0, 50), (1, 0)]);
        assert_eq!(unsynced, [(2, "no_mark")]);
        let (_, by_out) = laid_out(&media, SyncBy::Out, &[None, None, None]);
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
        let (placed, unsynced) = laid_out(&media, SyncBy::Sound, &sounds);
        let starts: Vec<(usize, i64)> = placed
            .iter()
            .map(|(at, start)| (*at, columbina_sync::in_scale(*start, ANALYSIS_RATE).ticks))
            .collect();
        // Bound (a guess until run): to a sample or two of where the second was cut.
        assert_eq!(starts[0], (0, 0));
        assert_eq!(starts[1].0, 1);
        let off = starts[1].1 - i64::try_from(later).unwrap();
        assert!(off.abs() <= 2, "{off}");
        assert_eq!(unsynced.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [2]);
    }
}
