//! What models make, as the timeline monitor draws it (video spec §2, §10.1, §10.6): a frame
//! drawn with a stand-in for what a model makes is not exact, is not late, is never written to
//! the render cache, and is drawn again once the derived cache holds what it lacked, the frame
//! where playback stopped then written. Without an adapter the tests are skipped, unless
//! `COLUMBINA_REQUIRE_GPU` is 1. No file of a model is run.
//!
//! Bounds that are guesses until run: how long the keys, the writer and the monitor's next look
//! at the derived cache are waited for ([`WAITED`]).

use std::path::Path;
use std::time::{Duration, Instant};

use columbina_cache::{Budget, Store, Volume};
use columbina_model::fusion::{Composition, Input, Kind, Link, Node, NodeKind};
use columbina_model::motion::{Motion, MotionEstimation};
use columbina_model::retime::RetimeProcess;
use columbina_model::shared::shared;
use columbina_model::Speed;

use super::grades::{monitor, timeline_of};
use super::*;
use crate::play::cache::{Cache, Marks, Mode};
use crate::video_ai::draw::Wanted;
use crate::video_ai::jobs::VideoJobs;
use crate::video_ai::made::{speed_warp, Picture};
use crate::video_ai::store::Series;
use crate::video_ai::{Hooks, VideoParts};

/// How long the thread of the keys, the writer and the monitor's next look are waited for (a
/// guess until run).
const WAITED: Duration = Duration::from_secs(20);

/// A volume that has room.
struct Roomy;

impl Volume for Roomy {
    fn free_bytes(&self, _dir: &Path) -> std::io::Result<u64> {
        Ok(u64::MAX / 4)
    }
}

/// The settings of a project whose cache is Smart.
struct Smart;

impl Marks for Smart {
    fn mode(&self, _project: &Project) -> Mode {
        Mode::Smart
    }
}

/// The picture of the clip laid over a blue Background by half: a composition whose output
/// the render cache keeps.
fn over_blue() -> Composition {
    let mut behind = Node::new("bg", Kind::Background);
    if let NodeKind::Background(background) = &mut behind.kind {
        background.color.b = 1.0.into();
    }
    let mut over = Node::new("over", Kind::Merge);
    if let NodeKind::Merge(merge) = &mut over.kind {
        merge.blend = 0.5.into();
    }
    let mut composition = Composition {
        nodes: vec![
            Node::new("in", Kind::MediaIn),
            behind,
            over,
            Node::new("out", Kind::MediaOut),
        ],
        links: vec![
            Link::new("bg", "over", Input::Background),
            Link::new("in", "over", Input::Foreground),
            Link::new("over", "out", Input::Input),
        ],
    };
    composition.sort_links();
    composition
}

/// t1 of 64 × 36 at the rate of `media`: c1 of it, from its first picture, 20 frames at half its
/// speed, retimed by Optical Flow and drawn by Speed Warp, composed over blue.
fn warped(media: Media) -> Project {
    let rate = media.facts.video.as_ref().unwrap().rate;
    let from = Time {
        ticks: 0,
        scale: media.facts.duration.scale,
    };
    let mut clip = Clip::of_media("c1", &media.id, from, 0, 20);
    clip.speed = Speed { num: 1, den: 2 };
    clip.retime_process = RetimeProcess::OpticalFlow;
    clip.ai.motion = Some(Motion {
        estimation: Some(MotionEstimation::SpeedWarpBetter),
        range: None,
    });
    clip.fusion = Some(over_blue());
    let mut project = timeline_of(vec![clip], 64, 36);
    project.timelines[0].rate = rate;
    project.media = shared(vec![media]);
    project
}

