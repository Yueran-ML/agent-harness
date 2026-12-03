//! The derived cache of video AI (video spec §6): series written in chunks and read back, their
//! manifests, files that fail their check, what a series holds, the room and the volume, clearing
//! by kind and by media, keys, the memory cache and reading ahead; and the analyses of the pixel
//! store (§5).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use super::analyses;
use super::room::{KindUse, Limits, Stores};
use super::series::{Encoding, Series, SeriesId, SeriesKey, StoreError};
use crate::rpc;

// The bounds of these tests that are guesses, to be confirmed by their first run:

/// How long `Stores::prefetch` may take to return, on a busy machine too: it only queues what it
/// is asked, and starts the reading thread.
const PREFETCH_RETURNS: Duration = Duration::from_secs(2);

/// How long the reading thread may take to read a few small items into memory.
const PREFETCH_READS: Duration = Duration::from_secs(10);

/// The identity digest of the media numbered `n` of these tests: 64 hexadecimal digits.
fn media(n: u8) -> String {
    format!("{n:064x}")
}

/// What the cache of these tests keeps to: its volume not asked.
fn limits() -> Limits {
    Limits {
        keep_free: Arc::new(AtomicU64::new(0)),
        ..Limits::of_project()
    }
}

/// The cache of a project in a folder of its own, and the folder.
fn store() -> (tempfile::TempDir, Stores) {
    let dir = tempfile::tempdir().unwrap();
    let stores = Stores::with_limits(dir.path(), limits());
    (dir, stores)
}

/// The cache of the project in `dir` opened again, as a new engine opens it: with nothing in its
/// memory and no table read.
fn reopened(dir: &Path) -> Stores {
    Stores::with_limits(dir, limits())
}

/// The folder of the series of `id` in the project in `dir`.
fn folder(dir: &Path, id: &SeriesId) -> PathBuf {
    let hex = id.key.hex();
    dir.join("cache")
        .join("ai")
        .join("series")
        .join(id.kind)
        .join(&hex[..2])
        .join(&hex)
}

/// An item of `length` bytes, told from the others by `item`.
fn bytes_of(item: i64, length: usize) -> Vec<u8> {
    let seed = item.to_le_bytes()[0];
    (0..length)
        .map(|at| seed.wrapping_add(u8::try_from(at % 256).unwrap()))
        .collect()
}

/// The series of `id` written with one item of `length` bytes, numbered 0, and let go.
fn written(stores: &Stores, id: &SeriesId, length: usize) {
    let series = Series::open(stores, id, 1, Encoding::Raw).unwrap();
    series.put(0, &bytes_of(0, length)).unwrap();
}

/// The file at `path` said to have been last read `hours` ago.
fn read_hours_ago(path: &Path, hours: u64) {
    let then = SystemTime::now() - Duration::from_hours(hours);
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(then)
        .unwrap();
}

#[test]
fn a_series_written_in_chunks_is_read_back_after_it_is_opened_again() {
    let (dir, stores) = store();
    let id = SeriesId::new(
        "depth",
        &media(1),
        json!({"model": "vda_s", "quality": "better"}),
    );
    let files = folder(dir.path(), &id);
    {
        let series = Series::open(&stores, &id, 4, Encoding::Packed).unwrap();
        for item in 0..8 {
            series.put(item, &bytes_of(item, 300)).unwrap();
        }
        // Each whole chunk is written as its last item is put; the third waits for a flush.
        assert!(files.join("c0.bin").is_file());
        assert!(files.join("c1.bin").is_file());
        series.put(8, &bytes_of(8, 300)).unwrap();
        series.put(9, &bytes_of(9, 300)).unwrap();
        assert!(!files.join("c2.bin").exists());
        series.flush().unwrap();
        assert!(files.join("c2.bin").is_file());
    }
    drop(stores);
    let again = reopened(dir.path());
    let series = Series::open(&again, &id, 4, Encoding::Packed).unwrap();
    for item in 0..10 {
        assert_eq!(
            series.get(item).unwrap().as_deref(),
            Some(&bytes_of(item, 300)),
            "item {item}"
        );
        assert!(series.has(item), "item {item}");
    }
    assert_eq!(series.get(10).unwrap(), None);
    assert!(!series.has(10));
    assert_eq!(series.done().runs(), [[0, 9]]);
}

