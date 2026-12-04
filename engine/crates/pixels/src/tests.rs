//! The pixel store: digests, tiles and their files, sets and how their samples lie, the store
//! with what it stages, touches and collects, reads and writes across tiles and levels, the
//! pyramids at a set's edges, masks drawn, flooded, feathered, grown and combined, and their
//! outlines.
//!
//! Bounds that are guesses until run, in one table: [`AREA`], how far the area of a drawn shape
//! may be from its own; [`FEATHERED`], how far a feather may move the area of what it blurs;
//! [`EDGE`], what the pixel inside the edge of a square feathered by σ = 2 is; [`CENTRE`], what
//! the centre of a square of 32 feathered by σ = 10 is. Every other number is worked out in the
//! test that holds it.

use std::collections::HashSet;
use std::f64::consts::PI;
use std::fs;
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use sha2::{Digest as _, Sha256};

use super::*;
use crate::raster::Combine;

/// How far the area of a drawn shape may be from the shape's own, as a share of it (a guess
/// until run).
const AREA: f64 = 0.02;

/// How far a feather may move the area of a square that lies far from the plane's edges, as a
/// share of it (a guess until run).
const FEATHERED: f64 = 0.01;

/// The pixel just inside the edge of a square feathered by σ = 2: Φ(0.25) of 255 is 153 (a
/// guess until run).
const EDGE: RangeInclusive<u8> = 140..=165;

/// The centre of a square of 32 feathered by σ = 10, by boxes: (Φ(1.6) − Φ(−1.6))² of 255 is
/// 202 (a guess until run).
const CENTRE: RangeInclusive<u8> = 180..=225;

/// A tile of `format` whose bytes count up from `seed` by 7.
fn ramp(format: Format, seed: u8) -> Tile {
    let mut tile = Tile::zeroed(format);
    for (byte, at) in tile.bytes_mut().iter_mut().zip(0_u32..) {
        *byte = u8::try_from((at * 7 + u32::from(seed)) % 256).unwrap();
    }
    tile
}

/// The file at `path` made writable again, to be broken.
#[allow(
    clippy::permissions_set_readonly_false,
    reason = "a test makes a file of the store writable, to break it"
)]
fn writable(path: &Path) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions).unwrap();
}

/// How many pixels a mask covers: its bytes added up, over 255.
fn area(mask: &Plane<u8>) -> f64 {
    mask.data.iter().map(|value| f64::from(*value)).sum::<f64>() / 255.0
}

/// Its bytes added up.
fn total(mask: &Plane<u8>) -> u32 {
    mask.data.iter().map(|value| u32::from(*value)).sum()
}

fn assert_close(got: f64, want: f64, share: f64) {
    assert!(
        (got - want).abs() <= want.abs() * share,
        "{got} is not within {share} of {want}"
    );
}

/// `n` quarters, from 0 to 15.75 again and again: values that half floats hold exactly.
fn quarters(n: u32) -> f32 {
    f32::from(u16::try_from(n % 64).unwrap()) / 4.0
}

#[test]
fn a_digest_is_written_as_64_lowercase_hexadecimal_digits() {
    let digest = Digest::of(b"columbina");
    let hex = digest.hex();
    assert_eq!(hex.len(), 64);
    assert_eq!(Digest::parse(&hex), Some(digest));
    assert_eq!(Digest::parse(&hex.to_uppercase()), None);
    assert_eq!(Digest::parse(&hex[1..]), None);
    assert_eq!(
        serde_json::to_string(&digest).unwrap(),
        format!("\"{hex}\"")
    );
    assert_eq!(
        serde_json::from_str::<Digest>(&format!("\"{hex}\"")).unwrap(),
        digest
    );
    assert!(serde_json::from_str::<Digest>("\"abc\"").is_err());
    assert!(!digest.is_provisional());
    assert!(Digest::provisional(1, 2).is_provisional());
    let text = format!(
        r#"{{"a":"{hex}","b":["{hex}","x{hex}"],"c":"{}"}}"#,
        &hex[..63]
    );
    assert_eq!(named_in(text.as_bytes()), [digest, digest]);
}

#[test]
fn a_tile_comes_back_from_its_file_and_is_named_by_the_sha256_of_its_canonical_bytes() {
    let tile = ramp(Format::Rgba16f, 3);
    let encoded = tile.encode();
    assert_eq!(Tile::decode(&encoded).unwrap(), tile);
    let canonical = tile.canonical();
    assert_eq!(
        &canonical[..16],
        b"CLMBTILE\x01\x01\x00\x00\x00\x01\x00\x01"
    );
    assert_eq!(canonical.len(), 16 + 256 * 256 * 8);
    let mut sha = [0u8; 32];
    sha.copy_from_slice(&Sha256::digest(&canonical)[..]);
    assert_eq!(tile.digest(), Digest(sha));
    assert_eq!(tile.digest(), Digest::of(&canonical));
    assert!(matches!(
        Tile::decode(&encoded[..encoded.len() / 2]),
        Err(PixelsError::Corrupt(_))
    ));
    assert!(matches!(
        Tile::decode(b"not a tile"),
        Err(PixelsError::Corrupt(_))
    ));
    let mask = ramp(Format::R8, 1);
    assert_eq!(Tile::decode(&mask.encode()).unwrap(), mask);
    assert_eq!(mask.canonical()[9], 2);
    assert!(matches!(
        Tile::new(Format::R8, vec![0; 10]),
        Err(PixelsError::Format(_))
    ));
    let mut field = Tile::zeroed(Format::Rg16f);
    let halves: Vec<u16> = (0_u16..7).cycle().take(256 * 256 * 2).collect();
    field.set_halves(&halves);
    assert_eq!(field.halves(), halves);
    assert!(Tile::filled(Format::R8, 9).is_uniform(9));
    assert!(!field.is_uniform(0));
}

