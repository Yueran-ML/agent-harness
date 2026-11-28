//! What models make, as the renderer of the render cache draws it (video spec §0.12, §10.6): a
//! frame of the work done unasked drawn with a stand-in for what a model makes is dropped before
//! it is read back and never written, its keys left out of the plan until the derived cache is
//! written, the engine's video parts are attached, or the table is another; drawn again once
//! the derived cache holds what it lacked, it is made. Where a test needs an adapter and there
//! is none, it is skipped, unless `COLUMBINA_REQUIRE_GPU` is 1. No file of a model is run.

use std::sync::atomic::AtomicBool;

use columbina_cache::key::Memo;
use columbina_cache::{Engine as Card, Key, Kind};
use columbina_lut::Roots;
use columbina_model::motion::{Motion, MotionEstimation};
use columbina_model::project::{Clip, Project, Track, TrackKind};
use columbina_model::render_cache::{CacheMode, Mark as Marked};
use columbina_model::retime::RetimeProcess;
use columbina_model::shared::shared;
use columbina_model::{Speed, Time};
use serde_json::json;

use super::*;
use crate::video_ai::jobs::VideoJobs;
use crate::video_ai::made::{speed_warp, Picture};
use crate::video_ai::store::{Encoding, Series, SeriesId, Stores};
use crate::video_ai::{Hooks, VideoParts};

/// The largest side of a texture that the keys of these tests are made for.
const MOST: u32 = 8192;

#[test]
fn the_keys_of_a_frame_of_a_stand_in_wait_until_the_derived_cache_is_written_or_the_table_is_another(
) {
    let stores = Stores::in_memory();
    let (one, two) = (Key::from_bytes([1; 16]), Key::from_bytes([2; 16]));
    let mut aside = Aside::default();
    aside.set(7, [one], Some(stores.written()));
    assert!(aside.holds(&one));
    assert!(!aside.holds(&two));
    // Nothing written, of the same table: they wait.
    assert!(!aside.lapsed(7, true));
    assert!(aside.holds(&one));
    // A chunk written to the derived cache: they are planned again.
    let id = SeriesId::new("warp", &"0".repeat(64), json!({"model": "a fake"}));
    let series = Series::open(&stores, &id, 1, Encoding::Raw).unwrap();
    series.put(0, &[1, 2, 3]).unwrap();
    series.flush().unwrap();
    assert!(aside.lapsed(7, true));
    assert!(!aside.holds(&one));
    // Another table lets them go too.
    aside.set(7, [two], Some(stores.written()));
    assert!(aside.lapsed(8, true));
    assert!(!aside.holds(&two));
    // Left aside while the engine's video parts were not attached: planned again once they are.
    aside.set(9, [one], None);
    assert!(!aside.lapsed(9, false));
    assert!(aside.lapsed(9, true));
}

/// What the thread of the keys would hand on of `project`, drawn as on a software adapter.
fn made_of(project: &Project) -> Made {
    let project = Arc::new(project.clone());
    let roots = Roots {
        project: None,
        library: Vec::new(),
    };
    let engine = Card::of_this_build(true);
    let table = Table::of_timeline(&project, 0, (engine, MOST), &roots, &mut Memo::default())
        .expect("the timeline is there");
    Made {
        table: Arc::new(table),
        project,
        engine,
        most: MOST,
        roots,
    }
}

/// The sample with the media of `Sample::Bt709Limited` (640 × 360, 25 frames a second): on a
/// timeline of 64 × 36 at its rate, c1 of it, from its first picture, 12 frames at half its
/// speed, retimed by Optical Flow and drawn by Speed Warp, marked to be cached (it is drawn
/// through an intermediate picture of its source, RC16). None where the media cannot be made.
fn warped() -> Option<Project> {
    let made = crate::test_media::media(crate::test_media::Sample::Bt709Limited)?;
    let facts = columbina_media::probe(&made.path).unwrap();
    let mut project = Project::sample();
    project.media[0].path = made.path.to_string_lossy().into_owned();
    project.media[0].facts = facts.clone();
    let from = Time {
        ticks: 0,
        scale: facts.duration.scale,
    };
    let mut clip = Clip::of_media("c1", "m1", from, 0, 12);
    clip.speed = Speed { num: 1, den: 2 };
    clip.retime_process = RetimeProcess::OpticalFlow;
    clip.ai.motion = Some(Motion {
        estimation: Some(MotionEstimation::SpeedWarpBetter),
        range: None,
    });
    clip.cache.fusion_output = Marked::On;
    let timeline = &mut project.timelines[0];
    (timeline.width, timeline.height) = (64, 36);
    timeline.rate = facts.video.as_ref().unwrap().rate;
    timeline.tracks = shared(vec![
        Track::new("V1", TrackKind::Video).with_clips(vec![clip])
    ]);
    project.cache.mode = CacheMode::Smart;
    Some(project)
}

#[test]
fn a_frame_of_a_stand_in_is_dropped_before_it_is_read_back_and_made_once_its_series_is_written() {
    let Some(project) = warped() else {
        return;
    };
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let made = made_of(&project);
    // Frame 1 shows the place 0.5, halfway from picture 0 to picture 1.
    let key = made
        .table
        .keys()
        .clip_frame("c1", 1)
        .expect("c1 is kept by the cache");
    let due = Due {
        frame: 1,
        layers: vec![("c1".into(), key, Kind::Smart)],
        span: None,
    };
    let mut maker = Maker::new(Graphics::new(), LutPlaces::with_library(dir.path(), vec![]));
    // The hooks of its readers are off: the in-between is a stand-in, and nothing is drawn.
    assert_eq!(
        maker.make(&made, &due, &|| false).err(),
        Some(Halt::Provisional)
    );

    // With the engine's video parts attached and the in-between made, the frame is made.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let playing = Arc::new(AtomicBool::new(false));
    let parts = VideoParts::for_tests(dir.path(), Arc::new(VideoJobs::new()), &runtime, &playing);
    let hooks = Hooks::default();
    hooks.attach(&parts);
    let drawing = maker.drawing.as_mut().expect("made by the first frame");
    drawing.sources.set_video(hooks.clone(), Wanted::Preview);
    drawing.drawn_for = None;
    // Not made yet: a stand-in again, and its job asked as the engine's own.
    assert_eq!(
        maker.make(&made, &due, &|| false).err(),
        Some(Halt::Provisional)
    );
    assert!(parts
        .jobs
        .list()
        .iter()
        .any(|job| job["kind"] == "speed_warp"));
    let clip = &project.timelines[0].tracks[0].clips[0];
    let media = &project.media[0];
    let video = media.facts.video.as_ref().unwrap();
    let device = parts.ai.device_of(speed_warp::MODEL);
    let id = speed_warp::warp_id(&project, clip, media, device);
    let picture = Picture::of(&columbina_pixels::Plane::new(
        video.width,
        video.height,
        [0.5, 0.5, 0.5, 1.0],
    ));
    let series = Series::open(&parts.stores, &id, speed_warp::CHUNK, speed_warp::ENCODING).unwrap();
    series
        .put(speed_warp::warp_item(0, 0.5), &picture.to_bytes())
        .unwrap();
    series.flush().unwrap();
    let drawn = maker.make(&made, &due, &|| false).unwrap();
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].key, key);
}