#[test]
fn resizing_another_timeline_repaints_a_paused_auto_scaled_picture() {
    use columbina_model::super_scale::{OutputScale, OutputSuperScale};

    let Some(media) =
        crate::play::sources::tests::sample_of(crate::test_media::Sample::Bt709Limited)
    else {
        return;
    };
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let video = media.facts.video.as_ref().unwrap();
    let (width, height) = (video.width * 2, video.height * 2);
    let clip = Clip::of_media("c1", &media.id, Time { ticks: 0, scale: 1 }, 0, 4);
    let mut project = timeline_of(vec![clip], 64, 36);
    project.media = shared(vec![media]);
    project.ai.output_super_scale = Some(OutputSuperScale {
        mode: OutputScale::Auto,
        enhanced: false,
        sharpness: 0.5,
        noise: 0.5,
    });
    let mut other = (*project.timelines[0]).clone();
    other.id = "t2".into();
    project.timelines.push(other.into());
    assert_eq!(
        columbina_model::super_scale::in_force_all(&project),
        BTreeMap::new()
    );
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let parts = VideoParts::for_tests(
        dir.path(),
        Arc::new(VideoJobs::new()),
        &runtime,
        &Arc::new(AtomicBool::new(false)),
    );
    let hooks = Hooks::default();
    hooks.attach(&parts);
    let mut monitor = monitor(dir.path());
    monitor.sources.set_video(hooks.clone(), Wanted::Preview);
    monitor.use_video(&hooks);
    monitor.replace(1, Arc::new(project.clone()));
    monitor.draw(true, false).unwrap();
    monitor.finish_compiling();
    assert!(monitor.status.exact);
    assert!(!monitor.stand_ins.shown);

    // Apply the same operation as project.transact, then deliver its normal monitor command.
    // The active timeline, playhead, media settings and project Auto setting do not change.
    let op = serde_json::from_value(serde_json::json!({
        "op": "set_timeline", "id": "t2", "width": width, "height": height,
    }))
    .unwrap();
    columbina_model::ops::apply(&mut project, op).unwrap();
    assert_eq!(
        columbina_model::super_scale::in_force_all(&project)["m1"].factor,
        2
    );
    let project = Arc::new(project);
    monitor.apply(Command::Project(2, Arc::clone(&project)));
    assert!(
        monitor.stand_ins.shown,
        "the new Auto source has not been made yet"
    );
    assert!(
        !monitor.status.exact,
        "a paused picture is redrawn as provisional"
    );
    // The monitor asks no job of Super Scale itself: the session hands each revision to the
    // fill of the engine's own jobs (`fill::after`), which asks what this one wants, the media
    // scaled by the new factor.
    let wanted = crate::video_ai::fill::wanted_all(&project);
    assert!(
        wanted.iter().any(|job| job["kind"] == "super_scale"),
        "{wanted:?}"
    );
    parts.jobs.stop();
}

#[test]
fn a_paused_frame_of_a_nested_timeline_is_graded_with_the_masks_of_its_inner_clip() {
    use crate::video_ai::region::magic_mask::tests::{graded_against, most_apart};

    // The playback path of VG1: the monitor's own nested scene (`Worker::nested_scene`), not
    // the scene of an export. Without a card or ffmpeg it is skipped, unless
    // `COLUMBINA_REQUIRE_GPU` or `COLUMBINA_REQUIRE_FFMPEG` is 1: then it fails.
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let Some(media) = crate::test_media::media(crate::test_media::Sample::Fhd) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let parts = VideoParts::for_tests(
        dir.path(),
        Arc::new(VideoJobs::new()),
        &runtime,
        &Arc::new(AtomicBool::new(false)),
    );
    let hooks = Hooks::default();
    hooks.attach(&parts);
    let project = crate::video_ai::region::magic_mask::tests::nested_masked(&parts, &media.path);
    // The same project with the clip's grade taken away: what the source is, keyed or not.
    let mut plain = project.clone();
    plain.timelines[0].tracks[0].clips[0].grade = columbina_model::grade::Grade::default();
    // `timeline` of `project` paused at `frame` on a monitor of its own, read back as RGBA8,
    // and its width.
    let drawn = |project: &Project, timeline: &str, frame: i64| {
        let mut monitor = monitor(dir.path());
        monitor.sources.set_video(hooks.clone(), Wanted::Preview);
        monitor.use_video(&hooks);
        monitor.status.timeline = Some(timeline.into());
        monitor.replace(1, Arc::new(project.clone()));
        monitor.status.frame = Some(frame);
        monitor.draw(true, false).unwrap();
        monitor.finish_compiling();
        assert!(
            monitor.status.exact,
            "{timeline} at {frame}: {}",
            serde_json::to_string(&monitor.status).unwrap()
        );
        let target = monitor.current.as_ref().unwrap();
        (target.read_rgba().unwrap(), target.size().0 as usize)
    };
    // Paused at frame 0 of t9: inner frame 1 of t1, source frame 5, which is tracked.
    let (nested, width) = drawn(&project, "t9", 0);
    let (direct, _) = drawn(&project, "t1", 1);
    let (source, _) = drawn(&plain, "t1", 1);
    // Guessed until measured on the card, as for the export: the nested picture as the direct
    // one (it is drawn into a canvas of its own first); red raised on the keyed left; the right
    // as the source is.
    let apart = most_apart(&nested, &direct);
    assert!(apart <= 6, "{apart} apart");
    let (raised, counted, right) = graded_against(&direct, &source, width);
    assert!(
        counted > 0 && raised >= 3 * counted,
        "red raised by {raised} over {counted} pixels"
    );
    assert!(right <= 6, "the unkeyed right changed by {right}");
    parts.jobs.stop();
}

