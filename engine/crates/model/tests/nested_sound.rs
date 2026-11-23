//! What a clip of sound that is cut from a track of another timeline (`Source::Nested`) sounds
//! of: the pieces of the clips of that track over the samples that it reads, each by its own
//! clip, moved onto the samples of its own timeline, with both gains.

use columbina_model::resolve::{audio_between, samples_at, sources_between, AudioPiece};
use columbina_model::shared::shared;
use columbina_model::{
    apply, Angle, AudioParam, Clip, Multicam, Op, Project, Rate, SyncBy, Time, Timeline, Track,
    TrackKind,
};

/// A place `ticks` into the media of the sample, in the ticks of its scale.
const fn at(ticks: i64) -> Time {
    Time {
        ticks,
        scale: 15360,
    }
}

/// The sample, with another timeline, `t2`, of 25 frames a second and of the samples a second
/// of the sample's, whose track `A2` holds `c3`, the sound of the sample's media from its start
/// over frames 0 to 99, at `inner_db`; and, on `A1` of `t1` at frame 100 for 50 frames, `c4`,
/// cut from `A2` from its frame 10, at `outer_db`.
fn project(inner_db: f64, outer_db: f64) -> Project {
    let mut project = Project::sample();
    let mut other = Timeline::new("t2", "Angles", Rate { num: 25, den: 1 });
    other.sample_rate = project.timelines[0].sample_rate;
    let mut inner = Clip::of_media("c3", "m1", at(0), 0, 100);
    inner.gain_db = AudioParam::Fixed(inner_db);
    other.tracks = shared(vec![
        Track::new("A2", TrackKind::Audio).with_clips(vec![inner])
    ]);
    // A multicam clip, whose angles are its tracks: a clip is cut from no other timeline.
    other.multicam = Some(Multicam {
        angles: other
            .tracks
            .iter()
            .enumerate()
            .map(|(at, track)| Angle {
                name: format!("Angle {}", at + 1),
                video: (track.kind == TrackKind::Video).then(|| track.id.clone()),
                audio: (track.kind == TrackKind::Audio).then(|| track.id.clone()),
            })
            .collect(),
        sync: SyncBy::Timecode,
        bin: None,
    });
    project.timelines.push(other.into());
    project.next_id = 20;
    let begins = Time {
        ticks: 10 * 1024,
        scale: 25600,
    };
    let mut nested = Clip::of_nested("c4", "t2", "A2", begins, 100, 50);
    nested.gain_db = AudioParam::Fixed(outer_db);
    let insert = Op::InsertClip {
        timeline: "t1".into(),
        track: "A1".into(),
        clip: nested,
    };
    apply(&mut project, insert).unwrap();
    project
}

/// The pieces of `t1` that are within `c4`.
fn within(project: &Project) -> Vec<AudioPiece> {
    let timeline = &project.timelines[0];
    audio_between(timeline, project, 0, i64::MAX)
        .into_iter()
        .filter(|piece| piece.outer.as_ref().is_some_and(|outer| outer.clip == "c4"))
        .collect()
}

#[test]
fn a_clip_of_sound_cut_from_another_timeline_gives_the_pieces_of_its_track_moved_onto_its_own() {
    let project = project(0.0, 0.0);
    let pieces = within(&project);
    assert_eq!(pieces.len(), 1);
    let piece = &pieces[0];
    let rate = project.timelines[0].sample_rate;
    let samples = |frame: i64| samples_at(frame, Rate { num: 25, den: 1 }, rate);
    // It sounds on the samples of `c4`, frames 100 to 149 of `t1`, and is of `c3`, by its own
    // id, of the media of `c3`, on the track of `c4`.
    assert_eq!((piece.from, piece.to), (samples(100), samples(150)));
    assert_eq!(
        (
            piece.clip.as_str(),
            piece.track.as_str(),
            piece.media.as_str()
        ),
        ("c3", "A1", "m1")
    );
    let outer = piece.outer.as_ref().unwrap();
    assert_eq!(outer.timeline, "t2");
    // Sample `s` of `t1` reads what sample `s - shift` of `t2` reads: frame 100 of `t1` is
    // frame 10 of `t2`.
    assert_eq!(outer.shift, samples(100) - samples(10));
    // And it reads the media where `t2` itself reads it at frame 10.
    let other = &project.timelines[1];
    let own = sources_between(other, &project, samples(10), samples(60));
    assert_eq!(own.len(), 1);
    assert_eq!(
        (piece.source_start, piece.speed, piece.reverse),
        (own[0].source_start, own[0].speed, own[0].reverse)
    );
}

#[test]
fn the_gain_of_a_piece_inside_another_timeline_is_that_of_both_clips() {
    let project = project(-6.0, -6.0);
    let pieces = within(&project);
    let piece = &pieces[0];
    let middle = i64::midpoint(piece.from, piece.to);
    let half = 10f64.powf(-6.0 / 20.0);
    let both = half * half;
    #[allow(clippy::cast_possible_truncation, reason = "a gain")]
    let both = both as f32;
    assert!(
        (piece.gain.at(middle) - both).abs() < 1e-4,
        "{}",
        piece.gain.at(middle)
    );
    // At 0 dB on the clip itself, the gain is that of the clip inside alone.
    let alone = project_with_outer_at(0.0);
    let piece = &within(&alone)[0];
    #[allow(clippy::cast_possible_truncation, reason = "a gain")]
    let half = half as f32;
    assert!((piece.gain.at(middle) - half).abs() < 1e-4);
}

/// [`project`] with the clip inside at -6 dB and `c4` at `outer_db`.
fn project_with_outer_at(outer_db: f64) -> Project {
    project(-6.0, outer_db)
}

#[test]
fn the_fades_of_the_clip_itself_shape_the_pieces_inside_it() {
    let mut project = project(0.0, 0.0);
    // `c4` fades in over its first 10 frames: half way, the piece inside is at half its gain
    // or less (by the curve of the fade), and at the end of the fade it is whole.
    project.timelines[0].tracks[1].clips[1].fade_in = 10;
    let piece = &within(&project)[0];
    let rate = project.timelines[0].sample_rate;
    let samples = |frame: i64| samples_at(frame, Rate { num: 25, den: 1 }, rate);
    assert!(piece.gain.at(samples(100)) < 1e-3);
    assert!(piece.gain.at(samples(105)) < 0.99);
    assert!((piece.gain.at(samples(120)) - 1.0).abs() < 1e-4);
}

#[test]
fn a_clip_of_sound_cut_from_another_timeline_at_another_speed_is_not_heard_yet() {
    let mut project = project(0.0, 0.0);
    project.timelines[0].tracks[1].clips[1].speed = columbina_model::Speed { num: 2, den: 1 };
    assert_eq!(within(&project), [] as [AudioPiece; 0]);
}
