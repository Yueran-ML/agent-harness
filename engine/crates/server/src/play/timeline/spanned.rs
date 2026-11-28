//! The render cache of spans as the timeline monitor reads and writes it (RC11): the frame where
//! playback stops, over a clip marked Render Cache Color Output, gives back its canvas once every
//! layer is on it, and a frame whose span is in the cache is drawn from that canvas to the bit,
//! none of its layers read; an edit of any clip under the span makes it miss, and one of the
//! grade of the timeline or of the subtitles, which are drawn over it, does not; the monitor
//! draws no frame from its span where it shows the timeline otherwise than it is. Without an
//! adapter the tests that draw are skipped, unless `COLUMBINA_REQUIRE_GPU` is 1.
//!
//! Bounds that are guesses until run: how long the keys, and the writing of an entry, are
//! waited for ([`WAITED`]).

use std::path::Path;
use std::time::{Duration, Instant};

use columbina_cache::{Budget, Kind as Entered, Store, Volume};
use columbina_model::grade::Target as GradeTarget;
use columbina_model::Cue;

use super::grades::{colour, grey, monitor, timeline_of, ORANGE, TEAL};
use super::*;
use crate::play::cache::{Cache, Hit, Marks, Mode};

/// How long the thread of the keys and the writer are waited for (a guess until run).
const WAITED: Duration = Duration::from_secs(20);

/// A volume that has room.
struct Roomy;

impl Volume for Roomy {
    fn free_bytes(&self, _dir: &Path) -> std::io::Result<u64> {
        Ok(u64::MAX / 4)
    }
}

/// The settings of a project whose cache is in User mode.
struct User;

impl Marks for User {
    fn mode(&self, _project: &Project) -> Mode {
        Mode::User
    }
}

/// A monitor of no view whose render cache is in `dir`, in User mode; and the store of the
/// cache.
fn cached_monitor(dir: &Path) -> (Worker, Arc<Mutex<Store>>) {
    let mut monitor = monitor(dir);
    let opened = Store::open(&dir.join("cache"), Budget::default()).unwrap();
    let store = Arc::new(Mutex::new(opened));
    monitor.cache.attach(Some(Cache {
        store: Arc::clone(&store),
        marks: Arc::new(User),
        volume: Arc::new(Roomy),
        hub: None,
    }));
    (monitor, store)
}

/// t1 of 64 × 36, graded grey, with a subtitle over every frame: on V1, c1 orange over the
/// frames 0 to 39, marked Render Cache Color Output; on V2, c2 teal over 0 to 39, made smaller
/// and blended by Screen. Neither has a composition: the cache keeps no picture of either.
fn spanned() -> Project {
    let mut c1 = colour("c1", ORANGE, 0, 40);
    c1.cache.color_output = true;
    let mut c2 = colour("c2", TEAL, 0, 40);
    c2.transform.scale = 0.5.into();
    c2.composite = columbina_model::grade::Composite::Screen;
    let mut project = timeline_of(vec![c1], 64, 36);
    let timeline = &mut project.timelines[0];
    timeline.grade = grey();
    timeline.tracks.push(
        Track::new("V2", TrackKind::Video)
            .with_clips(vec![c2])
            .into(),
    );
    let mut subtitles = Track::new("S1", TrackKind::Subtitle);
    subtitles.cues = vec![Cue {
        id: "q1".into(),
        start: 0,
        length: 40,
        text: "Hi".into(),
        words: Vec::new(),
    }];
    timeline.tracks.push(subtitles.into());
    project
}

/// The clip `id` of the timeline of `project`.
fn clip_mut<'a>(project: &'a mut Project, id: &str) -> &'a mut Clip {
    project.timelines[0]
        .tracks
        .iter_mut()
        .flat_map(|track| track.clips.iter_mut())
        .find(|clip| clip.id == id)
        .unwrap()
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

/// The kinds of the entries of `store`.
fn kinds(store: &Mutex<Store>) -> Vec<Entered> {
    store
        .lock()
        .unwrap()
        .index()
        .records()
        .map(|record| record.kind)
        .collect()
}