#[test]
fn a_set_is_written_as_compact_json_with_its_fields_in_order() {
    let digest = Tile::filled(Format::R8, 7).digest();
    let hex = digest.hex();
    let set = TileSet {
        fill: 255,
        ..TileSet::new(Format::R8, 300, 20, 1)
    }
    .with([(1, 0, Some(digest))]);
    assert_eq!(
        String::from_utf8(set.canonical()).unwrap(),
        format!(
            r#"{{"format":"r8","width":300,"height":20,"cell":1,"fill":255,"tiles":[[1,0,"{hex}"]]}}"#
        )
    );
    assert_eq!(set.digest(), Digest::of(&set.canonical()));
    assert_eq!(
        serde_json::from_slice::<TileSet>(&set.canonical()).unwrap(),
        set
    );
    let field = TileSet::new(Format::Rg16f, 2, 3, 4);
    assert_eq!(
        String::from_utf8(field.canonical()).unwrap(),
        r#"{"format":"rg16f","width":2,"height":3,"cell":4,"tiles":[]}"#
    );
    assert_eq!(set.columns(), 2);
    assert_eq!(set.rows(), 1);
    assert_eq!(set.get(1, 0), Some(digest));
    assert_eq!(set.get(0, 0), None);
    assert_eq!(set.with([(1, 0, None)]).tiles, [] as [Placed; 0]);
    let wrong = [
        TileSet {
            tiles: vec![Placed(1, 0, digest), Placed(0, 0, digest)],
            ..TileSet::new(Format::R8, 512, 10, 1)
        },
        TileSet {
            tiles: vec![Placed(2, 0, digest)],
            ..TileSet::new(Format::R8, 512, 10, 1)
        },
        TileSet {
            fill: 1,
            ..TileSet::new(Format::Rgba16f, 10, 10, 1)
        },
        TileSet::new(Format::R8, 0, 10, 1),
        TileSet::new(Format::R8, 10, 10, 0),
    ];
    for set in wrong {
        assert!(
            matches!(set.check(), Err(PixelsError::Format(_))),
            "{set:?}"
        );
    }
}

#[test]
fn a_set_of_a_larger_cell_has_its_samples_on_the_corners_of_its_cells_whatever_its_format() {
    assert_eq!(TileSet::samples_over((1000, 601), 4), (251, 152));
    assert_eq!(TileSet::samples_over((1000, 601), 1), (1000, 601));
    let field = TileSet::over_picture(Format::Rg16f, (1000, 601), 4);
    let freeze = TileSet::over_picture(Format::R8, (1000, 601), 4);
    assert_eq!((field.width, field.height), (251, 152));
    assert_eq!((freeze.width, freeze.height), (251, 152));
    assert_eq!(field.position(0, 0), [0.0, 0.0]);
    assert_eq!(field.position(250, 151), [1000.0, 604.0]);
    assert_eq!(freeze.position(3, 2), [12.0, 8.0]);
    assert_eq!(field.at_picture([10.0, 6.0]), [2.5, 1.5]);
    let mask = TileSet::over_picture(Format::R8, (1000, 601), 1);
    assert_eq!(mask.position(0, 0), [0.5, 0.5]);
    assert_eq!(mask.at_picture([10.5, 6.5]), [10.0, 6.0]);
    let store = Store::in_memory();
    let mut plane = Plane::new(251, 152, [0.0_f32; 2]);
    *plane.at_mut(250, 151) = [1.5, -2.25];
    let written = write_field(&store, &field, (0, 0), &plane, true).unwrap();
    assert_eq!(written.tiles.len(), 1);
    let read = read_field(&store, &written, Rect::new(249, 150, 253, 153)).unwrap();
    assert_eq!(read.at(1, 1), [1.5, -2.25]);
    assert_eq!(read.at(3, 2), [0.0, 0.0]);
}

#[test]
fn a_store_keeps_what_is_put_and_says_what_it_has() {
    let project = tempfile::tempdir().unwrap();
    let store = Store::open(project.path()).unwrap();
    assert!(!project.path().join(PIXELS_DIR).exists());
    let tile = ramp(Format::R8, 5);
    let digest = store.put_tile(&tile).unwrap();
    assert_eq!(digest, tile.digest());
    assert!(store.has(Kind::Tile, &digest));
    assert!(!store.has(Kind::Set, &digest));
    assert_eq!(*store.tile(&digest).unwrap(), tile);
    let path = store.path_of(Kind::Tile, &digest).unwrap();
    assert_eq!(
        path,
        project
            .path()
            .join("pixels")
            .join("tiles")
            .join(&digest.hex()[..2])
            .join(format!("{}.tile", digest.hex()))
    );
    assert!(path.is_file());
    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    assert_eq!(store.put_tile(&tile).unwrap(), digest);
    let again = Store::open(project.path()).unwrap();
    assert!(again.has(Kind::Tile, &digest));
    assert_eq!(*again.tile(&digest).unwrap(), tile);
    let set = TileSet::new(Format::R8, 256, 256, 1).with([(0, 0, Some(digest))]);
    let named = store.put_set(&set).unwrap();
    assert_eq!(named, set.digest());
    assert_eq!(*again.set(&named).unwrap(), set);
    let analysis = br#"{"faces":[]}"#;
    let analysed = store.put_analysis(analysis).unwrap();
    assert_eq!(analysed, Digest::of(analysis));
    assert_eq!(again.analysis(&analysed).unwrap().as_slice(), analysis);
    assert!(matches!(
        store.put_analysis(b"not json"),
        Err(PixelsError::Format(_))
    ));
    let absent = Tile::filled(Format::R8, 1).digest();
    assert!(!again.has(Kind::Tile, &absent));
    assert!(matches!(
        again.tile(&absent),
        Err(PixelsError::Missing(missing)) if missing == absent
    ));
    assert!(matches!(again.set(&absent), Err(PixelsError::Missing(_))));
    let unstored = TileSet::new(Format::R8, 10, 10, 1).with([(0, 0, Some(absent))]);
    assert!(matches!(
        store.put_set(&unstored),
        Err(PixelsError::Missing(missing)) if missing == absent
    ));
}