#[test]
fn an_item_put_again_replaces_the_one_before_in_its_chunk() {
    let (dir, stores) = store();
    let id = SeriesId::new("transcribe", &media(1), json!({"engine": "qwen3_asr"}));
    let series = Series::open(&stores, &id, 2, Encoding::Packed).unwrap();
    series.put(0, b"first").unwrap();
    series.put(1, b"second").unwrap();
    series.put(0, b"again").unwrap();
    series.flush().unwrap();
    drop(series);
    let again = reopened(dir.path());
    let series = Series::open(&again, &id, 2, Encoding::Packed).unwrap();
    assert_eq!(series.get(0).unwrap().as_deref(), Some(&b"again".to_vec()));
    assert_eq!(series.get(1).unwrap().as_deref(), Some(&b"second".to_vec()));
}

#[test]
fn items_read_one_after_another_are_read_anew_once_their_chunk_is_written_again() {
    let (dir, stores) = store();
    let id = SeriesId::new("scene", &media(14), json!({"method": "classic"}));
    {
        let series = Series::open(&stores, &id, 4, Encoding::Packed).unwrap();
        for item in 0..4 {
            series.put(item, &bytes_of(item, 64)).unwrap();
        }
    }
    let again = reopened(dir.path());
    // The items of a chunk read one after another, from one reading of its file.
    let reader = Series::open(&again, &id, 4, Encoding::Packed).unwrap();
    for item in 0..4 {
        assert_eq!(
            reader.get(item).unwrap().as_deref(),
            Some(&bytes_of(item, 64))
        );
    }
    // Another series of the same key puts an item again: the chunk is written, and read anew.
    let writer = Series::open(&again, &id, 4, Encoding::Packed).unwrap();
    writer.put(2, b"anew").unwrap();
    assert_eq!(reader.get(2).unwrap().as_deref(), Some(&b"anew".to_vec()));
    assert_eq!(reader.get(3).unwrap().as_deref(), Some(&bytes_of(3, 64)));
    drop(writer);
    let fresh = reopened(dir.path());
    let read = Series::open(&fresh, &id, 4, Encoding::Packed).unwrap();
    assert_eq!(read.get(2).unwrap().as_deref(), Some(&b"anew".to_vec()));
    assert_eq!(read.get(1).unwrap().as_deref(), Some(&bytes_of(1, 64)));
}

#[test]
fn what_was_put_and_not_written_is_written_as_the_series_is_let_go() {
    let (dir, stores) = store();
    let id = SeriesId::new("leveler", &media(1), json!({"rate": 48000}));
    let series = Series::open(&stores, &id, 4096, Encoding::Packed).unwrap();
    series.put(3, &1.5_f32.to_le_bytes()).unwrap();
    assert!(!folder(dir.path(), &id).join("c0.bin").exists());
    drop(series);
    assert!(folder(dir.path(), &id).join("c0.bin").is_file());
    assert_eq!(stores.done_of(&id).runs(), [[3, 3]]);
}

#[test]
fn packed_and_raw_items_come_back_as_they_were_put() {
    let (dir, stores) = store();
    let packed = SeriesId::new("parts", &media(2), json!({}));
    let raw = SeriesId::new("smooth", &media(2), json!({"mode": "better"}));
    let item: Vec<u8> = (0..4096_u32)
        .map(|at| u8::try_from(at % 7).unwrap())
        .collect();
    for (id, encoding) in [(&packed, Encoding::Packed), (&raw, Encoding::Raw)] {
        let series = Series::open(&stores, id, 1, encoding).unwrap();
        series.put(5, &item).unwrap();
    }
    // A packed item is kept smaller than it was given; a raw one as it was.
    let size = |id: &SeriesId| {
        std::fs::metadata(folder(dir.path(), id).join("c5.bin"))
            .unwrap()
            .len()
    };
    assert!(size(&packed) < 4096, "{}", size(&packed));
    assert!(size(&raw) > 4096, "{}", size(&raw));
    let again = reopened(dir.path());
    for (id, encoding) in [(&packed, Encoding::Packed), (&raw, Encoding::Raw)] {
        let series = Series::open(&again, id, 1, encoding).unwrap();
        assert_eq!(series.get(5).unwrap().as_deref(), Some(&item));
    }
}

