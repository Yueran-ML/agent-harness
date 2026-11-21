//! Whether there is an entry for a frame: asked of the index, before and after an edit.

use std::io;
use std::path::Path;

use columbina_cache::{
    cached, found, presence_of_clip, presence_of_span, Budget, Engine, Entry, Format, Key, Keys,
    Kind, Outside, Presence, Reader, Run, Store, Volume,
};
use columbina_model::project::{Clip, Project};

/// A volume with all the room in the world.
struct Roomy;

impl Volume for Roomy {
    fn free_bytes(&self, _dir: &Path) -> io::Result<u64> {
        Ok(u64::MAX)
    }
}

fn keys(project: &Project) -> Keys {
    Keys::of(
        project,
        &project.timelines[0],
        Engine::of_this_build(false),
        &Outside::default(),
    )
}

fn c1(project: &mut Project) -> &mut Clip {
    &mut project.timelines[0].tracks[0].clips[0]
}

/// An entry of one frame written.
fn write(store: &mut Store, kind: Kind, format: Format, key: Key) {
    let frames = [key];
    let entry = Entry {
        key,
        kind,
        format,
        frames: &frames,
        payload: b"a frame",
    };
    store.write(&entry, &Roomy, &|_: Key| true).unwrap();
}

fn runs(table: &[(i64, i64, bool)]) -> Presence {
    Presence {
        runs: table
            .iter()
            .map(|&(from, to, cached)| Run { from, to, cached })
            .collect(),
    }
}

/// A store in which the frames 10 to 19 of the sample's clip `c1` are cached as the engine's
/// own, and the frames 30 to 39 of its span, all kept to the bit.
fn store_of_the_sample(dir: &Path) -> Store {
    let keys = keys(&Project::sample());
    let mut store = Store::open(dir, Budget::default()).unwrap();
    for frame in 10..20 {
        let key = keys.clip_frame("c1", frame).unwrap();
        write(&mut store, Kind::Smart, Format::Lossless, key);
    }
    for frame in 30..40 {
        write(
            &mut store,
            Kind::Span,
            Format::Lossless,
            keys.span_frame(frame),
        );
    }
    store
}

#[test]
fn nothing_is_cached_in_a_store_that_holds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Budget::default()).unwrap();
    let keys = keys(&Project::sample());

    let clip = presence_of_clip(&keys, store.index(), "c1", Reader::Player).unwrap();
    let span = presence_of_span(&keys, store.index(), 0, 100, Reader::Player);

    assert_eq!(clip, runs(&[(0, 100, false)]));
    assert_eq!(span, runs(&[(0, 100, false)]));
    assert!(!clip.whole());
    assert_eq!(
        presence_of_clip(&keys, store.index(), "c2", Reader::Player),
        None
    );
    assert_eq!(
        presence_of_span(&keys, store.index(), 5, 5, Reader::Player),
        runs(&[])
    );
}

#[test]
fn the_frames_that_were_written_are_cached_in_runs_and_the_others_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_of_the_sample(dir.path());
    let keys = keys(&Project::sample());

    let clip = presence_of_clip(&keys, store.index(), "c1", Reader::Player).unwrap();
    let span = presence_of_span(&keys, store.index(), 0, 100, Reader::Player);

    assert_eq!(
        clip,
        runs(&[(0, 10, false), (10, 20, true), (20, 100, false)])
    );
    assert_eq!(
        span,
        runs(&[(0, 30, false), (30, 40, true), (40, 100, false)])
    );
    assert_eq!(clip.frames_cached(), 10);
    assert!(presence_of_span(&keys, store.index(), 32, 38, Reader::Player).whole());
}

#[test]
fn an_edit_that_changes_no_pixel_keeps_the_cache_and_the_cache_goes_where_the_clip_goes() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_of_the_sample(dir.path());
    let mut project = Project::sample();
    c1(&mut project).start = 40;
    c1(&mut project).name = Some("Interview".into());
    project.timelines[0].name = "Cut 2".into();
    let keys = keys(&project);

    let clip = presence_of_clip(&keys, store.index(), "c1", Reader::Player).unwrap();
    let span = presence_of_span(&keys, store.index(), 40, 140, Reader::Player);

    assert_eq!(
        clip,
        runs(&[(40, 50, false), (50, 60, true), (60, 140, false)])
    );
    assert_eq!(
        span,
        runs(&[(40, 70, false), (70, 80, true), (80, 140, false)])
    );
}