#[test]
fn a_frame_drawn_from_its_span_is_the_frame_drawn_from_its_layers_to_the_bit() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut monitor, store) = cached_monitor(dir.path());
    given(&mut monitor, 1, &spanned());
    stopped_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, Some(Hit::Miss));
    let drawn = monitor.current.as_ref().unwrap().read_halves().unwrap();
    written(&monitor, 1);
    assert_eq!(kinds(&store), [Entered::Span]);

    // Drawn from the canvas, with the grade of the timeline and the subtitles over it.
    assert_eq!(drawn_at(&mut monitor, 5), drawn);
    assert_eq!(monitor.status.cache, Some(Hit::Hit));
    assert!(monitor.status.exact);
    assert_eq!(monitor.status.source, Some(Source::Original));
    // The viewer is told of both layers as they lie, as it is of a frame drawn from them.
    let shown = monitor.draw_inner(true, false).unwrap().unwrap();
    let clips: Vec<&str> = shown
        .layers
        .iter()
        .map(|layer| layer.clip.as_str())
        .collect();
    assert_eq!(clips, ["c1", "c2"]);
    // Another frame of the span is not in the cache.
    drawn_at(&mut monitor, 6);
    assert_eq!(monitor.status.cache, Some(Hit::Miss));
}

#[test]
fn no_layer_of_a_frame_drawn_from_its_span_is_read() {
    let Some(media) = crate::play::sources::tests::sample_of(crate::test_media::Sample::Collide)
    else {
        return;
    };
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut monitor, _) = cached_monitor(dir.path());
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
    clip.cache.color_output = true;
    let mut project = timeline_of(vec![clip], 64, 36);
    project.timelines[0].rate = rate;
    project.media = vec![media.into()];
    given(&mut monitor, 1, &project);
    stopped_at(&mut monitor, 6);
    assert!(monitor.previous.contains_key(&("V1".into(), "c1".into())));
    let drawn = monitor.current.as_ref().unwrap().read_halves().unwrap();
    written(&monitor, 1);

    // What was read for the frames before is let go: a frame drawn from its layers would read
    // its picture again, and keep it.
    monitor.previous.clear();
    assert_eq!(drawn_at(&mut monitor, 6), drawn);
    assert_eq!(monitor.status.cache, Some(Hit::Hit));
    assert!(!monitor.previous.contains_key(&("V1".into(), "c1".into())));
    assert_eq!(monitor.status.source, Some(Source::Original));
}

#[test]
fn an_edit_of_a_clip_under_the_span_makes_it_miss_and_one_drawn_over_it_does_not() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut monitor, _) = cached_monitor(dir.path());
    let project = spanned();
    given(&mut monitor, 1, &project);
    stopped_at(&mut monitor, 5);
    written(&monitor, 1);
    drawn_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, Some(Hit::Hit), "as it was");

    // The grade of the timeline and the subtitles are drawn over the canvas: the span is kept.
    let mut over = project.clone();
    over.timelines[0].grade = Grade::default();
    over.timelines[0].tracks[2].cues[0].text = "Bye".into();
    given(&mut monitor, 2, &over);
    drawn_at(&mut monitor, 5);
    assert_eq!(
        monitor.status.cache,
        Some(Hit::Hit),
        "graded and subtitled anew"
    );

    // Both clips moved together along the timeline: their frames go with them.
    let mut moved = project.clone();
    for id in ["c1", "c2"] {
        clip_mut(&mut moved, id).start = 10;
    }
    given(&mut monitor, 3, &moved);
    drawn_at(&mut monitor, 15);
    assert_eq!(monitor.status.cache, Some(Hit::Hit), "moved");

    // The clip under the span that is not marked: its grade, its place, its blending.
    let mut graded = project.clone();
    clip_mut(&mut graded, "c2").grade = grey();
    let mut placed = project.clone();
    clip_mut(&mut placed, "c2").transform.scale = 0.25.into();
    let mut blended = project.clone();
    clip_mut(&mut blended, "c2").composite = columbina_model::grade::Composite::Normal;
    // The marked clip itself.
    let mut recoloured = project.clone();
    clip_mut(&mut recoloured, "c1").source = columbina_model::Source::Color {
        color: columbina_model::Rgba(TEAL),
    };
    // A clip under it turned off.
    let mut off = project.clone();
    clip_mut(&mut off, "c2").enabled = false;
    let edits = [
        ("c2 graded", graded),
        ("c2 made smaller", placed),
        ("c2 blended otherwise", blended),
        ("c1 of another colour", recoloured),
        ("c2 off", off),
    ];
    for (revision, (what, edited)) in (4..).zip(edits) {
        given(&mut monitor, revision, &edited);
        drawn_at(&mut monitor, 5);
        assert_eq!(monitor.status.cache, Some(Hit::Miss), "{what}");
    }

    // And undone, the span is there again.
    given(&mut monitor, 9, &project);
    drawn_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, Some(Hit::Hit), "undone");
}