#[test]
fn a_file_that_does_not_hash_to_its_name_reads_as_missing_and_is_put_right_again() {
    let project = tempfile::tempdir().unwrap();
    let store = Store::open(project.path()).unwrap();
    let tile = ramp(Format::R8, 2);
    let digest = store.put_tile(&tile).unwrap();
    let path = store.path_of(Kind::Tile, &digest).unwrap();
    writable(&path);
    fs::write(&path, Tile::filled(Format::R8, 9).encode()).unwrap();
    let fresh = Store::open(project.path()).unwrap();
    assert!(matches!(
        fresh.tile(&digest),
        Err(PixelsError::Missing(missing)) if missing == digest
    ));
    let set = store.put_set(&TileSet::new(Format::R8, 10, 10, 1)).unwrap();
    let set_path = store.path_of(Kind::Set, &set).unwrap();
    writable(&set_path);
    fs::write(&set_path, b"{}").unwrap();
    assert!(matches!(fresh.set(&set), Err(PixelsError::Missing(_))));
    assert_eq!(fresh.put_tile(&tile).unwrap(), digest);
    let mended = Store::open(project.path()).unwrap();
    assert_eq!(*mended.tile(&digest).unwrap(), tile);
}

#[test]
fn staged_digests_are_provisional_and_persisting_a_set_stores_it_with_all_its_tiles() {
    let project = tempfile::tempdir().unwrap();
    let store = Store::open(project.path()).unwrap();
    let kept = store.put_tile(&ramp(Format::R8, 3)).unwrap();
    let staged = store.stage_tile(ramp(Format::R8, 5));
    assert!(staged.is_provisional());
    assert!(!kept.is_provisional());
    assert!(store.has(Kind::Tile, &staged));
    assert_eq!(*store.tile(&staged).unwrap(), ramp(Format::R8, 5));
    let set =
        TileSet::new(Format::R8, 512, 300, 1).with([(0, 0, Some(kept)), (1, 1, Some(staged))]);
    assert_eq!(set.provisional(), [staged]);
    let provisional = store.stage_set(set);
    assert!(provisional.is_provisional());
    assert!(store.staging());
    assert!(store.has(Kind::Set, &provisional));
    let staged_set = store.set(&provisional).unwrap();
    assert!(matches!(
        store.put_set(&staged_set),
        Err(PixelsError::Format(_))
    ));
    let real = store.persist_set(&provisional).unwrap();
    assert!(!real.is_provisional());
    assert_eq!(store.persist_set(&real).unwrap(), real);
    let fresh = Store::open(project.path()).unwrap();
    let persisted = fresh.set(&real).unwrap();
    assert_eq!(persisted.get(0, 0), Some(kept));
    let moved = persisted.get(1, 1).unwrap();
    assert!(!moved.is_provisional());
    assert_eq!(*fresh.tile(&moved).unwrap(), ramp(Format::R8, 5));
    for placed in &persisted.tiles {
        assert!(store.path_of(Kind::Tile, &placed.2).unwrap().is_file());
    }
    assert!(store.staged_bytes() > 0);
    store.unstage(&[provisional, staged]);
    assert!(!store.staging());
    assert_eq!(store.staged_bytes(), 0);
    assert!(matches!(
        store.persist_set(&provisional),
        Err(PixelsError::Missing(_))
    ));
}

#[test]
fn a_write_that_is_not_persisted_stages_the_tiles_that_change() {
    let store = Store::in_memory();
    let base = TileSet::new(Format::R8, 600, 20, 1);
    let written = write_r8(&store, &base, (250, 0), &Plane::new(10, 4, 200), false).unwrap();
    assert_eq!(written.tiles.len(), 2);
    assert!(written.tiles.iter().all(|placed| placed.2.is_provisional()));
    let digest = store.stage_set(written);
    let real = store.persist_set(&digest).unwrap();
    let stored = store.set(&real).unwrap();
    assert!(stored.tiles.iter().all(|placed| !placed.2.is_provisional()));
    let back = read_r8(&store, &stored, Rect::new(248, 0, 262, 5), 0).unwrap();
    assert_eq!(back.at(0, 0), 0);
    assert_eq!(back.at(2, 0), 200);
    assert_eq!(back.at(11, 3), 200);
    assert_eq!(back.at(12, 3), 0);
    assert_eq!(back.at(5, 4), 0);
    let cleared = write_r8(&store, &stored, (250, 0), &Plane::new(10, 4, 0), true).unwrap();
    assert_eq!(cleared.tiles, [] as [Placed; 0]);
}

#[test]
fn touched_holds_what_was_put_read_and_staged() {
    let project = tempfile::tempdir().unwrap();
    let writer = Store::open(project.path()).unwrap();
    let read = writer.put_tile(&ramp(Format::R8, 1)).unwrap();
    let store = Store::open(project.path()).unwrap();
    let put = store.put_tile(&ramp(Format::R8, 2)).unwrap();
    store.tile(&read).unwrap();
    let staged = store.stage_tile(ramp(Format::R8, 3));
    let touched = store.touched();
    assert!(touched.contains(&put));
    assert!(touched.contains(&read));
    assert!(touched.contains(&staged));
    assert!(!writer.touched().contains(&put));
    // A set that is read brings its tiles with it, and what `has` is asked of is touched
    // whether or not it is there.
    let inner = writer.put_tile(&ramp(Format::R8, 4)).unwrap();
    let set = writer
        .put_set(&TileSet::new(Format::R8, 10, 10, 1).with([(0, 0, Some(inner))]))
        .unwrap();
    let reader = Store::open(project.path()).unwrap();
    reader.set(&set).unwrap();
    let asked = Tile::filled(Format::R8, 6).digest();
    assert!(!reader.has(Kind::Tile, &asked));
    let touched = reader.touched();
    assert!(touched.contains(&set));
    assert!(touched.contains(&inner));
    assert!(touched.contains(&asked));
    assert!(!touched.contains(&put));
}

