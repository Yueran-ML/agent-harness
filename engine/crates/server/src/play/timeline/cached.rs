//! The render cache as the timeline monitor reads and writes it (RC8, RC14): the frame where
//! playback stops is written for the layers that the mode keeps, off the thread of the monitor,
//! which never waits for the store; a layer whose frame is in the cache is drawn from it as its
//! composition drew it, and its source is not read; an edit of what comes out of its
//! composition makes the frame miss, and one of its grade does not. Without an adapter the
//! tests are skipped, unless `COLUMBINA_REQUIRE_GPU` is 1.
//!
//! Bounds that are guesses until run: how long the keys, and the writing of an entry, are
//! waited for ([`WAITED`]).

use std::path::Path;
use std::time::{Duration, Instant};

use columbina_cache::{Budget, Store, Volume};
use columbina_model::fusion::{Composition, Input, Kind, Link, Node, NodeKind};
use columbina_model::shared::shared;

use super::grades::{colour, grey, monitor, timeline_of, ORANGE};
use super::*;
use crate::play::cache::{Cache, Hit, Marks, Mode, Unmarked};

/// How long the thread of the keys and the writer are waited for (a guess until run).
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

/// A monitor of no view whose render cache is in `dir`, its settings read by `marks`; and the
/// store of the cache.
fn cached_monitor(dir: &Path, marks: Arc<dyn Marks>) -> (Worker, Arc<Mutex<Store>>) {
    let mut monitor = monitor(dir);
    let opened = Store::open(&dir.join("cache"), Budget::default()).unwrap();
    let store = Arc::new(Mutex::new(opened));
    monitor.cache.attach(Some(Cache {
        store: Arc::clone(&store),
        marks,
        volume: Arc::new(Roomy),
        hub: None,
    }));
    (monitor, store)
}

/// The composition of the tests: the picture of the clip laid over a blue Background by half,
/// so that what comes out of it is a picture of its own.
fn half_over_blue(blend: f64) -> Composition {
    let mut behind = Node::new("bg", Kind::Background);
    if let NodeKind::Background(background) = &mut behind.kind {
        background.color.b = 1.0.into();
    }
    let mut over = Node::new("over", Kind::Merge);
    if let NodeKind::Merge(merge) = &mut over.kind {
        merge.blend = blend.into();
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

/// t1 of 64 × 36: on V1, c1, orange, over the frames 0 to 39, made smaller, its composition
/// [`half_over_blue`] of `blend`.
fn composed(blend: f64) -> Project {
    let mut clip = colour("c1", ORANGE, 0, 40);
    clip.fusion = Some(half_over_blue(blend));
    clip.transform.scale = 0.5.into();
    timeline_of(vec![clip], 64, 36)
}

/// `project`, the revision `revision`, given to `monitor`, once the keys of its timeline are
/// made.
fn given(monitor: &mut Worker, revision: u64, project: &Project) {
    monitor.replace(revision, Arc::new(project.clone()));
    let until = Instant::now() + WAITED;
    while monitor.cache.table(revision, 0).is_none() {
        assert!(Instant::now() < until, "the keys of revision {revision}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// `monitor` stopped at `frame`: playback stops there, and the frame is drawn exactly, once the
/// pipelines of its frame are made.
fn stopped_at(monitor: &mut Worker, frame: i64) {
    monitor.status.frame = Some(frame);
    monitor.status.playing = true;
    monitor.pause();
    monitor.draw(true, false).unwrap();
    monitor.finish_compiling();
}

/// `monitor` at `frame`, still: drawn exactly, once its pipelines are made.
fn drawn_at(monitor: &mut Worker, frame: i64) -> Vec<u16> {
    monitor.status.frame = Some(frame);
    monitor.draw(true, false).unwrap();
    monitor.finish_compiling();
    monitor.current.as_ref().unwrap().read_halves().unwrap()
}

/// Wait until the writer of `monitor` has written `count` entries.
fn written(monitor: &Worker, count: usize) {
    let until = Instant::now() + WAITED;
    while monitor.cache.written() < count {
        assert!(Instant::now() < until, "{count} entries written");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_frame_where_playback_stops_is_written_and_then_drawn_from_the_cache_to_the_bit() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut monitor, store) = cached_monitor(dir.path(), Arc::new(Smart));
    given(&mut monitor, 1, &composed(0.5));
    stopped_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, Some(Hit::Miss));
    let drawn = monitor.current.as_ref().unwrap().read_halves().unwrap();
    written(&monitor, 1);
    assert_eq!(store.lock().unwrap().index().records().count(), 1);

    assert_eq!(drawn_at(&mut monitor, 5), drawn);
    assert_eq!(monitor.status.cache, Some(Hit::Hit));
    // Another frame of the clip is not in the cache.
    drawn_at(&mut monitor, 6);
    assert_eq!(monitor.status.cache, Some(Hit::Miss));
}

#[test]
fn an_edit_of_the_grade_keeps_the_frame_in_the_cache_and_one_of_the_composition_does_not() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut monitor, _) = cached_monitor(dir.path(), Arc::new(Smart));
    let project = composed(0.5);
    given(&mut monitor, 1, &project);
    stopped_at(&mut monitor, 5);
    written(&monitor, 1);

    let mut graded = project.clone();
    graded.timelines[0].tracks[0].clips[0].grade = grey();
    given(&mut monitor, 2, &graded);
    drawn_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, Some(Hit::Hit), "graded");

    // Moved along the timeline, its frames go with it.
    let mut moved = graded.clone();
    moved.timelines[0].tracks[0].clips[0].start = 10;
    given(&mut monitor, 3, &moved);
    drawn_at(&mut monitor, 15);
    assert_eq!(monitor.status.cache, Some(Hit::Hit), "moved");

    given(&mut monitor, 4, &composed(0.25));
    drawn_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, Some(Hit::Miss), "composed otherwise");

    // And undone, the entry is there again.
    given(&mut monitor, 5, &project);
    drawn_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, Some(Hit::Hit), "undone");
}