#[test]
fn a_frame_shown_otherwise_than_the_timeline_is_not_drawn_from_its_span_nor_written() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut monitor, store) = cached_monitor(dir.path());
    given(&mut monitor, 1, &spanned());
    // With Bypass Color, the frame where playback stops gives back no canvas.
    monitor.status.bypass = true;
    stopped_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, None);
    let bypassed = monitor.current.as_ref().unwrap().read_halves().unwrap();
    monitor.status.bypass = false;
    stopped_at(&mut monitor, 5);
    written(&monitor, 1);
    assert_eq!(kinds(&store), [Entered::Span]);
    // Its span in the cache, the frame is still drawn without its grades, from its layers.
    monitor.status.bypass = true;
    assert_eq!(drawn_at(&mut monitor, 5), bypassed);
    assert_eq!(monitor.status.cache, None);
    monitor.status.bypass = false;
    drawn_at(&mut monitor, 5);
    assert_eq!(monitor.status.cache, Some(Hit::Hit));
}

#[test]
fn spans_are_not_drawn_from_in_the_fusion_view_bypass_a_highlight_a_live_preview_or_new_colour() {
    let dir = tempfile::tempdir().unwrap();
    let mut monitor = monitor(dir.path());
    let as_it_is = monitor.status.clone();
    assert!(monitor.spans_usable());
    let grade = GradeTarget::Clip {
        timeline: "t1".into(),
        clip: "c1".into(),
    };
    let otherwise: Vec<(&str, Status)> = vec![
        (
            "the Fusion view",
            Status {
                fusion: Some(FusionTold {
                    clip: "c1".into(),
                    node: None,
                    shown: false,
                    canvas: [64, 36],
                    size: None,
                    picture: None,
                }),
                ..as_it_is.clone()
            },
        ),
        (
            "Bypass Color",
            Status {
                bypass: true,
                ..as_it_is.clone()
            },
        ),
        (
            "a Highlight",
            Status {
                highlight: Some(Highlight {
                    mode: crate::highlight::Mode::Highlight,
                    grade: grade.clone(),
                    node: "n1".into(),
                }),
                ..as_it_is.clone()
            },
        ),
        (
            "a Live Preview",
            Status {
                preview: Some(Preview {
                    grade,
                    node: "n1".into(),
                    lut: "look.cube".into(),
                    frame: None,
                }),
                ..as_it_is.clone()
            },
        ),
        (
            "a colour management being made",
            Status {
                color_pending: true,
                ..as_it_is.clone()
            },
        ),
    ];
    for (what, status) in otherwise {
        monitor.status = status;
        assert!(!monitor.spans_usable(), "{what}");
    }
    monitor.status = as_it_is;
    monitor.cache.refuse_spans(true);
    assert!(
        !monitor.spans_usable(),
        "refused while the frame is drawn again"
    );
    monitor.cache.refuse_spans(false);
    assert!(monitor.spans_usable());
}