#[test]
fn the_garbage_keeps_what_is_kept_and_new_and_deletes_old_files_that_are_not() {
    let project = tempfile::tempdir().unwrap();
    let writer = Store::open(project.path()).unwrap();
    let named = writer.put_tile(&ramp(Format::R8, 1)).unwrap();
    let loose = writer.put_tile(&ramp(Format::R8, 2)).unwrap();
    let kept_tile = writer.put_tile(&ramp(Format::R8, 3)).unwrap();
    let masked_tile = writer.put_tile(&ramp(Format::R8, 4)).unwrap();
    let set = writer
        .put_set(&TileSet::new(Format::R8, 300, 10, 1).with([(1, 0, Some(named))]))
        .unwrap();
    let masked = writer
        .put_set(&TileSet::new(Format::R8, 20, 20, 4).with([(0, 0, Some(masked_tile))]))
        .unwrap();
    let analysis = writer
        .put_analysis(format!(r#"{{"people":[{{"mask":"{}"}}]}}"#, masked.hex()).as_bytes())
        .unwrap();
    let part = project
        .path()
        .join("pixels")
        .join(".part")
        .join("left.part");
    fs::write(&part, b"half").unwrap();
    let keep: HashSet<Digest> = [set, kept_tile, analysis].into_iter().collect();
    let none: HashSet<Digest> = HashSet::new();
    let fresh = Store::open(project.path()).unwrap();
    assert_eq!(
        fresh
            .collect(&keep, &none, SystemTime::UNIX_EPOCH, SystemTime::now())
            .unwrap(),
        Collected::default()
    );
    // The first collection that sees the loose tile unnamed keeps it, and the one a month later
    // deletes it; the file being written that was left is deleted at once.
    let later = SystemTime::now() + Duration::from_hours(1);
    let collected = fresh.collect(&keep, &none, later, later).unwrap();
    assert_eq!((collected.files, collected.waiting), (1, 1));
    assert!(writer.path_of(Kind::Tile, &loose).unwrap().is_file());
    assert!(!part.exists());
    // Seen unnamed every five days (sessions of the project), it waits.
    let day = Duration::from_hours(24);
    for days in [5, 10, 15, 20, 25] {
        let seen = fresh
            .collect(&keep, &none, later, later + day * days)
            .unwrap();
        assert_eq!((seen.files, seen.waiting), (0, 1), "day {days}");
    }
    let month = later + UNNAMED_FOR;
    let collected = fresh.collect(&keep, &none, later, month).unwrap();
    assert_eq!((collected.files, collected.waiting), (1, 0));
    assert!(!writer.path_of(Kind::Tile, &loose).unwrap().exists());
    let remaining = [
        (Kind::Tile, named),
        (Kind::Tile, kept_tile),
        (Kind::Tile, masked_tile),
        (Kind::Set, set),
        (Kind::Set, masked),
        (Kind::Analysis, analysis),
    ];
    for (kind, digest) in remaining {
        assert!(
            writer.path_of(kind, &digest).unwrap().is_file(),
            "{kind:?} {digest}"
        );
    }
    // A third session keeps only what it touched: and nothing while it stages.
    let third = Store::open(project.path()).unwrap();
    let touched = third.put_tile(&ramp(Format::R8, 9)).unwrap();
    let staged = third.stage_tile(ramp(Format::R8, 8));
    assert_eq!(
        third.collect(&none, &none, later, month).unwrap(),
        Collected::default()
    );
    third.unstage(&[staged]);
    assert_eq!(
        third.collect(&none, &none, later, month).unwrap().waiting,
        6
    );
    for days in [5, 10, 15, 20, 25] {
        let seen = third.collect(&none, &none, later, month + day * days);
        assert_eq!(seen.unwrap().waiting, 6, "day {days}");
    }
    assert_eq!(
        third
            .collect(&none, &none, later, month + UNNAMED_FOR)
            .unwrap()
            .files,
        6
    );
    assert!(third.path_of(Kind::Tile, &touched).unwrap().is_file());
    assert!(!third.path_of(Kind::Set, &set).unwrap().exists());
}

/// The file at `path` deleted, its read-only mark cleared first (Windows deletes no read-only
/// file).
#[allow(
    clippy::permissions_set_readonly_false,
    reason = "to delete a file of the store as a sync or a person would"
)]
fn removed(path: &Path) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions).unwrap();
    fs::remove_file(path).unwrap();
}

#[test]
fn the_garbage_deletes_nothing_where_a_named_set_or_a_tile_of_a_kept_set_is_not_there() {
    let project = tempfile::tempdir().unwrap();
    let writer = Store::open(project.path()).unwrap();
    let tile = writer.put_tile(&ramp(Format::R8, 1)).unwrap();
    let loose = writer.put_tile(&ramp(Format::R8, 2)).unwrap();
    let other_tile = writer.put_tile(&ramp(Format::R8, 3)).unwrap();
    let set = writer
        .put_set(&TileSet::new(Format::R8, 10, 10, 1).with([(0, 0, Some(tile))]))
        .unwrap();
    let other = writer
        .put_set(&TileSet::new(Format::R8, 20, 10, 1).with([(0, 0, Some(other_tile))]))
        .unwrap();
    let later = SystemTime::now() + Duration::from_hours(1);
    let month = later + UNNAMED_FOR;
    let named: HashSet<Digest> = [set].into_iter().collect();
    let none: HashSet<Digest> = HashSet::new();
    // A month ago, a collection saw the loose tile and the other set unnamed.
    let first = Store::open(project.path()).unwrap();
    assert_eq!(
        first.collect(&named, &named, later, later).unwrap().waiting,
        3
    );
    // The set that the project names is not there (a sync has brought its tiles alone): nothing
    // is deleted, its tile least of all.
    removed(&writer.path_of(Kind::Set, &set).unwrap());
    let refused = Store::open(project.path())
        .unwrap()
        .collect(&named, &named, later, month);
    assert!(
        matches!(refused, Err(PixelsError::Missing(missing)) if missing == set),
        "{refused:?}"
    );
    // A kept set is there, but a tile of it is not: nothing is deleted either.
    let kept: HashSet<Digest> = [other].into_iter().collect();
    removed(&writer.path_of(Kind::Tile, &other_tile).unwrap());
    let refused = Store::open(project.path())
        .unwrap()
        .collect(&kept, &none, later, month);
    assert!(
        matches!(refused, Err(PixelsError::Missing(missing)) if missing == other_tile),
        "{refused:?}"
    );
    for (kind, digest) in [(Kind::Tile, tile), (Kind::Tile, loose), (Kind::Set, other)] {
        assert!(
            writer.path_of(kind, &digest).unwrap().is_file(),
            "{kind:?} {digest}"
        );
    }
}

