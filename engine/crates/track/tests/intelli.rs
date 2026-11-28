//! `IntelliTrack` (the video spec §14.6): a crosshair placed at each frame by a fake model along a
//! known motion, coarsely, and found there by the point tracker's Lucas–Kanade.
//!
//! Written without a build (2026-11-28) and not run yet. Its one bound is a guess until it runs:
//!
//! | bound | value | of |
//! |---|---|---|
//! | [`SUBPIXEL`] | 0.1 pixel | how far a crosshair found may be from where the blob is |

#![allow(
    clippy::float_cmp,
    reason = "the places compared whole are those that the tests gave, as they gave them"
)]

mod support;

use std::sync::atomic::AtomicBool;

use columbina_track::{
    run_intelli, run_watching, Coarse, Components, Direction, Job, Luma, Mat3, PointOptions,
    Region, Report, Step, TrackData, TrackError, Tracker,
};
use support::{render_with, Look};

/// How far a crosshair found may be from where the blob is (a guess until the tests run).
const SUBPIXEL: f64 = 0.1;

const W: usize = 256;
const H: usize = 192;

/// Where the blob is in the first frame.
const BLOB: [f64; 2] = [100.0, 80.0];

/// How far the model puts the crosshair from the blob, frame after frame, as a model that sees the
/// frames small puts it: within 8 pixels.
const OFF: [[f64; 2]; 3] = [[2.5, -1.5], [-3.0, 2.0], [1.0, 3.0]];

/// A dim, faintly textured ground with a bright round blob at `at`.
fn scene(at: [f64; 2]) -> impl Fn([f64; 2]) -> f64 {
    move |p: [f64; 2]| {
        let ground = 0.25 + 0.02 * (p[0] * 0.31).sin() * (p[1] * 0.27).cos();
        let d2 = (p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2);
        ground + 0.6 * (-d2 / (2.0 * 4.0 * 4.0)).exp()
    }
}

/// How far the scene has moved at frame `k`: 3 pixels across and 1.5 down a frame.
fn shift(k: i64) -> [f64; 2] {
    let k = f64::from(i32::try_from(k).unwrap());
    [3.0 * k, 1.5 * k]
}

/// Where the blob is at frame `k`.
fn truth(k: i64) -> [f64; 2] {
    let d = shift(k);
    [BLOB[0] + d[0], BLOB[1] + d[1]]
}

fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Frames 0 to `last` of the scene moving, with a little noise, the blob covered by a flat square
/// at the frames of `covered`.
fn frames(last: i64, covered: &[i64]) -> Vec<Luma> {
    let scene = scene(BLOB);
    (0..=last)
        .map(|k| {
            let d = shift(k);
            let at = truth(k);
            let flat = move |p: [f64; 2]| {
                ((p[0] - at[0]).abs() <= 20.0 && (p[1] - at[1]).abs() <= 20.0).then_some(0.25)
            };
            let motion = Mat3::translation(d[0], d[1]);
            let look = Look {
                noise: 0.01,
                seed: u64::try_from(k).unwrap(),
                ..Look::default()
            };
            if covered.contains(&k) {
                render_with(&scene, W, H, &motion, look, Some(&flat))
            } else {
                render_with(&scene, W, H, &motion, look, None)
            }
        })
        .collect()
}

/// A fake model of points, of the one crosshair on the blob: it puts it [`OFF`] away from the
/// blob, 12 pixels away at the frames of `far`, says it is hidden at the frames of `hidden`,
/// nothing at those of `silent`, and two places at those of `twice`; and keeps the frames that it
/// was asked of, in order, with the crosshairs that it was given.
#[derive(Default)]
struct Fake {
    hidden: Vec<i64>,
    far: Vec<i64>,
    silent: Vec<i64>,
    twice: Vec<i64>,
    asked: Vec<(i64, Vec<[f64; 2]>)>,
}

