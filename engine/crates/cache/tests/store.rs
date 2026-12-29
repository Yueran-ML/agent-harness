//! The entries of the render cache on the disk: written whole or not at all, read back only as
//! they were written, and deleted for room in one order.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::Path;

use clavilux_cache::{
    Budget, CacheError, Entry, Format, Key, Kind, Store, Volume, Why, RENDER_DIR,
};

/// How long the file of an entry of one frame that holds [`PAYLOAD`] bytes is: its header (48
/// bytes, the key of its one frame, the check of the header) and what it holds.
const FILE: u64 = 48 + 16 + 4 + PAYLOAD;

/// How much each entry of these tests holds: what [`payload`] makes.
const PAYLOAD: u64 = 32;

/// A volume that says what it is told to.
struct Free(Cell<u64>);

impl Volume for Free {
    fn free_bytes(&self, _dir: &Path) -> io::Result<u64> {
        Ok(self.0.get())
    }
}

/// A volume that does not say.
struct Silent;

impl Volume for Silent {
    fn free_bytes(&self, _dir: &Path) -> io::Result<u64> {
        Err(io::Error::other("the volume does not say"))
    }
}

/// A volume with all the room in the world.
fn roomy() -> Free {
    Free(Cell::new(u64::MAX))
}

/// A budget of `files` entries of these tests, with nothing asked of the volume.
fn room_for(files: u64) -> Budget {
    Budget {
        project_bytes: files * FILE + FILE / 2,
        free_bytes: 0,
    }
}

fn key(n: u8) -> Key {
    Key::from_bytes([n; 16])
}

fn payload(n: u8) -> Vec<u8> {
    (0..32u8).map(|at| n.wrapping_add(at)).collect()
}

fn nobody(_: Key) -> bool {
    false
}

/// The entry `n` of one frame written as `kind`, kept to the bit.
fn write(store: &mut Store, kind: Kind, n: u8, volume: &dyn Volume) -> Result<(), CacheError> {
    let frames = [key(n)];
    let held = payload(n);
    let entry = Entry {
        key: key(n),
        kind,
        format: Format::Lossless,
        frames: &frames,
        payload: &held,
    };
    store.write(&entry, volume, &nobody).map(|_| ())
}

/// Which of the entries 1 to 9 the index has.
fn there(store: &Store) -> Vec<u8> {
    (1..10)
        .filter(|n| store.index().record(key(*n), Format::Lossless).is_some())
        .collect()
}

#[test]
fn an_entry_is_read_back_as_it_was_written_and_is_there_when_the_store_is_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), Budget::default()).unwrap();

    write(&mut store, Kind::User, 1, &roomy()).unwrap();

    assert_eq!(
        store.read(key(1), Format::Lossless).unwrap(),
        Some(payload(1))
    );
    assert_eq!(store.read(key(2), Format::Lossless).unwrap(), None);
    assert_eq!(store.read(key(1), Format::Lossy).unwrap(), None);
    assert_eq!(store.used(), FILE);
    let path = store.index().path_of(key(1), Format::Lossless);
    let root = dir.path().canonicalize().unwrap();
    assert!(
        path.starts_with(root.join(RENDER_DIR).join("01")),
        "{path:?}"
    );
    assert_eq!(fs::metadata(&path).unwrap().len(), FILE);

    let mut again = Store::open(dir.path(), Budget::default()).unwrap();
    let record = again
        .index()
        .record(key(1), Format::Lossless)
        .unwrap()
        .clone();
    assert_eq!((record.kind, record.bytes), (Kind::User, FILE));
    assert_eq!(record.frames, [key(1)]);
    assert_eq!(
        again.read(key(1), Format::Lossless).unwrap(),
        Some(payload(1))
    );
    assert_eq!(again.skipped().len(), 0);
}

#[test]
fn an_entry_of_several_frames_is_found_by_the_key_of_each_of_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), Budget::default()).unwrap();
    let frames = [key(1), key(2), key(3)];
    let entry = Entry {
        key: key(1),
        kind: Kind::Span,
        format: Format::Lossy,
        frames: &frames,
        payload: b"three frames",
    };

    store.write(&entry, &roomy(), &nobody).unwrap();

    let again = Store::open(dir.path(), Budget::default()).unwrap();
    for (at, frame) in (0u32..).zip(frames) {
        let (record, found_at) = again.index().frame(frame, Format::Lossy).unwrap();
        assert_eq!((record.key, found_at), (key(1), at));
    }
    assert!(again.index().frame(key(2), Format::Lossless).is_none());
    assert!(again.index().frame(key(4), Format::Lossy).is_none());
}