#[test]
fn a_file_named_again_leaves_the_record_and_a_lost_record_starts_every_clock_again() {
    let project = tempfile::tempdir().unwrap();
    let writer = Store::open(project.path()).unwrap();
    let set = writer.put_set(&TileSet::new(Format::R8, 3, 1, 1)).unwrap();
    let later = SystemTime::now() + Duration::from_hours(1);
    let day = Duration::from_hours(24);
    let none: HashSet<Digest> = HashSet::new();
    let named: HashSet<Digest> = [set].into_iter().collect();
    // Each collection as a session of its own makes it: one that touches nothing.
    let collect = |keep: &HashSet<Digest>, at: SystemTime| {
        Store::open(project.path())
            .unwrap()
            .collect(keep, keep, later, at)
            .unwrap()
    };
    let record = project
        .path()
        .join("pixels")
        .join("index")
        .join("unnamed.json");
    let key = format!("set/{}", set.hex());
    // An older project.json, which names it not: it is recorded, and waits.
    assert_eq!(collect(&none, later).waiting, 1);
    assert!(fs::read_to_string(&record).unwrap().contains(&key));
    // Day 29: the newer one is back, and names it: it leaves the record.
    assert_eq!(collect(&named, later + day * 29), Collected::default());
    assert!(!fs::read_to_string(&record).unwrap().contains(&key));
    // The older one again on day 30: the clock starts from then, so on day 59 it is there.
    assert_eq!(collect(&none, later + day * 30).waiting, 1);
    let kept = collect(&none, later + day * 59);
    assert_eq!((kept.files, kept.waiting), (0, 1));
    // A record that is broken (or lost) starts every clock again.
    fs::write(&record, b"broken").unwrap();
    let kept = collect(&none, later + day * 61);
    assert_eq!((kept.files, kept.waiting), (0, 1));
    assert!(writer.path_of(Kind::Set, &set).unwrap().is_file());
    // Seen unnamed every five days from then.
    for days in [66, 71, 76, 81, 86] {
        assert_eq!(collect(&none, later + day * days).waiting, 1, "day {days}");
    }
    // Unnamed for 30 days since by the record: it is deleted, and leaves the record.
    let deleted = collect(&none, later + day * 91);
    assert_eq!((deleted.files, deleted.waiting), (1, 0));
    assert!(!writer.path_of(Kind::Set, &set).unwrap().exists());
    assert!(!fs::read_to_string(&record).unwrap().contains(&key));
}

#[test]
fn a_file_seen_unnamed_twice_a_month_apart_with_no_collection_between_is_not_deleted() {
    // It may have been named all that month: a project.json put back for a while, then the
    // older one again. No collection saw it named, so only the gap tells.
    let project = tempfile::tempdir().unwrap();
    let writer = Store::open(project.path()).unwrap();
    let set = writer.put_set(&TileSet::new(Format::R8, 3, 1, 1)).unwrap();
    let later = SystemTime::now() + Duration::from_hours(1);
    let day = Duration::from_hours(24);
    let none: HashSet<Digest> = HashSet::new();
    let collect = |at: SystemTime| {
        Store::open(project.path())
            .unwrap()
            .collect(&none, &none, later, at)
            .unwrap()
    };
    assert_eq!(collect(later).waiting, 1);
    let kept = collect(later + day * 31);
    assert_eq!((kept.files, kept.waiting), (0, 1));
    assert!(writer.path_of(Kind::Set, &set).unwrap().is_file());
    // Its clock started again on day 31: on day 60, seen every week since, it is still there.
    for days in [38, 45, 52, 59] {
        assert_eq!(collect(later + day * days).files, 0, "day {days}");
    }
    assert!(writer.path_of(Kind::Set, &set).unwrap().is_file());
    assert_eq!(collect(later + day * 61).files, 1);
    assert_eq!(SEEN_WITHIN, day * 7);
}

#[test]
fn a_collection_that_fails_takes_what_the_project_names_out_of_the_record() {
    let project = tempfile::tempdir().unwrap();
    let writer = Store::open(project.path()).unwrap();
    let set = writer.put_set(&TileSet::new(Format::R8, 3, 1, 1)).unwrap();
    let gone = writer.put_set(&TileSet::new(Format::R8, 5, 1, 1)).unwrap();
    let later = SystemTime::now() + Duration::from_hours(1);
    let day = Duration::from_hours(24);
    let none: HashSet<Digest> = HashSet::new();
    let record = project
        .path()
        .join("pixels")
        .join("index")
        .join("unnamed.json");
    let key = format!("set/{}", set.hex());
    // An older project.json named neither: both are in the record.
    let first = Store::open(project.path()).unwrap();
    assert_eq!(
        first.collect(&none, &none, later, later).unwrap().waiting,
        2
    );
    assert!(fs::read_to_string(&record).unwrap().contains(&key));
    // The newer one names the set, and needs the other, which a sync has not brought back: the
    // collection fails, deletes nothing, and the set it names leaves the record all the same.
    removed(&writer.path_of(Kind::Set, &gone).unwrap());
    let named: HashSet<Digest> = [set].into_iter().collect();
    let required: HashSet<Digest> = [gone].into_iter().collect();
    let refused =
        Store::open(project.path())
            .unwrap()
            .collect(&named, &required, later, later + day);
    assert!(
        matches!(refused, Err(PixelsError::Missing(missing)) if missing == gone),
        "{refused:?}"
    );
    assert!(!fs::read_to_string(&record).unwrap().contains(&key));
    assert!(writer.path_of(Kind::Set, &set).unwrap().is_file());
}