#[test]
fn the_manifest_of_a_series_holds_what_names_it_and_is_written_once() {
    let (dir, stores) = store();
    let settings = json!({
        "model": "transnetv2",
        "version": "1",
        "device": "cpu",
        "method": "model",
    });
    let id = SeriesId::new("scene", &media(2), settings.clone());
    let series = Series::open(&stores, &id, 1024, Encoding::Packed).unwrap();
    // Nothing is made before a chunk is written.
    assert!(!folder(dir.path(), &id).exists());
    series.put(0, &0.5_f32.to_le_bytes()).unwrap();
    series.flush().unwrap();
    let path = folder(dir.path(), &id).join("manifest.json");
    let manifest: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        manifest,
        json!({
            "kind": "scene",
            "key": id.key.hex(),
            "chunk": 1024,
            "encoding": "packed",
            "media": media(2),
            "settings": settings,
        })
    );
    std::fs::write(&path, br#"{"kind":"scene"}"#).unwrap();
    series.put(1, &0.25_f32.to_le_bytes()).unwrap();
    series.flush().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), br#"{"kind":"scene"}"#);
}

#[test]
fn a_chunk_that_fails_its_check_is_deleted_and_its_items_are_not_held() {
    let (dir, stores) = store();
    let id = SeriesId::new("mask", &media(3), json!({"quality": "faster"}));
    let series = Series::open(&stores, &id, 2, Encoding::Raw).unwrap();
    for item in 0..4 {
        series.put(item, &bytes_of(item, 100)).unwrap();
    }
    drop(series);
    drop(stores);
    // A byte of the last item changed: the table still says what the file holds.
    let broken = folder(dir.path(), &id).join("c1.bin");
    let mut bytes = std::fs::read(&broken).unwrap();
    let at = bytes.len() - 10;
    bytes[at] ^= 0xff;
    std::fs::write(&broken, &bytes).unwrap();
    let again = reopened(dir.path());
    let series = Series::open(&again, &id, 2, Encoding::Raw).unwrap();
    assert_eq!(series.get(2).unwrap(), None);
    assert!(!broken.exists());
    assert!(!series.has(3));
    assert_eq!(series.done().runs(), [[0, 1]]);
    assert_eq!(series.get(1).unwrap().as_deref(), Some(&bytes_of(1, 100)));
}

#[test]
fn a_chunk_cut_short_is_deleted_as_its_series_is_listed() {
    let (dir, stores) = store();
    let id = SeriesId::new(
        "normals",
        &media(3),
        json!({"surface": "moge", "quality": "better"}),
    );
    let series = Series::open(&stores, &id, 2, Encoding::Packed).unwrap();
    for item in 0..4 {
        series.put(item, &bytes_of(item, 100)).unwrap();
    }
    drop(series);
    let cut = folder(dir.path(), &id).join("c0.bin");
    let bytes = std::fs::read(&cut).unwrap();
    std::fs::write(&cut, &bytes[..bytes.len() - 7]).unwrap();
    let again = reopened(dir.path());
    assert_eq!(again.done_of(&id).runs(), [[2, 3]]);
    assert!(!cut.exists());
}

#[test]
fn a_chunk_whose_item_does_not_unpack_is_deleted() {
    let (dir, stores) = store();
    let id = SeriesId::new(
        "vad",
        &media(4),
        json!({"model": "silero_vad", "version": "1", "device": "cpu"}),
    );
    let series = Series::open(&stores, &id, 1, Encoding::Raw).unwrap();
    series.put(7, b"not zlib").unwrap();
    drop(series);
    let again = reopened(dir.path());
    let packed = Series::open(&again, &id, 1, Encoding::Packed).unwrap();
    assert_eq!(packed.get(7).unwrap(), None);
    assert!(!folder(dir.path(), &id).join("c7.bin").exists());
}