#[test]
fn a_layer_drawn_from_the_cache_reads_nothing_of_its_source() {
    let Some(media) = crate::play::sources::tests::sample_of(crate::test_media::Sample::Collide)
    else {
        return;
    };
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut monitor, _) = cached_monitor(dir.path(), Arc::new(Smart));
    let rate = media.facts.video.as_ref().unwrap().rate;
    let mut clip = Clip::of_media(
        "c1",
        &media.id,
        Time {
            ticks: 0,
            scale: media.facts.duration.scale,
        },
        0,
        30,
    );
    clip.fusion = Some(half_over_blue(0.5));
    let mut project = timeline_of(vec![clip], 64, 36);
    project.timelines[0].rate = rate;
    project.media = shared(vec![media]);
    given(&mut monitor, 1, &project);
    stopped_at(&mut monitor, 6);
    assert!(monitor.previous.contains_key(&("V1".into(), "c1".into())));
    let drawn = monitor.current.as_ref().unwrap().read_halves().unwrap();
    written(&monitor, 1);

    assert_eq!(drawn_at(&mut monitor, 6), drawn);
    assert_eq!(monitor.status.cache, Some(Hit::Hit));
    // Nothing of the media was asked for: no picture of it is kept for the frame.
    assert!(!monitor.previous.contains_key(&("V1".into(), "c1".into())));
    assert_eq!(monitor.status.source, Some(Source::Original));
}

#[test]
fn nothing_is_written_where_the_project_sets_no_mode_and_nothing_is_told() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut monitor, store) = cached_monitor(dir.path(), Arc::new(Unmarked));
    given(&mut monitor, 1, &composed(0.5));
    stopped_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, None);
    // The writer was handed nothing: a frame drawn again finds nothing either.
    drawn_at(&mut monitor, 5);
    assert_eq!(monitor.cache.written(), 0);
    assert_eq!(store.lock().unwrap().index().records().count(), 0);
}

#[test]
fn nothing_is_written_while_playing_nor_of_a_frame_drawn_without_stopping() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut monitor, store) = cached_monitor(dir.path(), Arc::new(Smart));
    given(&mut monitor, 1, &composed(0.5));
    // Still, never having played: a frame drawn is not written.
    drawn_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, Some(Hit::Miss));
    // Playing: neither.
    monitor.status.playing = true;
    monitor.status.frame = Some(6);
    monitor.draw(true, false).unwrap();
    monitor.status.playing = false;
    assert_eq!(monitor.cache.written(), 0);
    assert_eq!(store.lock().unwrap().index().records().count(), 0);
}

#[test]
fn the_monitor_draws_on_while_the_store_is_held_and_the_frame_is_written_once_it_is_not() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut monitor, store) = cached_monitor(dir.path(), Arc::new(Smart));
    given(&mut monitor, 1, &composed(0.5));
    let held = store.lock().unwrap();
    // The store is held, as the writer holds it while it writes: the monitor does not wait.
    stopped_at(&mut monitor, 5);
    assert_eq!(monitor.status.shown, Some(5));
    assert_eq!(monitor.cache.written(), 0);
    drop(held);
    written(&monitor, 1);
    drawn_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, Some(Hit::Hit));
}