#[test]
fn samples_are_read_and_written_across_the_edges_of_tiles_and_at_levels() {
    let store = Store::in_memory();
    let base = TileSet::new(Format::Rgba16f, 600, 300, 1);
    let mut plane = Plane::new(100, 100, [0.0_f32; 4]);
    for y in 0..100 {
        for x in 0..100 {
            *plane.at_mut(x, y) = [quarters(x), quarters(y), 0.5, 1.0];
        }
    }
    let written = write_rgba(&store, &base, (200, 200), &plane, false).unwrap();
    assert_eq!(written.tiles.len(), 4);
    assert!(written.tiles.iter().all(|placed| placed.2.is_provisional()));
    let whole = Rect::new(200, 200, 300, 300);
    assert_eq!(read_rgba(&store, &written, whole, 0).unwrap(), plane);
    assert_eq!(
        read_rgba(&store, &written, Rect::new(-10, 290, 10, 310), 0).unwrap(),
        Plane::new(20, 20, [0.0; 4])
    );
    let stored = write_rgba(&store, &base, (200, 200), &plane, true).unwrap();
    assert!(stored.tiles.iter().all(|placed| !placed.2.is_provisional()));
    assert_eq!(read_rgba(&store, &stored, whole, 0).unwrap(), plane);
    let level = read_rgba(&store, &stored, Rect::new(100, 100, 150, 150), 1).unwrap();
    for y in 0..50 {
        for x in 0..50 {
            let across = f32::midpoint(quarters(2 * x), quarters(2 * x + 1));
            let down = f32::midpoint(quarters(2 * y), quarters(2 * y + 1));
            assert_eq!(level.at(x, y), [across, down, 0.5, 1.0], "at {x}, {y}");
        }
    }
    let cleared = write_rgba(
        &store,
        &stored,
        (150, 150),
        &Plane::new(200, 200, [0.0; 4]),
        true,
    )
    .unwrap();
    assert_eq!(cleared.tiles, [] as [Placed; 0]);
    assert!(matches!(
        read_r8(&store, &stored, whole, 0),
        Err(PixelsError::Format(_))
    ));
    assert!(matches!(
        read_rgba(&store, &stored, Rect::new(10, 0, 0, 10), 0),
        Err(PixelsError::Outside)
    ));
}

#[test]
fn a_mask_reads_as_its_fill_past_its_tiles_and_at_levels_past_those_of_its_tiles() {
    let store = Store::in_memory();
    let revealed = TileSet {
        fill: 255,
        ..TileSet::new(Format::R8, 1000, 600, 1)
    };
    assert_eq!(
        read_r8(&store, &revealed, Rect::new(0, 0, 4, 3), 9).unwrap(),
        Plane::new(4, 3, 255)
    );
    let still = write_r8(&store, &revealed, (0, 0), &Plane::new(1000, 600, 255), true).unwrap();
    assert_eq!(still.tiles, [] as [Placed; 0]);
    let even = write_r8(
        &store,
        &TileSet::new(Format::R8, 1000, 600, 1),
        (0, 0),
        &Plane::new(1000, 600, 100),
        true,
    )
    .unwrap();
    assert_eq!(even.tiles.len(), 12);
    assert_eq!(
        read_r8(&store, &even, Rect::new(0, 0, 3, 3), 9).unwrap(),
        Plane {
            width: 3,
            height: 3,
            data: vec![100, 100, 0, 100, 100, 0, 0, 0, 0],
        }
    );
    assert_eq!(
        read_r8(&store, &even, Rect::new(0, 0, 1, 1), 12).unwrap(),
        Plane::new(1, 1, 100)
    );
    assert_eq!(
        read_r8(&store, &even, Rect::new(0, 0, 1, 1), 64).unwrap(),
        Plane::new(1, 1, 100)
    );
}

#[test]
fn the_pyramid_of_a_tile_averages_only_what_lies_inside_its_set() {
    let store = Store::in_memory();
    // Column x of the tile holds 2x to column 44, and 250 past it: what lies past a set's edge
    // is never counted.
    let mut tile = Tile::zeroed(Format::R8);
    for (byte, at) in tile.bytes_mut().iter_mut().zip(0_u32..) {
        let x = at % 256;
        *byte = if x < 45 {
            u8::try_from(2 * x).unwrap()
        } else {
            250
        };
    }
    let digest = store.put_tile(&tile).unwrap();
    // A set of a width of 300: its second column of tiles holds 44 of its columns.
    let set = TileSet::new(Format::R8, 300, 256, 1).with([(1, 0, Some(digest))]);
    assert_eq!(set.inside(1, 0), (44, 256));
    let mips = store.mips(&set, 1, 0).unwrap();
    assert!(Arc::ptr_eq(&mips, &store.mips(&set, 1, 0).unwrap()));
    assert_eq!(mips.levels.len(), 9);
    assert_eq!(mips.levels[0].len(), 256 * 256);
    assert_eq!(mips.levels[8].len(), 1);
    assert_eq!(mips.sample(0, 44, 0), [0]);
    assert_eq!(mips.sample(1, 0, 0), [1]);
    // The last of the 22 samples inside, at level 1, is the mean of the last two columns
    // inside (84 and 86); the one after it is outside, the fill.
    assert_eq!(mips.sample(1, 21, 7), [85]);
    assert_eq!(mips.sample(1, 22, 7), [0]);
    assert_eq!(mips.sample(2, 10, 0), [83]);
    assert_eq!(mips.sample(3, 5, 0), [83]);
    assert_eq!(mips.sample(8, 0, 0), [54]);
    // Of a width of 301 (45 columns inside), the last sample of level 1 is the mean of column
    // 44 alone (88), and the means of uneven counts round as they go.
    let wider = TileSet::new(Format::R8, 301, 256, 1).with([(1, 0, Some(digest))]);
    let mips = store.mips(&wider, 1, 0).unwrap();
    assert_eq!(mips.sample(1, 22, 0), [88]);
    assert_eq!(mips.sample(3, 5, 0), [86]);
    assert_eq!(mips.sample(4, 2, 0), [79]);
    assert_eq!(mips.sample(8, 0, 0), [55]);
    // Half floats are averaged as floats.
    let rgba = write_rgba(
        &store,
        &TileSet::new(Format::Rgba16f, 2, 2, 1),
        (0, 0),
        &Plane {
            width: 2,
            height: 2,
            data: vec![[1.0; 4], [2.0; 4], [3.0; 4], [4.0; 4]],
        },
        true,
    )
    .unwrap();
    let level = read_rgba(&store, &rgba, Rect::new(0, 0, 1, 1), 1).unwrap();
    assert_eq!(level.at(0, 0), [2.5; 4]);
    assert!(matches!(store.mips(&set, 2, 0), Err(PixelsError::Outside)));
}

