//! The renderer of the render cache (`crate::cache_render`) makes the very pictures that the
//! monitor gives back when playback stops: the same key, and the same half floats to the bit.
//! Without an adapter the test is skipped, unless `COLUMBINA_REQUIRE_GPU` is 1.
//!
//! Bounds that are guesses until run: how long the keys and the writer are waited for
//! ([`WAITED`]).

use std::path::Path;
use std::time::{Duration, Instant};

use columbina_cache::payload;
use columbina_cache::{Budget, Format, Kind as EntryKind, Store, Volume};
use columbina_model::fusion::{Composition, Input, Kind, Link, Node, NodeKind};

use super::grades::{colour, monitor, timeline_of, ORANGE};
use super::*;
use crate::cache_render::{Due, Maker};
use crate::play::cache::{Cache, Made, Marks, Mode, Side};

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

/// The picture of the clip laid over a blue Background by a third.
fn over_blue() -> Composition {
    let mut behind = Node::new("bg", Kind::Background);
    if let NodeKind::Background(background) = &mut behind.kind {
        background.color.b = 1.0.into();
    }
    let mut over = Node::new("over", Kind::Merge);
    if let NodeKind::Merge(merge) = &mut over.kind {
        merge.blend = (1.0 / 3.0).into();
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

#[test]
fn the_renderer_makes_the_picture_that_the_monitor_writes_where_playback_stops_to_the_bit() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut clip = colour("c1", ORANGE, 0, 40);
    clip.fusion = Some(over_blue());
    clip.transform.scale = 0.5.into();
    let project = Arc::new(timeline_of(vec![clip], 64, 36));

    // The monitor writes the frame where playback stops.
    let mut worker = monitor(dir.path());
    let opened = Store::open(&dir.path().join("monitor"), Budget::default()).unwrap();
    let store = Arc::new(Mutex::new(opened));
    worker.cache.attach(Some(Cache {
        store: Arc::clone(&store),
        marks: Arc::new(Smart),
        volume: Arc::new(Roomy),
        hub: None,
    }));
    worker.replace(1, Arc::clone(&project));
    let until = Instant::now() + WAITED;
    let table = loop {
        if let Some(table) = worker.cache.table(1, 0) {
            break table;
        }
        assert!(Instant::now() < until, "the keys");
        std::thread::sleep(Duration::from_millis(2));
    };
    worker.status.frame = Some(7);
    worker.status.playing = true;
    worker.pause();
    worker.draw(true, false).unwrap();
    worker.finish_compiling();
    while worker.cache.written() < 1 {
        assert!(Instant::now() < until, "the entry of the monitor");
        std::thread::sleep(Duration::from_millis(2));
    }
    let key = Side::key_of(&table, "c1", 7, 0.5).unwrap();
    let bytes = store
        .lock()
        .unwrap()
        .read(key, Format::Lossless)
        .unwrap()
        .unwrap();
    let written = payload::decode(&bytes, Format::Lossless).unwrap();

    // The renderer, with the keys of the monitor and on its card, makes the same frame.
    let gpu = worker.graphics.gpu().unwrap();
    let made = Made {
        table,
        project,
        engine: columbina_cache::Engine::of_this_build(gpu.is_software()),
        most: gpu.device().limits().max_texture_dimension_2d,
        roots: worker.grading.places().roots.clone(),
    };
    let mut maker = Maker::new(
        Arc::clone(&worker.graphics),
        LutPlaces::with_library(dir.path(), vec![]),
    );
    let due = Due {
        frame: 7,
        layers: vec![("c1".into(), key, EntryKind::Smart)],
        span: None,
    };
    let drawn = maker.make(&made, &due, &|| false).unwrap();
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].key, key);
    let made_picture = crate::play::cache::picture_of(drawn.into_iter().next().unwrap().ready);
    assert_eq!(
        (
            made_picture.width,
            made_picture.height,
            made_picture.nominal
        ),
        (written.width, written.height, written.nominal)
    );
    assert_eq!(
        (made_picture.early, made_picture.media),
        (written.early, written.media)
    );
    assert_eq!(made_picture.halves, written.halves, "the half floats");
}
