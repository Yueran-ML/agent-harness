//! Auto Align Clips: clips moved onto the one of the first track by the timecode of their
//! sources or by the sound of their media (synthetic signals), linked clips moved once, and
//! what cannot be aligned told with why.
//!
//! Bounds (guesses until run): a lag by sound found to within a sample of 8000 a second, which
//! rounds to the frame expected at 25 frames a second.

use columbina_model::project::{Track, TrackKind};
use columbina_model::{Rate, Timecode};
use columbina_sync::ANALYSIS_RATE;

use super::*;

const RATE: Rate = Rate { num: 25, den: 1 };

/// The sample's media `m1` as `id`, with the timecode `frame` at 25 frames a second.
fn timed(id: &str, frame: Option<i64>) -> Media {
    let mut media = Media::clone(&Project::sample().media[0]);
    id.clone_into(&mut media.id);
    media.facts.timecode = frame.map(|frame| Timecode {
        frame,
        drop_frame: false,
    });
    media
}

/// A clip `id` of media `media` from `start` for `length` frames, from `skip` seconds into it.
fn clip(id: &str, media: &str, start: i64, length: i64, skip: i64) -> Clip {
    let source_in = Time {
        ticks: skip * 15_360,
        scale: 15_360,
    };
    Clip::of_media(id, media, source_in, start, length)
}

/// A project of `media` and a timeline `t9` with a track of each of `clips`, in order.
fn project_of(media: Vec<Media>, clips: Vec<Clip>) -> Project {
    let mut project = Project::sample();
    project.media = columbina_model::shared::shared(media);
    let mut timeline = Timeline::new("t9", "Aligned", RATE);
    timeline.tracks = clips
        .into_iter()
        .enumerate()
        .map(|(at, clip)| {
            let mut track = Track::new(format!("V{}", at + 1), TrackKind::Video);
            track.clips.push(clip.into());
            columbina_model::Shared::new(track)
        })
        .collect();
    project.timelines.push(timeline.into());
    project
}