#[test]
fn shapes_are_drawn_to_their_areas_and_a_polygon_by_the_even_odd_rule() {
    let rect = raster::rect(200, 100, [10.25, 20.5, 100.5, 50.25]);
    assert_close(area(&rect), 100.5 * 50.25, AREA);
    let whole = raster::rect(10, 10, [2.0, 3.0, 4.0, 5.0]);
    assert_eq!(total(&whole), 20 * 255);
    assert_eq!(raster::bounds(&whole), Some([2, 3, 4, 5]));
    assert_eq!(raster::rect(10, 10, [6.0, 8.0, -4.0, -5.0]), whole);
    let ellipse = raster::ellipse(200, 100, [20.0, 10.0, 80.0, 50.0]);
    assert_close(area(&ellipse), PI * 40.0 * 25.0, AREA);
    assert_eq!(ellipse.at(60, 35), 255);
    assert_eq!(ellipse.at(21, 11), 0);
    let holed = raster::polygon(
        120,
        120,
        &[
            [0.0, 0.0],
            [100.0, 0.0],
            [100.0, 100.0],
            [0.0, 100.0],
            [0.0, 0.0],
            [25.0, 25.0],
            [25.0, 75.0],
            [75.0, 75.0],
            [75.0, 25.0],
            [25.0, 25.0],
        ],
    );
    assert_close(area(&holed), 7500.0, AREA);
    assert_eq!(holed.at(50, 50), 0);
    assert_eq!(holed.at(10, 10), 255);
    assert_eq!(holed.at(110, 10), 0);
    let twice = raster::polygon(
        50,
        50,
        &[
            [5.0, 5.0],
            [45.0, 5.0],
            [45.0, 45.0],
            [5.0, 45.0],
            [5.0, 5.0],
            [45.0, 5.0],
            [45.0, 45.0],
            [5.0, 45.0],
        ],
    );
    assert_eq!(raster::bounds(&twice), None);
    let triangle = raster::polygon(40, 40, &[[0.0, 0.0], [32.0, 0.0], [0.0, 32.0]]);
    assert_close(area(&triangle), 512.0, AREA);
}

#[test]
fn a_flood_takes_what_is_joined_to_its_point_where_contiguous_and_all_that_is_like_it_where_not() {
    let like = |x: u32, y: u32| {
        let across = (2..6).contains(&x) || (10..14).contains(&x);
        u8::from(across && (2..6).contains(&y)) * 255
    };
    let joined = raster::flood(16, 8, (3, 3), &like, true);
    assert_eq!(raster::bounds(&joined), Some([2, 2, 4, 4]));
    assert_eq!(total(&joined), 16 * 255);
    let all = raster::flood(16, 8, (3, 3), &like, false);
    assert_eq!(raster::bounds(&all), Some([2, 2, 12, 4]));
    assert_eq!(total(&all), 32 * 255);
    assert_eq!(
        raster::bounds(&raster::flood(16, 8, (0, 0), &like, true)),
        None
    );
    // A soft edge beside what is taken is kept; what is soft and apart is not.
    let soft = |x: u32, y: u32| -> u8 {
        match (x, y) {
            (0..=3, 0) => 255,
            (4 | 6, 0) => 60,
            _ => 0,
        }
    };
    let edged = raster::flood(8, 1, (1, 0), &soft, true);
    assert_eq!(edged.data, [255, 255, 255, 255, 60, 0, 0, 0]);
}

#[test]
fn a_feather_spreads_an_edge_and_keeps_what_is_far_from_it() {
    let square = raster::rect(64, 64, [16.0, 16.0, 32.0, 32.0]);
    assert_eq!(raster::feather(&square, 0.0), square);
    let soft = raster::feather(&square, 4.0);
    assert_eq!(soft.at(32, 32), 255);
    assert_eq!(soft.at(2, 2), 0);
    assert!(EDGE.contains(&soft.at(16, 32)), "{}", soft.at(16, 32));
    assert_eq!(soft.at(16, 32), soft.at(47, 32));
    assert_close(area(&soft), area(&square), FEATHERED);
    let wide = raster::feather(&square, 20.0);
    assert!(CENTRE.contains(&wide.at(32, 32)), "{}", wide.at(32, 32));
    assert!(wide.at(20, 32).abs_diff(wide.at(32, 20)) <= 1);
    assert!(wide.at(20, 32) < wide.at(32, 32));
}