#[test]
fn an_edit_of_the_source_side_makes_the_cache_of_the_clip_absent_and_an_undo_brings_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_of_the_sample(dir.path());
    let mut project = Project::sample();
    c1(&mut project).reverse = true;

    let edited = keys(&project);
    let clip = presence_of_clip(&edited, store.index(), "c1", Reader::Player).unwrap();
    let span = presence_of_span(&edited, store.index(), 0, 100, Reader::Player);
    assert_eq!(clip, runs(&[(0, 100, false)]));
    assert_eq!(span, runs(&[(0, 100, false)]));
    // The entries of the keys that are no longer asked for are still there, for the room to
    // take when it is wanted.
    assert_eq!(store.index().records().count(), 20);

    c1(&mut project).reverse = false;
    let undone = keys(&project);
    let clip = presence_of_clip(&undone, store.index(), "c1", Reader::Player).unwrap();
    assert_eq!(
        clip,
        runs(&[(0, 10, false), (10, 20, true), (20, 100, false)])
    );
}

#[test]
fn an_edit_of_the_grade_keeps_the_cache_of_the_clip_and_makes_that_of_the_span_absent() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_of_the_sample(dir.path());
    let mut project = Project::sample();
    c1(&mut project).grade.links.clear();
    let keys = keys(&project);

    let clip = presence_of_clip(&keys, store.index(), "c1", Reader::Player).unwrap();
    let span = presence_of_span(&keys, store.index(), 0, 100, Reader::Player);

    assert_eq!(
        clip,
        runs(&[(0, 10, false), (10, 20, true), (20, 100, false)])
    );
    assert_eq!(span, runs(&[(0, 100, false)]));
}

#[test]
fn an_edit_of_the_grade_of_the_timeline_keeps_the_cache_of_the_span() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_of_the_sample(dir.path());
    let mut project = Project::sample();
    project.timelines[0].grade.links.clear();
    let keys = keys(&project);

    let span = presence_of_span(&keys, store.index(), 0, 100, Reader::Player);

    assert_eq!(
        span,
        runs(&[(0, 30, false), (30, 40, true), (40, 100, false)])
    );
}

#[test]
fn an_export_reads_the_cache_only_where_its_switch_is_on_and_only_what_is_kept_to_the_bit() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store_of_the_sample(dir.path());
    let keys = keys(&Project::sample());
    let to_the_bit = keys.span_frame(30);
    let lossy = keys.span_frame(50);
    write(&mut store, Kind::Span, Format::Lossy, lossy);
    let off = Reader::Export { use_cache: false };
    let on = Reader::Export { use_cache: true };

    assert!(!cached(store.index(), to_the_bit, off));
    assert_eq!(found(store.index(), to_the_bit, off), None);
    assert!(cached(store.index(), to_the_bit, on));
    assert!(!cached(store.index(), lossy, on));
    assert!(cached(store.index(), lossy, Reader::Player));

    let span = presence_of_span(&keys, store.index(), 0, 100, on);
    assert_eq!(
        span,
        runs(&[(0, 30, false), (30, 40, true), (40, 100, false)])
    );
    let span = presence_of_span(&keys, store.index(), 0, 100, off);
    assert_eq!(span, runs(&[(0, 100, false)]));
    let span = presence_of_span(&keys, store.index(), 45, 55, Reader::Player);
    assert_eq!(
        span,
        runs(&[(45, 50, false), (50, 51, true), (51, 55, false)])
    );
}

#[test]
fn the_player_is_told_where_the_frame_is_and_takes_the_one_kept_to_the_bit_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store_of_the_sample(dir.path());
    let keys = keys(&Project::sample());
    let frame = keys.clip_frame("c1", 12).unwrap();
    write(&mut store, Kind::Smart, Format::Lossy, frame);

    let here = found(store.index(), frame, Reader::Player).unwrap();

    assert_eq!((here.entry, here.at, here.kind), (frame, 0, Kind::Smart));
    assert_eq!(here.format, Format::Lossless);
    assert_eq!(here.path, store.index().path_of(frame, Format::Lossless));
    assert!(here.path.is_file());
    assert_eq!(
        found(
            store.index(),
            keys.clip_frame("c1", 50).unwrap(),
            Reader::Player
        ),
        None
    );
}

#[test]
fn an_entry_that_is_deleted_for_room_is_absent_the_next_time_it_is_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store_of_the_sample(dir.path());
    let keys = keys(&Project::sample());
    let frame = keys.clip_frame("c1", 12).unwrap();

    assert!(store.delete(frame, Format::Lossless).unwrap());

    let clip = presence_of_clip(&keys, store.index(), "c1", Reader::Player).unwrap();
    assert_eq!(
        clip,
        runs(&[
            (0, 10, false),
            (10, 12, true),
            (12, 13, false),
            (13, 20, true),
            (20, 100, false)
        ])
    );
}