#[test]
fn a_frame_of_a_stand_in_is_neither_late_nor_written_and_is_drawn_again_once_its_series_is() {
    let Some(media) =
        crate::play::sources::tests::sample_of(crate::test_media::Sample::Bt709Limited)
    else {
        return;
    };
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let playing = Arc::new(AtomicBool::new(false));
    let parts = VideoParts::for_tests(dir.path(), Arc::new(VideoJobs::new()), &runtime, &playing);
    let hooks = Hooks::default();
    hooks.attach(&parts);
    // A monitor whose render cache is Smart, its readers and its grades given the hooks.
    let mut monitor = monitor(dir.path());
    let opened = Store::open(&dir.path().join("cache"), Budget::default()).unwrap();
    monitor.cache.attach(Some(Cache {
        store: Arc::new(Mutex::new(opened)),
        marks: Arc::new(Smart),
        volume: Arc::new(Roomy),
        hub: None,
    }));
    monitor.sources.set_video(hooks.clone(), Wanted::Preview);
    monitor.use_video(&hooks);
    let project = warped(media);
    monitor.replace(1, Arc::new(project.clone()));
    let until = Instant::now() + WAITED;
    while monitor.cache.table(1, 0).is_none() {
        assert!(Instant::now() < until, "the keys");
        std::thread::sleep(Duration::from_millis(2));
    }

    // Playback stops at frame 1, the place 0.5, halfway from picture 0 to picture 1: the
    // in-between is not made, and its stand-in, the optical flow, is drawn.
    monitor.status.frame = Some(1);
    monitor.status.playing = true;
    monitor.pause();
    monitor.draw(true, false).unwrap();
    monitor.finish_compiling();
    assert!(!monitor.status.exact, "a frame of a stand-in is not exact");
    assert_eq!(monitor.status.late, 0, "nor late");
    assert!(monitor.stand_ins.shown);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        monitor.cache.written(),
        0,
        "nor written to the render cache"
    );
    // Its job is asked as the engine's own.
    let asked = parts.jobs.list();
    assert!(
        asked
            .iter()
            .any(|job| job["kind"] == "speed_warp" && job["own"] == true),
        "{asked:?}"
    );

    // The in-between is made (as the job would make it) and kept: the monitor looks at the
    // derived cache, draws the frame again from it, exactly, and the frame where playback
    // stopped is written.
    let clip = &project.timelines[0].tracks[0].clips[0];
    let media = &project.media[0];
    let video = media.facts.video.as_ref().unwrap();
    let device = parts.ai.device_of(speed_warp::MODEL);
    let id = speed_warp::warp_id(&project, clip, media, device);
    let made = Picture::of(&columbina_pixels::Plane::new(
        video.width,
        video.height,
        [0.5, 0.5, 0.5, 1.0],
    ));
    let series = Series::open(&parts.stores, &id, speed_warp::CHUNK, speed_warp::ENCODING).unwrap();
    series
        .put(speed_warp::warp_item(0, 0.5), &made.to_bytes())
        .unwrap();
    series.flush().unwrap();
    let until = Instant::now() + WAITED;
    while monitor.stand_ins.shown {
        assert!(Instant::now() < until, "the frame drawn again");
        std::thread::sleep(Duration::from_millis(50));
        monitor.tick();
    }
    monitor.finish_compiling();
    assert!(monitor.status.exact, "drawn of the in-between made");
    assert_eq!(monitor.status.late, 0);
    while monitor.cache.written() < 1 {
        assert!(Instant::now() < until, "the frame written once it is exact");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_frame_of_a_clip_of_speed_warp_drawn_while_the_hooks_are_off_is_its_stand_in() {
    let Some(media) =
        crate::play::sources::tests::sample_of(crate::test_media::Sample::Bt709Limited)
    else {
        return;
    };
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // No hooks were given: the engine's video parts are not attached yet.
    let mut monitor = monitor(dir.path());
    monitor.replace(1, Arc::new(warped(media)));
    monitor.status.frame = Some(1);
    monitor.draw(true, false).unwrap();
    monitor.finish_compiling();
    assert!(!monitor.status.exact);
    assert!(monitor.stand_ins.shown);
    // On a picture, there is nothing between two to make: drawn as it always was.
    monitor.status.frame = Some(2);
    monitor.draw(true, false).unwrap();
    monitor.finish_compiling();
    assert!(monitor.status.exact);
    assert!(!monitor.stand_ins.shown);
}