#[test]
fn an_entry_of_no_frame_and_a_proxy_are_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), Budget::default()).unwrap();
    let none = Entry {
        key: key(1),
        kind: Kind::Smart,
        format: Format::Lossless,
        frames: &[],
        payload: b"",
    };

    assert!(matches!(
        store.write(&none, &roomy(), &nobody),
        Err(CacheError::Entry)
    ));
    assert!(matches!(
        write(&mut store, Kind::Proxy, 1, &roomy()),
        Err(CacheError::Entry)
    ));
    assert_eq!(there(&store), [] as [u8; 0]);
}

#[test]
fn a_file_left_in_the_making_is_never_an_entry_and_is_cleared_away() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(RENDER_DIR).join("01");
    fs::create_dir_all(&folder).unwrap();
    let part = folder.join(format!("{}.lossless.part", key(1).hex()));
    fs::write(&part, b"half of a frame").unwrap();

    let mut store = Store::open(dir.path(), Budget::default()).unwrap();

    assert_eq!(store.index().records().count(), 0);
    assert_eq!(store.read(key(1), Format::Lossless).unwrap(), None);
    assert_eq!(store.skipped().len(), 1);
    assert_eq!(store.skipped()[0].why, Why::Leftover);
    assert!(!part.exists());
}

#[test]
fn a_file_that_does_not_hold_what_its_header_says_is_not_read_and_is_told_of() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), Budget::default()).unwrap();
    write(&mut store, Kind::Smart, 1, &roomy()).unwrap();
    let path = store.index().path_of(key(1), Format::Lossless);
    let mut bytes = fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, &bytes).unwrap();

    assert_eq!(store.read(key(1), Format::Lossless).unwrap(), None);

    assert_eq!(store.skipped().len(), 1);
    assert_eq!(store.skipped()[0].why, Why::Corrupt);
    assert!(store.index().record(key(1), Format::Lossless).is_none());
    assert_eq!(store.used(), 0);
    assert!(!path.exists());
}

#[test]
fn a_file_cut_short_or_under_the_name_of_another_key_is_not_taken_in_when_the_store_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), Budget::default()).unwrap();
    write(&mut store, Kind::Smart, 1, &roomy()).unwrap();
    write(&mut store, Kind::Smart, 2, &roomy()).unwrap();
    let short = store.index().path_of(key(1), Format::Lossless);
    let bytes = fs::read(&short).unwrap();
    fs::write(&short, &bytes[..bytes.len() - 1]).unwrap();
    // The entry 2 under the name of the entry 3.
    let moved = store.index().path_of(key(3), Format::Lossless);
    fs::create_dir_all(moved.parent().unwrap()).unwrap();
    fs::rename(store.index().path_of(key(2), Format::Lossless), &moved).unwrap();

    let again = Store::open(dir.path(), Budget::default()).unwrap();

    assert_eq!(there(&again), [] as [u8; 0]);
    assert_eq!(again.skipped().len(), 2);
    assert!(again
        .skipped()
        .iter()
        .all(|skipped| skipped.why == Why::Corrupt));
    assert!(!short.exists());
    assert!(!moved.exists());
}

#[test]
fn a_file_that_is_not_the_store_s_is_left_where_it_is_and_told_of() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(RENDER_DIR).join("01");
    fs::create_dir_all(&folder).unwrap();
    let notes = dir.path().join(RENDER_DIR).join("notes.txt");
    fs::write(&notes, b"mine").unwrap();
    // Named as an entry is, and not beginning as one does.
    let named = folder.join(format!("{}.lossless", key(1).hex()));
    fs::write(
        &named,
        b"not a frame of the cache at all, whatever its name says",
    )
    .unwrap();
    // In the making, and not of the store's making.
    let download = folder.join("film.mov.part");
    fs::write(&download, b"half of a download").unwrap();

    let store = Store::open(dir.path(), Budget::default()).unwrap();

    assert_eq!(store.index().records().count(), 0);
    assert_eq!(store.skipped().len(), 3);
    assert!(store
        .skipped()
        .iter()
        .all(|skipped| skipped.why == Why::Foreign));
    assert!(download.exists());
    assert!(notes.exists());
    assert!(named.exists());
}

#[test]
fn an_entry_whose_file_is_gone_is_absent_when_it_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), Budget::default()).unwrap();
    write(&mut store, Kind::Smart, 1, &roomy()).unwrap();
    fs::remove_file(store.index().path_of(key(1), Format::Lossless)).unwrap();

    assert_eq!(store.read(key(1), Format::Lossless).unwrap(), None);

    assert_eq!(store.skipped()[0].why, Why::Missing);
    assert_eq!(there(&store), [] as [u8; 0]);
}