impl Fake {
    /// Where it puts the crosshair at `frame`.
    fn placed(&self, frame: i64) -> [f64; 2] {
        let at = truth(frame);
        let off = if self.far.contains(&frame) {
            [12.0, 0.0]
        } else {
            OFF[usize::try_from(frame).unwrap() % OFF.len()]
        };
        [at[0] + off[0], at[1] + off[1]]
    }

    fn coarse(&mut self, frame: i64, points: &[[f64; 2]]) -> Option<Vec<Coarse>> {
        self.asked.push((frame, points.to_vec()));
        if self.silent.contains(&frame) {
            return None;
        }
        let said = Coarse {
            at: self.placed(frame),
            occluded: self.hidden.contains(&frame),
        };
        let times = if self.twice.contains(&frame) { 2 } else { 1 };
        Some(vec![said; times])
    }

    /// The frames that it was asked of, in order.
    fn frames(&self) -> Vec<i64> {
        self.asked.iter().map(|(frame, _)| *frame).collect()
    }
}

/// A track of `IntelliTrack` of the crosshair on the blob from `start`, over frames 0 to `last`.
fn job(start: i64, last: i64, direction: Direction) -> Job {
    Job {
        tracker: Tracker::Intelli {
            points: vec![truth(start)],
            options: PointOptions::default(),
        },
        components: Components::default(),
        region: Region::rect(80.0, 60.0, 120.0, 100.0),
        start,
        first: 0,
        last,
        direction,
    }
}

/// `job` tracked by `IntelliTrack` over `frames`, its model `fake`.
fn intelli(job: &Job, frames: &[Luma], fake: &mut Fake) -> (TrackData, Report) {
    let mut data = TrackData::new(BLOB, [W, H]);
    let report = run_intelli(
        job,
        &mut data,
        &mut |f| usize::try_from(f).ok().and_then(|i| frames.get(i)).cloned(),
        &mut |frame: i64, points: &[[f64; 2]]| fake.coarse(frame, points),
        &AtomicBool::new(false),
        &mut |_: i64, _: &Step, _: &TrackData| {},
    )
    .expect("a track");
    (data, report)
}

#[test]
fn a_crosshair_placed_coarsely_is_found_to_a_fraction_of_a_pixel_and_again_after_it_was_hidden() {
    let hidden = vec![6, 7, 8];
    let frames = frames(14, &hidden);
    let mut fake = Fake {
        hidden: hidden.clone(),
        ..Fake::default()
    };
    let (data, report) = intelli(&job(0, 14, Direction::Forward), &frames, &mut fake);
    // The frames at which it was hidden are lost, and no others.
    assert_eq!((report.frames, report.lost), (14, 3));
    let path = &data.points()[0];
    for k in 0..=14 {
        if hidden.contains(&k) {
            // A crosshair hidden keeps no place at the frame, and the frame no sample.
            assert_eq!(path.get(&k), None, "frame {k}");
            assert!(!data.has_sample(k), "frame {k}");
            continue;
        }
        let found = path[&k];
        assert!(apart(found, truth(k)) < SUBPIXEL, "frame {k}: {found:?}");
        let m = data.motion_at(k);
        assert!(
            (m.pan - shift(k)[0]).abs() < SUBPIXEL && (m.tilt - shift(k)[1]).abs() < SUBPIXEL,
            "frame {k}: {m:?}"
        );
    }
    // The curves bridge the frames at which it was hidden by a line, which this motion goes along.
    let m = data.motion_at(7);
    assert!(
        (m.pan - shift(7)[0]).abs() < SUBPIXEL && (m.tilt - shift(7)[1]).abs() < SUBPIXEL,
        "{m:?}"
    );
    // The model is asked first at the frame that the track starts from, with the crosshair
    // there, then at each frame in turn, with where it was found at the frame before, or, while
    // it was hidden, where the model last put it.
    assert_eq!(fake.frames(), (0..=14).collect::<Vec<_>>());
    assert_eq!(fake.asked[0].1, [truth(0)]);
    assert!(apart(fake.asked[2].1[0], truth(1)) < SUBPIXEL);
    assert_eq!(fake.asked[7].1, [fake.placed(6)]);
    assert_eq!(fake.asked[9].1, [fake.placed(8)]);
    assert!(apart(fake.asked[10].1[0], truth(9)) < SUBPIXEL);
}