#[test]
fn what_a_series_holds_is_told_as_its_runs() {
    let (_dir, stores) = store();
    let id = SeriesId::new("face", &media(5), json!({"face": 0, "generation": 1}));
    let series = Series::open(&stores, &id, 4, Encoding::Packed).unwrap();
    assert_eq!(series.done().runs(), [] as [[i64; 2]; 0]);
    for item in [0, 1, 2, 3, 8, 9, 20, -3] {
        series.put(item, &[1, 2, 3]).unwrap();
    }
    // What was put and is not written yet is held too.
    assert_eq!(series.done().runs(), [[-3, -3], [0, 3], [8, 9], [20, 20]]);
    series.flush().unwrap();
    assert_eq!(
        stores.done_of(&id).runs(),
        [[-3, -3], [0, 3], [8, 9], [20, 20]]
    );
    // An item put again is held once.
    series.put(9, &[4]).unwrap();
    assert_eq!(series.done().runs(), [[-3, -3], [0, 3], [8, 9], [20, 20]]);
}

#[test]
fn trimming_deletes_the_least_recently_read_first_and_never_a_series_being_written() {
    let (dir, stores) = store();
    let ids: Vec<SeriesId> = (0..4)
        .map(|n| SeriesId::new("warp", &media(6), json!({"scale": "full", "n": n})))
        .collect();
    for id in &ids[..3] {
        written(&stores, id, 1000);
    }
    // The fourth is being written: a job holds it open.
    let open = Series::open(&stores, &ids[3], 1, Encoding::Raw).unwrap();
    open.put(0, &bytes_of(0, 1000)).unwrap();
    let chunk = |n: usize| folder(dir.path(), &ids[n]).join("c0.bin");
    for (n, hours) in [(0, 3), (1, 1), (2, 2), (3, 9)] {
        read_hours_ago(&chunk(n), hours);
    }
    // The first read now: the third is the least recently read of those not being written.
    let reader = Series::open(&stores, &ids[0], 1, Encoding::Raw).unwrap();
    assert_ne!(reader.get(0).unwrap(), None);
    let held = || [0, 1, 2, 3].map(|n| chunk(n).is_file());
    let all = stores.bytes();
    stores.trim_within(all - 1);
    assert_eq!(held(), [true, true, false, true]);
    // Its series went with its last chunk, manifest and all.
    assert!(!folder(dir.path(), &ids[2]).exists());
    stores.trim_within(0);
    assert_eq!(held(), [false, false, false, true]);
    drop(open);
    stores.trim_within(0);
    assert_eq!(held(), [false; 4]);
}

/// A volume that says it has so many bytes free, whatever is written to it.
struct Free(u64);

impl columbina_cache::Volume for Free {
    fn free_bytes(&self, _dir: &Path) -> std::io::Result<u64> {
        Ok(self.0)
    }
}

#[test]
fn the_cache_keeps_free_on_the_disk_what_the_render_cache_keeps_free_as_it_is_set() {
    let project = tempfile::tempdir().unwrap();
    // The cache of the project and its budget, as the engine makes them: one folder.
    let mut room =
        crate::cache_room::Folder::open(project.path(), columbina_cache::Budget::default());
    let kept_free = room.kept_free();
    assert_eq!(
        kept_free.load(Ordering::Relaxed),
        columbina_cache::FREE_BYTES
    );
    let stores = Stores::with_limits(
        project.path(),
        Limits {
            keep_free: kept_free,
            volume: Arc::new(Free(1 << 30)),
            ..Limits::of_project()
        },
    );
    // 1 GiB is free, and 20 GiB are to be kept free: nothing is written.
    let id = SeriesId::new("stems", &media(7), json!({"process": "voice"}));
    let refused = Series::open(&stores, &id, 1, Encoding::Raw)
        .unwrap()
        .put(0, &bytes_of(0, 1000))
        .unwrap_err();
    assert!(matches!(refused, StoreError::Full), "{refused}");
    // Kept free on the disk set to 1 MiB (`cache.budget`): the AI cache keeps to it at once.
    let budget = columbina_cache::Budget {
        free_bytes: 1 << 20,
        ..columbina_cache::Budget::default()
    };
    room.set_budget(budget, &Free(1 << 30), &columbina_model::Project::sample());
    written(&stores, &id, 1000);
    assert!(folder(project.path(), &id).join("c0.bin").is_file());
}