#[test]
fn the_same_entry_written_twice_is_kept_once_and_one_that_the_user_marks_becomes_the_user_s() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), Budget::default()).unwrap();

    write(&mut store, Kind::Smart, 1, &roomy()).unwrap();
    write(&mut store, Kind::Smart, 1, &roomy()).unwrap();
    assert_eq!(store.used(), FILE);
    assert_eq!(store.used_by(Kind::Smart), FILE);

    write(&mut store, Kind::User, 1, &roomy()).unwrap();
    assert_eq!(store.used(), FILE);
    assert_eq!(
        (store.used_by(Kind::Smart), store.used_by(Kind::User)),
        (0, FILE)
    );

    // And it stays the user's when the engine would have cached it too.
    write(&mut store, Kind::Smart, 1, &roomy()).unwrap();
    assert_eq!(store.used_by(Kind::User), FILE);
    let again = Store::open(dir.path(), Budget::default()).unwrap();
    assert_eq!(again.used_by(Kind::User), FILE);
}

#[test]
fn a_render_plan_that_does_not_fit_cannot_evict_its_first_frame() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), room_for(1)).unwrap();
    write(&mut store, Kind::User, 1, &roomy()).unwrap();
    let entry = Entry {
        key: key(2),
        kind: Kind::User,
        format: Format::Lossless,
        frames: &[key(2)],
        payload: &payload(2),
    };
    let result = store.write_preserving(&entry, &roomy(), &nobody, &|frame| frame == key(1));
    assert!(matches!(result, Err(CacheError::Full { .. })));
    assert_eq!(there(&store), [1]);
}

#[test]
fn the_entry_that_was_used_longest_ago_gives_way_when_the_room_of_the_project_is_full() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), room_for(3)).unwrap();
    for n in [1, 2, 3] {
        write(&mut store, Kind::Smart, n, &roomy()).unwrap();
    }
    // The first is read, so the second is now the one used longest ago.
    store.read(key(1), Format::Lossless).unwrap();

    write(&mut store, Kind::Smart, 4, &roomy()).unwrap();

    assert_eq!(there(&store), [1, 3, 4]);
    assert!(!store.index().path_of(key(2), Format::Lossless).exists());
    assert!(store.used() <= store.budget().project_bytes);
}

#[test]
fn the_times_of_use_are_kept_from_one_opening_to_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), room_for(3)).unwrap();
    for n in [1, 2, 3] {
        write(&mut store, Kind::Smart, n, &roomy()).unwrap();
    }
    store.read(key(1), Format::Lossless).unwrap();
    store.flush().unwrap();

    let mut again = Store::open(dir.path(), room_for(3)).unwrap();
    assert_eq!(
        again.skipped().len(),
        0,
        "the file of the times is no entry"
    );
    write(&mut again, Kind::Smart, 4, &roomy()).unwrap();

    assert_eq!(there(&again), [1, 3, 4]);
}

#[test]
fn an_entry_that_the_user_marked_is_never_deleted_before_one_that_the_user_did_not_mark() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), room_for(2)).unwrap();
    // The user's is the one used longest ago.
    write(&mut store, Kind::User, 1, &roomy()).unwrap();
    write(&mut store, Kind::Smart, 2, &roomy()).unwrap();

    write(&mut store, Kind::Smart, 3, &roomy()).unwrap();
    assert_eq!(there(&store), [1, 3]);

    write(&mut store, Kind::User, 4, &roomy()).unwrap();
    assert_eq!(there(&store), [1, 4]);

    // Only the user's are left: the one used longest ago gives way.
    write(&mut store, Kind::User, 5, &roomy()).unwrap();
    assert_eq!(there(&store), [4, 5]);
}

#[test]
fn an_entry_that_no_timeline_asks_for_gives_way_before_one_that_is_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), room_for(3)).unwrap();
    for n in [1, 2, 3] {
        write(&mut store, Kind::Smart, n, &roomy()).unwrap();
    }
    let frames = [key(4)];
    let held = payload(4);
    let entry = Entry {
        key: key(4),
        kind: Kind::Smart,
        format: Format::Lossless,
        frames: &frames,
        payload: &held,
    };

    // The first, used longest ago, is still on a timeline.
    store
        .write(&entry, &roomy(), &|asked: Key| asked == key(1))
        .unwrap();

    assert_eq!(there(&store), [1, 3, 4]);
}