#[test]
fn a_mask_grows_and_shrinks_by_its_exact_distance_with_an_edge_of_one_pixel() {
    let mut dot = Plane::new(41, 41, 0_u8);
    *dot.at_mut(20, 20) = 255;
    let grown = raster::grow(&dot, 5.0);
    assert_eq!(grown.at(20, 20), 255);
    assert_eq!(grown.at(25, 20), 255);
    assert_eq!(grown.at(26, 20), 0);
    assert_eq!(grown.at(20, 14), 0);
    assert_eq!(grown.at(23, 24), 255);
    // √26 ≈ 5.099 away: 1 + 5 − 5.099 of 255.
    assert_eq!(grown.at(21, 25), 230);
    let square = raster::rect(41, 41, [10.0, 10.0, 21.0, 21.0]);
    assert_eq!(raster::grow(&square, 0.0), square);
    let shrunk = raster::grow(&square, -5.0);
    assert_eq!(raster::bounds(&shrunk), Some([15, 15, 11, 11]));
    assert_eq!(total(&shrunk), 11 * 11 * 255);
    let full = Plane::new(8, 8, 255_u8);
    assert_eq!(raster::grow(&full, -3.0), full);
    assert_eq!(
        raster::bounds(&raster::grow(&Plane::new(8, 8, 0_u8), 3.0)),
        None
    );
}

#[test]
fn masks_combine_by_the_larger_what_is_left_of_the_old_and_the_smaller() {
    let old = Plane {
        width: 4,
        height: 1,
        data: vec![0, 255, 255, 100],
    };
    let new = Plane {
        width: 4,
        height: 1,
        data: vec![255, 0, 255, 200],
    };
    assert_eq!(raster::combine(&old, &new, Combine::Replace), new);
    assert_eq!(
        raster::combine(&old, &new, Combine::Add).data,
        [255, 255, 255, 200]
    );
    // 100 · (255 − 200) / 255 ≈ 21.6.
    assert_eq!(
        raster::combine(&old, &new, Combine::Subtract).data,
        [0, 255, 0, 22]
    );
    assert_eq!(
        raster::combine(&old, &new, Combine::Intersect).data,
        [0, 0, 255, 100]
    );
    assert_eq!(raster::invert(&old).data, [255, 0, 0, 155]);
    assert_eq!(
        serde_json::to_string(&Combine::Intersect).unwrap(),
        "\"intersect\""
    );
}

#[test]
fn a_mask_is_resampled_by_its_centres() {
    let square = raster::rect(8, 8, [2.0, 2.0, 4.0, 4.0]);
    let half = raster::resample(&square, 4, 4);
    assert_eq!(
        half.data,
        [0, 0, 0, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0, 0, 0]
    );
    assert_eq!(raster::resample(&square, 8, 8), square);
    let double = raster::resample(&half, 8, 8);
    assert_eq!(double.at(4, 4), 255);
    assert_eq!(double.at(0, 0), 0);
}

#[test]
fn the_outline_of_a_square_has_its_four_corners_after_simplification() {
    let square = raster::rect(40, 40, [10.0, 10.0, 20.0, 20.0]);
    let outlines = outline::outline(&square, 1.0);
    assert_eq!(outlines.len(), 1);
    assert_eq!(outlines[0].len(), 4);
    let corners = [[10.0, 10.0], [30.0, 10.0], [30.0, 30.0], [10.0, 30.0]];
    for point in &outlines[0] {
        let near = corners.iter().any(|corner: &[f64; 2]| {
            (point[0] - corner[0]).abs() <= 0.5 && (point[1] - corner[1]).abs() <= 0.5
        });
        assert!(near, "{point:?}");
    }
    let mut holed = square.clone();
    for y in 18..22 {
        for x in 18..22 {
            *holed.at_mut(x, y) = 0;
        }
    }
    assert_eq!(outline::outline(&holed, 1.0).len(), 2);
    assert_eq!(
        outline::outline(&Plane::new(8, 8, 0_u8), 1.0),
        [] as [Vec<[f64; 2]>; 0]
    );
    let full = outline::outline(&Plane::new(8, 8, 255_u8), 1.0);
    assert_eq!(full.len(), 1);
    assert_eq!(full[0].len(), 4);
    let unsimplified = outline::outline(&square, 0.0);
    assert_eq!(unsimplified[0].len(), 80);
}

#[test]
fn the_index_of_analyses_is_kept_on_the_disk_and_read_again() {
    let project = tempfile::tempdir().unwrap();
    let store = Store::open(project.path()).unwrap();
    let digest = store.put_analysis(br#"{"faces":[]}"#).unwrap();
    assert_eq!(store.analysis_index().get("key"), None);
    store.analysis_index().put("key", &digest).unwrap();
    assert_eq!(store.analysis_index().get("key"), Some(digest));
    let again = Store::open(project.path()).unwrap();
    assert_eq!(again.analysis_index().get("key"), Some(digest));
    assert_eq!(again.analysis_index().digests(), [digest]);
    assert!(project
        .path()
        .join("pixels")
        .join("index")
        .join("analyses.json")
        .is_file());
    let staged = store.stage_tile(Tile::zeroed(Format::R8));
    assert!(matches!(
        store.analysis_index().put("other", &staged),
        Err(PixelsError::Format(_))
    ));
}

#[test]
fn a_plane_reads_its_samples_and_those_of_its_edges() {
    let plane = Plane {
        width: 3,
        height: 2,
        data: vec![1, 2, 3, 4, 5, 6],
    };
    assert_eq!(plane.at(2, 1), 6);
    assert_eq!(plane.get(-1, 0), None);
    assert_eq!(plane.get(1, 1), Some(5));
    assert_eq!(plane.get(3, 0), None);
    assert_eq!(plane.clamped(-5, 9), 4);
    assert_eq!(plane.clamped(7, -2), 3);
    let rect = Rect::new(-2, -2, 2, 2).intersection(Rect::of_size(3, 2));
    assert_eq!(rect, Rect::new(0, 0, 2, 2));
    assert_eq!(rect.size(), Some((2, 2)));
    assert_eq!(Rect::new(3, 0, 1, 1).size(), None);
    assert_eq!(
        [Rect::new(3, 0, 1, 1).is_empty(), rect.is_empty()],
        [true, false]
    );
    assert!(rect.contains(1, 1));
    assert!(!rect.contains(2, 1));
}

#[cfg(unix)]
#[test]
fn a_pixels_folder_that_is_a_link_is_refused() {
    let project = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), project.path().join(PIXELS_DIR)).unwrap();
    assert!(matches!(
        Store::open(project.path()),
        Err(PixelsError::Io(_))
    ));
}