#[test]
fn trimming_leaves_free_what_the_volume_is_to_keep() {
    let (dir, stores) = store();
    let older = SeriesId::new("stems", &media(7), json!({"process": "voice"}));
    let newer = SeriesId::new("stems", &media(7), json!({"process": "remix"}));
    written(&stores, &older, 1000);
    written(&stores, &newer, 1000);
    read_hours_ago(&folder(dir.path(), &older).join("c0.bin"), 2);
    read_hours_ago(&folder(dir.path(), &newer).join("c0.bin"), 1);
    let keep = 1 << 20;
    let tight = Stores::with_limits(
        dir.path(),
        Limits {
            keep_free: Arc::new(AtomicU64::new(keep)),
            volume: Arc::new(Free(keep - 500)),
            ..Limits::of_project()
        },
    );
    tight.trim();
    assert!(!folder(dir.path(), &older).join("c0.bin").exists());
    assert!(folder(dir.path(), &newer).join("c0.bin").is_file());
    // And a chunk is not written where the volume would keep too little free, whatever were
    // deleted: nothing is deleted for it.
    let refused = Series::open(&tight, &older, 1, Encoding::Raw)
        .unwrap()
        .put(0, &bytes_of(0, 1000))
        .unwrap_err();
    assert!(matches!(refused, StoreError::Full), "{refused}");
    assert!(folder(dir.path(), &newer).join("c0.bin").is_file());
    // Where deleting makes that room, it is made, and the chunk is written.
    let enough = Stores::with_limits(
        dir.path(),
        Limits {
            keep_free: Arc::new(AtomicU64::new(keep)),
            volume: Arc::new(Free(keep + 500)),
            ..Limits::of_project()
        },
    );
    written(&enough, &older, 1000);
    assert!(folder(dir.path(), &older).join("c0.bin").is_file());
    assert!(!folder(dir.path(), &newer).join("c0.bin").exists());
}

/// A volume that does not say what it has free.
struct Silent;

impl columbina_cache::Volume for Silent {
    fn free_bytes(&self, _dir: &Path) -> std::io::Result<u64> {
        Err(std::io::Error::other("the volume does not say"))
    }
}

#[test]
fn a_volume_that_does_not_say_what_is_free_has_nothing_written_to_it_or_deleted_for_its_sake() {
    let (dir, stores) = store();
    let ids: Vec<SeriesId> = (0..3)
        .map(|n| SeriesId::new("depth", &media(15), json!({"quality": "better", "n": n})))
        .collect();
    for id in &ids[..2] {
        written(&stores, id, 1000);
    }
    let silent = Stores::with_limits(
        dir.path(),
        Limits {
            volume: Arc::new(Silent),
            ..Limits::of_project()
        },
    );
    let chunk = |n: usize| folder(dir.path(), &ids[n]).join("c0.bin");
    let held = || [0, 1, 2].map(|n| chunk(n).is_file());
    let refused = Series::open(&silent, &ids[2], 1, Encoding::Raw)
        .unwrap()
        .put(0, &bytes_of(0, 1000))
        .unwrap_err();
    assert!(matches!(refused, StoreError::Full), "{refused}");
    assert_eq!(held(), [true, true, false]);
    silent.trim();
    assert_eq!(held(), [true, true, false]);
    // The room of the cache is kept to all the same.
    silent.trim_within(0);
    assert_eq!(held(), [false; 3]);
}