/// The clips moved, by how much and how surely, and those not, with why.
type Moved = (Vec<(String, i64, f64)>, Vec<(String, &'static str)>);

/// The clips of `ids` of `t9` aligned by timecode.
fn by_timecode_of(project: &Project, ids: &[&str]) -> Moved {
    let timeline = project.timelines.iter().find(|t| t.id == "t9").unwrap();
    let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
    let (asked, media) = asked_of(project, timeline, &ids).unwrap();
    moves(&asked, RATE, &by_clock(&media))
}

#[test]
fn clips_are_moved_onto_the_one_of_the_first_track_by_the_timecode_of_their_sources() {
    // m2 starts two seconds after m1 on the clock; its clip shows it from one second in.
    let project = project_of(
        vec![timed("m1", Some(90_000)), timed("m2", Some(90_050))],
        vec![clip("c1", "m1", 100, 200, 0), clip("c2", "m2", 0, 200, 1)],
    );
    // Asked the other way about: the reference is still the clip of the first track.
    let (moved, unsynced) = by_timecode_of(&project, &["c2", "c1"]);
    // c2 shows m2 at the clock of m1's frame 75 at its first frame: it goes to 100 + 75.
    assert_eq!(moved, [("c2".to_owned(), 175, 1.0)]);
    assert_eq!(unsynced, [] as [(String, &str); 0]);
    let timeline = project.timelines.iter().find(|t| t.id == "t9").unwrap();
    let ids = ["c2".to_owned(), "c1".to_owned()];
    let (asked, _) = asked_of(&project, timeline, &ids).unwrap();
    assert_eq!(asked[0].id, "c1");
    assert_eq!(edits("t9", &asked, &moved).len(), 1);
}

#[test]
fn a_clip_without_timecode_or_time_in_common_stays_where_it_is_and_is_told() {
    let project = project_of(
        vec![
            timed("m1", Some(90_000)),
            timed("m2", None),
            timed("m3", Some(90_000 + 25 * 3600)),
        ],
        vec![
            clip("c1", "m1", 0, 100, 0),
            clip("c2", "m2", 0, 100, 0),
            clip("c3", "m3", 0, 100, 0),
        ],
    );
    let (moved, unsynced) = by_timecode_of(&project, &["c1", "c2", "c3"]);
    assert_eq!(moved, [] as [(String, i64, f64); 0]);
    assert_eq!(
        unsynced,
        [
            ("c2".to_owned(), "no_timecode"),
            ("c3".to_owned(), "no_overlap")
        ]
    );
}

#[test]
fn two_clips_on_one_track_are_refused_and_a_title_or_a_retimed_clip_is_told() {
    let mut project = project_of(
        vec![timed("m1", Some(90_000)), timed("m2", Some(90_000))],
        vec![clip("c1", "m1", 0, 100, 0), clip("c2", "m2", 0, 100, 0)],
    );
    let timeline = project.timelines.iter_mut().find(|t| t.id == "t9").unwrap();
    timeline.tracks[1].clips[0].speed = Speed { num: 2, den: 1 };
    timeline.tracks[0]
        .clips
        .push(clip("c3", "m2", 200, 50, 0).into());
    let timeline = project.timelines.iter().find(|t| t.id == "t9").unwrap();
    let refused = asked_of(&project, timeline, &["c1".into(), "c3".into()]).unwrap_err();
    assert_eq!(refused.data.unwrap()["reason"], "same_track");
    let (moved, unsynced) = by_timecode_of(&project, &["c1", "c2"]);
    assert_eq!(moved, [] as [(String, i64, f64); 0]);
    assert_eq!(unsynced, [("c2".to_owned(), "retimed")]);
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
fn clips_are_moved_onto_the_one_of_the_first_track_by_the_sound_of_their_media() {
    let rate = usize::try_from(ANALYSIS_RATE).unwrap();
    // m2 starts 4 s into m1: both clips from their starts, c1 at frame 50, c2 at frame 0.
    let event = bursts(30);
    let second = event[4 * rate..].to_vec();
    let project = project_of(
        vec![timed("m1", None), timed("m2", None)],
        vec![clip("c1", "m1", 50, 300, 0), clip("c2", "m2", 0, 300, 0)],
    );
    let timeline = project.timelines.iter().find(|t| t.id == "t9").unwrap();
    let (asked, media) = asked_of(&project, timeline, &["c1".into(), "c2".into()]).unwrap();
    let mut heard = sync_job::InMemory::new(vec![Some(event), Some(second)]);
    let mut unread = Vec::new();
    let pairs =
        sync_job::matched(&media, &mut heard, &[(0, 1)], &mut unread, &mut || true).unwrap();
    let (moved, unsynced) = moves(&asked, RATE, &by_sound(media.len(), &pairs, &unread));
    // m2's start lies 4 s (100 frames) into m1, which starts at frame 50.
    assert_eq!(moved.len(), 1);
    assert_eq!((moved[0].0.as_str(), moved[0].1), ("c2", 150));
    assert!(moved[0].2 > 0.5, "{moved:?}");
    assert_eq!(unsynced, [] as [(String, &str); 0]);
}

#[test]
fn a_clip_whose_sound_matches_nothing_stays_where_it_is_and_is_told() {
    let rate = usize::try_from(ANALYSIS_RATE).unwrap();
    let project = project_of(
        vec![timed("m1", None), timed("m2", None)],
        vec![clip("c1", "m1", 0, 300, 0), clip("c2", "m2", 0, 300, 0)],
    );
    let timeline = project.timelines.iter().find(|t| t.id == "t9").unwrap();
    let (asked, media) = asked_of(&project, timeline, &["c1".into(), "c2".into()]).unwrap();
    let mut heard = sync_job::InMemory::new(vec![Some(bursts(20)), Some(vec![0.0; 20 * rate])]);
    let mut unread = Vec::new();
    let pairs =
        sync_job::matched(&media, &mut heard, &[(0, 1)], &mut unread, &mut || true).unwrap();
    let (moved, unsynced) = moves(&asked, RATE, &by_sound(media.len(), &pairs, &unread));
    assert_eq!(moved, [] as [(String, i64, f64); 0]);
    assert_eq!(unsynced, [("c2".to_owned(), "silent")]);
}

#[test]
fn a_clip_linked_to_one_that_moves_moves_with_it_and_has_no_move_of_its_own() {
    let mut first = clip("c1", "m1", 100, 200, 0);
    let mut picture = clip("c2", "m2", 0, 200, 1);
    let mut sound = clip("c3", "m2", 0, 200, 1);
    first.link = None;
    picture.link = Some("g1".into());
    sound.link = Some("g1".into());
    let project = project_of(
        vec![timed("m1", Some(90_000)), timed("m2", Some(90_050))],
        vec![first, picture, sound],
    );
    let (moved, _) = by_timecode_of(&project, &["c1", "c2", "c3"]);
    assert_eq!(
        moved,
        [("c2".to_owned(), 175, 1.0), ("c3".to_owned(), 175, 1.0)]
    );
    let timeline = project.timelines.iter().find(|t| t.id == "t9").unwrap();
    let ids = ["c1".to_owned(), "c2".to_owned(), "c3".to_owned()];
    let (asked, _) = asked_of(&project, timeline, &ids).unwrap();
    assert_eq!(edits("t9", &asked, &moved).len(), 1);
}
