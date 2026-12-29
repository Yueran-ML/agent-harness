//! Auto Sync Audio: each picture synced with the recording that it overlaps most by timecode,
//! or that its sound matches (synthetic signals); a synced clip of a picture and its recording,
//! the camera's sound kept as a second angle or left out; and what could not be synced told.
//!
//! Bounds (guesses until run): a lag by sound found to within a sample of 8000 a second.

use clavilux_model::Project;
use clavilux_sync::ANALYSIS_RATE;

use super::*;

#[test]
fn desktop_requests_sync_audio() {
    let _: SyncAudio = crate::session::desktop_requests::read("media.auto_sync_audio");
}

const RATE: Rate = Rate { num: 25, den: 1 };

/// The sample's media `m1` as `id`: a picture of `seconds` seconds with sound, its timecode
/// `frame` at 25 frames a second.
fn picture(id: &str, frame: Option<i64>, seconds: i64) -> Media {
    let mut media = Media::clone(&Project::sample().media[0]);
    id.clone_into(&mut media.id);
    format!("{id}.mov").clone_into(&mut media.name);
    media.facts.timecode = frame.map(|frame| Timecode {
        frame,
        drop_frame: false,
    });
    media.facts.duration = Time {
        ticks: seconds * 48_000,
        scale: 48_000,
    };
    media
}

/// The sample's media `m1` as `id`, of sound alone, of `seconds` seconds, recorded from
/// `reference` seconds after midnight where it says so.
fn recording(id: &str, reference: Option<i64>, seconds: i64) -> Media {
    let mut media = picture(id, None, seconds);
    media.facts.video = None;
    media.facts.time_reference = reference.map(|seconds| Time {
        ticks: seconds * 48_000,
        scale: 48_000,
    });
    media
}

fn plan(media: Vec<Media>, keep: Keep) -> Plan {
    Plan::of(media, keep, None, None).unwrap()
}

#[test]
fn a_picture_is_synced_with_the_recording_that_it_overlaps_most_by_timecode() {
    // The picture starts at 01:00:00:00; one recording starts 5 s before it and runs a minute,
    // another an hour later.
    let media = vec![
        picture("m1", Some(90_000), 30),
        recording("m2", Some(3600 - 5), 60),
        recording("m3", Some(7200), 60),
        picture("m4", None, 30),
    ];
    let plan = plan(media, Keep::Append);
    let (matched, unsynced) = plan.by_clock();
    assert_eq!(matched.len(), 1);
    assert_eq!((matched[0].picture, matched[0].recording), (0, 1));
    assert_eq!(flicks_of(matched[0].lag), -5 * i64::from(FLICKS));
    assert_eq!(unsynced, [(3, "no_timecode")]);
}

#[test]
fn a_synced_clip_holds_the_picture_and_the_recording_and_keeps_the_cameras_sound_where_asked() {
    let media = vec![
        picture("m1", Some(90_000), 30),
        recording("m2", Some(3600 - 5), 60),
    ];
    let appended = plan(media.clone(), Keep::Append);
    let (matched, _) = appended.by_clock();
    let timeline = appended.synced(&matched[0], SyncBy::Timecode);
    let ids: Vec<&str> = timeline
        .tracks
        .iter()
        .map(|track| track.id.as_str())
        .collect();
    assert_eq!(ids, ["V1", "A1", "A2"]);
    let multicam = timeline.multicam.as_ref().unwrap();
    assert_eq!(multicam.angles.len(), 2);
    assert_eq!(multicam.angles[0].video.as_deref(), Some("V1"));
    assert_eq!(multicam.angles[0].audio.as_deref(), Some("A2"));
    assert_eq!(multicam.angles[1].name, "m1.mov camera");
    assert_eq!(multicam.angles[1].audio.as_deref(), Some("A1"));
    // The recording started 5 s before the picture: it starts with it, 5 s into itself.
    let recorded = &timeline.tracks[2].clips[0];
    assert_eq!(recorded.start, 0);
    assert_eq!(
        recorded.source_in(),
        Some(Time {
            ticks: 5 * 48_000,
            scale: 48_000
        })
    );
    assert_eq!(timeline.start_timecode.frame, 90_000);

    let replaced = plan(media, Keep::Replace);
    let timeline = replaced.synced(&matched[0], SyncBy::Timecode);
    let ids: Vec<&str> = timeline
        .tracks
        .iter()
        .map(|track| track.id.as_str())
        .collect();
    assert_eq!(ids, ["V1", "A1"]);
    let multicam = timeline.multicam.as_ref().unwrap();
    assert_eq!(multicam.angles.len(), 1);
    assert_eq!(multicam.angles[0].audio.as_deref(), Some("A1"));
    assert_eq!(
        timeline.tracks[1].clips[0].media().map(String::as_str),
        Some("m2")
    );
}

#[test]
fn a_recording_that_starts_after_the_picture_starts_at_its_frame_with_less_than_a_frame_passed_over(
) {
    let recording = recording("m2", None, 60);
    // 2 s and a hundredth after the picture: frame 50, a hundredth passed over at 25 a second.
    let lag = Time {
        ticks: 2 * 48_000 + 480,
        scale: 48_000,
    };
    let clip = recorded_clip(&recording, lag, RATE).unwrap();
    assert_eq!(clip.start, 51);
    let skipped = clip.source_in().unwrap();
    // The frame 51 starts 2.04 s in: 0.03 s of the recording lies before it.
    assert_eq!(skipped.ticks * 100, 3 * i64::from(skipped.scale));
}

#[test]
fn without_a_picture_or_a_recording_nothing_is_synced() {
    let refused = Plan::of(
        vec![picture("m1", None, 10), picture("m2", None, 10)],
        Keep::Append,
        None,
        None,
    );
    assert_eq!(
        refused.err().and_then(|fault| fault.data),
        Some(json!({"reason": "media"}))
    );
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
fn a_picture_is_synced_by_sound_with_the_recording_that_matches_and_one_that_does_not_is_told() {
    let rate = usize::try_from(ANALYSIS_RATE).unwrap();
    // The recorder ran 3 s before camera A; camera B heard something else.
    let event = bursts(40);
    let camera = event[3 * rate..].to_vec();
    // What camera B heard: the same kind of sound, played backwards.
    let elsewhere: Vec<f32> = event.iter().rev().take(33 * rate).copied().collect();
    let media = vec![
        picture("m1", None, 37),
        picture("m2", None, 33),
        recording("m3", None, 40),
    ];
    let plan = plan(media, Keep::Replace);
    assert_eq!(plan.wanted(), [(0, 2), (1, 2)]);
    let mut heard = sync_job::InMemory::new(vec![Some(camera), Some(elsewhere), Some(event)]);
    let mut read = Vec::new();
    let pairs = sync_job::matched(
        &plan.media,
        &mut heard,
        &plan.wanted(),
        &mut read,
        &mut || true,
    )
    .unwrap();
    let (matched, unsynced) = plan.by_sound(&pairs, &read);
    assert_eq!(matched.len(), 1);
    assert_eq!((matched[0].picture, matched[0].recording), (0, 2));
    // The recording starts 3 s before the picture: 24000 samples.
    let off = matched[0].lag.ticks * i64::from(ANALYSIS_RATE) / i64::from(matched[0].lag.scale)
        + 3 * i64::from(ANALYSIS_RATE);
    assert!(off.abs() <= 1, "{matched:?}");
    assert_eq!(unsynced.len(), 1);
    assert_eq!(unsynced[0].0, 1);
}