#[test]
fn a_chunk_that_no_deleting_makes_room_for_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let stores = Stores::with_limits(
        dir.path(),
        Limits {
            room: 100,
            ..limits()
        },
    );
    let id = SeriesId::new("fill", &media(8), json!({"generation": 1}));
    let series = Series::open(&stores, &id, 1, Encoding::Raw).unwrap();
    let refused = series.put(0, &bytes_of(0, 1000)).unwrap_err();
    assert!(matches!(refused, StoreError::Full), "{refused}");
    assert_eq!(refused.to_string(), "the cache of AI has no room");
    assert!(!series.has(0));
    assert!(!folder(dir.path(), &id).join("manifest.json").exists());
}

#[test]
fn a_cache_whose_folder_cannot_be_used_keeps_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no such project");
    let stores = Stores::open(&missing);
    let id = SeriesId::new("scene", &media(8), json!({"method": "classic"}));
    let series = Series::open(&stores, &id, 1, Encoding::Raw).unwrap();
    assert!(matches!(series.put(0, &[1, 2, 3]), Err(StoreError::Io(_))));
    assert_eq!(series.get(0).unwrap(), None);
    assert_eq!(stores.bytes(), 0);
    assert_eq!(stores.kinds(), [] as [KindUse; 0]);
    assert_eq!(stores.clear(None, None).unwrap(), 0);
    assert!(!missing.exists());
}

#[test]
fn a_kind_that_cannot_name_a_folder_is_refused() {
    let (_dir, stores) = store();
    let id = SeriesId::new("../render", &media(8), json!({}));
    assert!(matches!(
        Series::open(&stores, &id, 1, Encoding::Raw),
        Err(StoreError::Io(_))
    ));
}

#[test]
fn series_are_cleared_by_kind_and_by_media_as_their_manifests_say() {
    let (dir, stores) = store();
    let (seven, eight) = (media(7), media(8));
    let depth_of_seven = SeriesId::new("depth", &seven, json!({"quality": "faster"}));
    let depth_of_eight = SeriesId::new("depth", &eight, json!({"quality": "faster"}));
    let scene_of_seven = SeriesId::new("scene", &seven, json!({"method": "classic"}));
    for id in [&depth_of_seven, &depth_of_eight, &scene_of_seven] {
        let series = Series::open(&stores, id, 64, Encoding::Packed).unwrap();
        series.put(0, &bytes_of(0, 500)).unwrap();
        series.flush().unwrap();
    }
    let there = |id: &SeriesId| folder(dir.path(), id).exists();
    let deleted = stores.clear(Some("depth"), Some(seven.as_str())).unwrap();
    assert_ne!(deleted, 0);
    assert_eq!(
        [
            there(&depth_of_seven),
            there(&depth_of_eight),
            there(&scene_of_seven)
        ],
        [false, true, true]
    );
    stores.clear(None, Some(seven.as_str())).unwrap();
    assert_eq!(
        [
            there(&depth_of_seven),
            there(&depth_of_eight),
            there(&scene_of_seven)
        ],
        [false, true, false]
    );
    // A kind that no series is of deletes nothing.
    assert_eq!(stores.clear(Some("warp"), None).unwrap(), 0);
    assert_ne!(stores.clear(Some("depth"), None).unwrap(), 0);
    assert!(!there(&depth_of_eight));
    assert_eq!(stores.clear(None, None).unwrap(), 0);
    // The memory of what was cleared is let go with its files.
    let series = Series::open(&stores, &depth_of_eight, 64, Encoding::Packed).unwrap();
    assert_eq!(series.get(0).unwrap(), None);
}

#[test]
fn the_cache_tells_what_each_kind_of_series_takes() {
    let (_dir, stores) = store();
    for (kind, n) in [("depth", 12), ("depth", 13), ("stems", 12)] {
        written(&stores, &SeriesId::new(kind, &media(n), json!({})), 400);
    }
    let kinds = stores.kinds();
    let named: Vec<(&str, u64)> = kinds
        .iter()
        .map(|used| (used.kind.as_str(), used.series))
        .collect();
    assert_eq!(named, [("depth", 2), ("stems", 1)]);
    assert!(kinds.iter().all(|used| used.bytes > 400), "{kinds:?}");
    assert_eq!(
        stores.bytes(),
        kinds.iter().map(|used| used.bytes).sum::<u64>()
    );
}