#[test]
fn an_entry_that_is_being_read_is_not_deleted_until_it_is_let_go() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), room_for(2)).unwrap();
    write(&mut store, Kind::Smart, 1, &roomy()).unwrap();
    write(&mut store, Kind::Smart, 2, &roomy()).unwrap();
    store.hold(key(1), Format::Lossless);
    store.hold(key(2), Format::Lossless);

    // Both are held: there is no room, and nothing is deleted.
    assert!(matches!(
        write(&mut store, Kind::Smart, 3, &roomy()),
        Err(CacheError::Full { .. })
    ));
    assert_eq!(there(&store), [1, 2]);

    store.release(key(2), Format::Lossless);
    write(&mut store, Kind::Smart, 3, &roomy()).unwrap();
    assert_eq!(there(&store), [1, 3]);
}

#[test]
fn the_proxies_take_of_the_same_room_and_are_never_what_gives_way() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), room_for(3)).unwrap();
    write(&mut store, Kind::Smart, 1, &roomy()).unwrap();
    write(&mut store, Kind::Smart, 2, &roomy()).unwrap();

    store.count_proxies(2 * FILE);
    assert_eq!(store.used(), 4 * FILE);
    assert_eq!(store.used_by(Kind::Proxy), 2 * FILE);

    // Brought back within the room: one entry goes, the proxies stay counted.
    let room = store.trim(&roomy(), &nobody);
    assert!(room.enough);
    assert_eq!(room.evicted.len(), 1);
    assert_eq!(room.evicted[0].key, key(1));
    assert_eq!(there(&store), [2]);

    // The proxies fill the room: no deleting makes room for one more, so nothing is deleted.
    store.count_proxies(3 * FILE);
    assert!(matches!(
        write(&mut store, Kind::Smart, 3, &roomy()),
        Err(CacheError::Full { .. })
    ));
    assert_eq!(there(&store), [2]);
}

#[test]
fn what_is_to_be_left_free_on_the_volume_is_left_free() {
    let dir = tempfile::tempdir().unwrap();
    let budget = Budget {
        project_bytes: 100 * FILE,
        free_bytes: 10 * FILE,
    };
    let mut store = Store::open(dir.path(), budget).unwrap();
    let volume = Free(Cell::new(12 * FILE));
    write(&mut store, Kind::Smart, 1, &volume).unwrap();
    write(&mut store, Kind::Smart, 2, &volume).unwrap();

    // Half a file more than is to be left: one entry gives way for the next to be written.
    volume.0.set(10 * FILE + FILE / 2);
    write(&mut store, Kind::Smart, 3, &volume).unwrap();
    assert_eq!(there(&store), [2, 3]);

    // Far less than is to be left: no deleting of two entries makes it, so none is deleted.
    volume.0.set(FILE);
    assert!(matches!(
        write(&mut store, Kind::Smart, 4, &volume),
        Err(CacheError::Full { .. })
    ));
    assert_eq!(there(&store), [2, 3]);

    // Asked to give back what it can, it gives back all of it, and says that is not enough.
    let room = store.trim(&volume, &nobody);
    assert!(!room.enough);
    assert_eq!(there(&store), [] as [u8; 0]);
}

#[test]
fn nothing_is_written_or_deleted_where_the_volume_does_not_say_what_is_free() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), room_for(3)).unwrap();
    write(&mut store, Kind::Smart, 1, &roomy()).unwrap();

    assert!(matches!(
        write(&mut store, Kind::Smart, 2, &Silent),
        Err(CacheError::Full { .. })
    ));

    assert_eq!(there(&store), [1]);
    assert!(!store.index().path_of(key(2), Format::Lossless).exists());
}

#[test]
fn an_entry_that_is_deleted_by_hand_is_gone_and_its_room_is_given_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), Budget::default()).unwrap();
    write(&mut store, Kind::User, 1, &roomy()).unwrap();
    let path = store.index().path_of(key(1), Format::Lossless);

    assert!(store.delete(key(1), Format::Lossless).unwrap());
    assert!(!store.delete(key(1), Format::Lossless).unwrap());

    assert_eq!(store.used(), 0);
    assert!(!path.exists());
}

#[test]
fn the_entries_that_no_timeline_asks_for_are_deleted_when_that_is_asked_and_the_others_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path(), Budget::default()).unwrap();
    for n in [1, 2, 3] {
        write(&mut store, Kind::User, n, &roomy()).unwrap();
    }
    // The third is asked for by no timeline, and is being read.
    store.hold(key(3), Format::Lossless);

    let deleted = store.delete_unused(&|asked: Key| asked == key(1));

    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].key, key(2));
    assert_eq!(there(&store), [1, 3]);
    assert_eq!(store.used(), 2 * FILE);
}