#[test]
fn a_crosshair_that_the_model_puts_too_far_or_that_is_covered_where_it_is_put_is_not_found_there() {
    // At frame 4 the model puts it 12 pixels from the blob; at frame 9 the blob is covered, and
    // the model says that it is seen.
    let frames = frames(12, &[9]);
    let mut fake = Fake {
        far: vec![4],
        ..Fake::default()
    };
    let (data, report) = intelli(&job(0, 12, Direction::Forward), &frames, &mut fake);
    assert_eq!((report.frames, report.lost), (12, 2));
    let path = &data.points()[0];
    assert_eq!((path.get(&4), path.get(&9)), (None, None));
    // It is found again at the next frame, with its window as it was where it was last found.
    for k in [3, 5, 8, 10, 12] {
        assert!(apart(path[&k], truth(k)) < SUBPIXEL, "frame {k}");
    }
}

#[test]
fn each_way_starts_the_model_again_and_a_frame_that_it_says_nothing_of_is_followed_alone() {
    let frames = frames(10, &[]);
    // Nothing at frame 7, and two places of the one crosshair at frame 3, which is as nothing.
    let mut fake = Fake {
        silent: vec![7],
        twice: vec![3],
        ..Fake::default()
    };
    let (data, report) = intelli(&job(5, 10, Direction::ForwardAndBack), &frames, &mut fake);
    assert_eq!((report.frames, report.lost), (10, 0));
    // Forward to the last frame, then back from the playhead to the first: each way starts again
    // from the crosshair where the track started.
    assert_eq!(fake.frames(), [5, 6, 7, 8, 9, 10, 5, 4, 3, 2, 1, 0]);
    assert_eq!(fake.asked[6].1, [truth(5)]);
    // Frames 7 and 3 are followed by Lucas–Kanade alone, from where the crosshair would be had
    // it gone on as it went.
    let path = &data.points()[0];
    for k in 0..=10 {
        assert!(
            apart(path[&k], truth(k)) < SUBPIXEL,
            "frame {k}: {:?}",
            path[&k]
        );
    }
}

#[test]
fn without_a_model_the_crosshairs_of_intellitrack_are_the_point_trackers() {
    let frames = frames(8, &[]);
    let intelli = job(0, 8, Direction::Forward);
    let point = Job {
        tracker: Tracker::Point {
            points: vec![truth(0)],
            options: PointOptions::default(),
        },
        ..intelli.clone()
    };
    let watched = |job: &Job| {
        let mut data = TrackData::new(BLOB, [W, H]);
        run_watching(
            job,
            &mut data,
            &mut |f| usize::try_from(f).ok().and_then(|i| frames.get(i)).cloned(),
            &AtomicBool::new(false),
            &mut |_: i64, _: &Step, _: &TrackData| {},
        )
        .expect("a track");
        data
    };
    let tracked = watched(&intelli);
    assert_eq!(tracked, watched(&point));
    assert!(apart(tracked.points()[0][&8], truth(8)) < SUBPIXEL);
}

#[test]
fn intellitrack_needs_a_crosshair_within_the_frame() {
    let frames = frames(2, &[]);
    let outside = Job {
        tracker: Tracker::Intelli {
            points: vec![[-4.0, 10.0]],
            options: PointOptions::default(),
        },
        ..job(0, 2, Direction::Forward)
    };
    let mut data = TrackData::new(BLOB, [W, H]);
    let error = run_intelli(
        &outside,
        &mut data,
        &mut |f| usize::try_from(f).ok().and_then(|i| frames.get(i)).cloned(),
        &mut |_: i64, _: &[[f64; 2]]| None,
        &AtomicBool::new(false),
        &mut |_: i64, _: &Step, _: &TrackData| {},
    )
    .unwrap_err();
    assert_eq!(error, TrackError::NoPoints);
}