#[test]
fn keys_differ_by_kind_media_and_settings_and_are_the_hash_of_what_names_them() {
    let settings = json!({"model": "da2_s", "version": "1", "device": "gpu"});
    let key = SeriesKey::of("depth", &media(9), &settings);
    assert_ne!(key, SeriesKey::of("normals", &media(9), &settings));
    assert_ne!(key, SeriesKey::of("depth", &media(10), &settings));
    assert_ne!(
        key,
        SeriesKey::of(
            "depth",
            &media(9),
            &json!({"model": "da2_s", "version": "1", "device": "cpu"})
        )
    );
    // Settings are named by their fields, in any order.
    assert_eq!(
        key,
        SeriesKey::of(
            "depth",
            &media(9),
            &json!({"device": "gpu", "version": "1", "model": "da2_s"})
        )
    );
    // The compact JSON of what names it, its fields in their order, of `SERIES_VERSION` 1.
    let named = format!(
        r#"{{"kind":"depth","media":"{}","settings":{{"device":"gpu","model":"da2_s","version":"1"}},"version":1}}"#,
        media(9)
    );
    let hash = Sha256::digest(named.as_bytes());
    assert_eq!(key.0[..], hash[..16]);
    let hex = key.hex();
    assert_eq!(hex.len(), 32);
    assert!(hex
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
    assert_eq!(SeriesKey::parse(&hex), Some(key));
    assert_eq!(SeriesKey::parse(&hex.to_uppercase()), None);
    assert_eq!(SeriesKey::parse(&hex[1..]), None);
    let id = SeriesId::new("depth", &media(9), settings.clone());
    assert_eq!(
        (id.kind, id.media.as_str(), &id.settings, id.key),
        ("depth", media(9).as_str(), &settings, key)
    );
}

#[test]
fn the_memory_cache_lets_the_least_used_items_go_first() {
    let dir = tempfile::tempdir().unwrap();
    let small = Limits {
        memory: 2_500,
        ..limits()
    };
    let id = SeriesId::new("ultra_nr", &media(11), json!({"model": "scunet"}));
    {
        let stores = Stores::with_limits(dir.path(), small.clone());
        let series = Series::open(&stores, &id, 1, Encoding::Raw).unwrap();
        for item in 0..3 {
            series.put(item, &bytes_of(item, 1000)).unwrap();
        }
    }
    let stores = Stores::with_limits(dir.path(), small);
    let series = Series::open(&stores, &id, 1, Encoding::Raw).unwrap();
    let held = || [0, 1, 2].map(|item| stores.in_memory_cache(&id, item));
    assert_eq!(held(), [false; 3]);
    for item in 0..3 {
        assert_ne!(series.get(item).unwrap(), None);
    }
    assert_eq!(held(), [false, true, true]);
    // The second read again is the latest used: the third goes as the first is read back.
    assert_ne!(series.get(1).unwrap(), None);
    assert_ne!(series.get(0).unwrap(), None);
    assert_eq!(held(), [true, true, false]);
}

#[test]
fn prefetching_fills_the_memory_cache_on_the_reading_thread_without_waiting() {
    let (dir, stores) = store();
    let id = SeriesId::new(
        "ultra_nr",
        &media(11),
        json!({"model": "scunet", "device": "cpu"}),
    );
    {
        let series = Series::open(&stores, &id, 1, Encoding::Raw).unwrap();
        for item in 0..4 {
            series.put(item, &bytes_of(item, 2000)).unwrap();
        }
    }
    drop(stores);
    let stores = reopened(dir.path());
    let held = || [0, 1, 2, 3].map(|item| stores.in_memory_cache(&id, item));
    assert_eq!(held(), [false; 4]);
    let asked = Instant::now();
    stores.prefetch(&id, 1, Encoding::Raw, vec![0, 1, 2, 3, 40]);
    assert!(asked.elapsed() < PREFETCH_RETURNS, "{:?}", asked.elapsed());
    let deadline = Instant::now() + PREFETCH_READS;
    while held() != [true; 4] {
        assert!(Instant::now() < deadline, "read ahead: {:?}", held());
        std::thread::sleep(Duration::from_millis(5));
    }
    // What is not held is passed over.
    assert!(!stores.in_memory_cache(&id, 40));
    let series = Series::open(&stores, &id, 1, Encoding::Raw).unwrap();
    assert_eq!(series.get(2).unwrap().as_deref(), Some(&bytes_of(2, 2000)));
}

#[test]
fn each_chunk_written_is_told_to_whoever_waits_on_the_cache() {
    let (_dir, stores) = store();
    let mut written = stores.written();
    let before = *written.borrow_and_update();
    let id = SeriesId::new("scene", &media(12), json!({"method": "model"}));
    let series = Series::open(&stores, &id, 2, Encoding::Packed).unwrap();
    series.put(0, &[1]).unwrap();
    assert!(!written.has_changed().unwrap());
    series.put(1, &[2]).unwrap();
    assert!(written.has_changed().unwrap());
    assert_eq!(*written.borrow_and_update(), before + 1);
}

#[test]
fn a_series_cleared_holds_nothing_and_is_written_again() {
    let (dir, stores) = store();
    let id = SeriesId::new("depth", &media(13), json!({"quality": "better"}));
    let series = Series::open(&stores, &id, 2, Encoding::Packed).unwrap();
    for item in 0..4 {
        series.put(item, &bytes_of(item, 50)).unwrap();
    }
    series.clear().unwrap();
    assert_eq!(series.done().runs(), [] as [[i64; 2]; 0]);
    assert!(!folder(dir.path(), &id).exists());
    series.put(0, &bytes_of(0, 50)).unwrap();
    series.put(1, &bytes_of(1, 50)).unwrap();
    assert_eq!(series.done().runs(), [[0, 1]]);
    assert!(folder(dir.path(), &id).join("manifest.json").is_file());
}

/// An analysis of the tests, of a kind and a version as those of video are (video spec §5).
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Counted {
    version: u32,
    kind: String,
    counts: Vec<u32>,
}

#[test]
fn analyses_are_put_and_read_back_as_their_type_and_another_version_is_refused() {
    let pixels = columbina_pixels::Store::in_memory();
    let counted = Counted {
        version: 1,
        kind: "counts".into(),
        counts: vec![3, 1, 4],
    };
    let digest = analyses::put(&pixels, &counted).unwrap();
    assert_eq!(digest.len(), 64);
    assert_eq!(analyses::get::<Counted>(&pixels, &digest).unwrap(), counted);
    assert_eq!(
        analyses::get_of::<Counted>(&pixels, &digest, "counts", 1).unwrap(),
        counted
    );
    // The same analysis made twice is one.
    assert_eq!(analyses::put(&pixels, &counted).unwrap(), digest);
    let newer = analyses::get_of::<Counted>(&pixels, &digest, "counts", 2).unwrap_err();
    assert_eq!(newer.data.unwrap()["reason"], "analysis_version");
    let other = analyses::get_of::<Counted>(&pixels, &digest, "beats", 1).unwrap_err();
    assert_eq!(other.data.unwrap()["reason"], "analysis_version");
    let missing = analyses::get::<Counted>(&pixels, &"0".repeat(64)).unwrap_err();
    assert_eq!(missing.data.unwrap()["reason"], "missing_analysis");
    let unnamed = analyses::get::<Counted>(&pixels, "not a digest").unwrap_err();
    assert_eq!(unnamed.code, rpc::INVALID_PARAMS);
    // An analysis of another shape is not read as this one.
    let shaped = analyses::put(&pixels, &json!({"version": 1, "kind": "counts"})).unwrap();
    let unlike = analyses::get::<Counted>(&pixels, &shaped).unwrap_err();
    assert_eq!(unlike.data.unwrap()["reason"], "analysis_format");
}
