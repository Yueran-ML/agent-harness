//! Large projects on disk, counted: what the store writes to keep the editing of one, and how
//! opening one reads it (straight from its bytes, or through a `Value` of all of it, and the
//! copies it makes), as numbers that do not depend on how busy the machine is.
//!
//! The numbers of today are upper bounds, in the table [`Today`], each with the task of phase 6
//! that is to lower it and what it is to come to. The test of the middle size runs with the
//! others; that of a film (`L`) writes and reads more than a gigabyte today, and is run by
//! name, in a release build:
//!
//! ```text
//! cargo test --release -p columbina-store --test large -- --include-ignored --nocapture
//! ```

use columbina_model::count;
use columbina_model::samples::bounds::Bounds;
use columbina_model::samples::large::{written, Size, Spec};
use columbina_model::samples::session::{session, Step};
use columbina_model::{Change, History, Op};
use columbina_store::samples::write_large;
use columbina_store::Store;

/// The seed of the projects of the benchmarks.
const SEED: u64 = 6;

/// Today's numbers for one size: each the most that the test may measure.
struct Today {
    /// The bytes of the file of the project: what one save writes, whatever changed. P4 (the
    /// journal) leaves the file as it is, pretty JSON, and writes it seldom.
    bytes_of_a_save: u64,
    /// The bytes that the store writes to keep every transaction of the session, each as it
    /// is made: today the whole file for each of the 65, which is what the saver comes to
    /// where a transaction takes longer than its period. P4 (the journal): what the
    /// transactions did and a line for each, 4 MB at most for a film.
    bytes_to_keep_the_session: u64,
    /// The times that opening the project reads it straight from the bytes of its file. P8
    /// (reading without a `Value`): once, and never through a `Value` of all of it.
    parses_to_open: u64,
    /// The times that opening the project reads it from a `serde_json::Value` of all of it.
    /// P8: none, for a project of this schema.
    values_to_open: u64,
    /// The copies of the whole project that opening it makes. P8: none.
    copies_to_open: u64,
}

/// The middle size.
const M: Today = Today {
    bytes_of_a_save: 40_000_000, // from reading, to be set by the first run
    bytes_to_keep_the_session: 65 * 40_000_000, // from reading, to be set by the first run
    parses_to_open: 1,           // a guess, from reading
    values_to_open: 0,           // a guess, from reading
    copies_to_open: 0,           // a guess, from reading
};

/// A film.
const L: Today = Today {
    bytes_of_a_save: 1_600_000_000, // from reading, to be set by the first run
    bytes_to_keep_the_session: 65 * 1_600_000_000, // from reading, to be set by the first run
    parses_to_open: 1,              // a guess, from reading
    values_to_open: 0,              // a guess, from reading
    copies_to_open: 0,              // a guess, from reading
};

/// A change of the session, read as the engine reads it.
fn read(change: &serde_json::Value) -> Change {
    serde_json::from_value(change.clone()).unwrap()
}

/// The bytes of the file of a store.
fn bytes_of(store: &Store) -> u64 {
    std::fs::metadata(store.project_path()).unwrap().len()
}

/// Write a project of `size`, do the session on it, and hold what the store writes to `today`.
fn keep(size: Size, today: &Today) {
    let dir = tempfile::tempdir().unwrap();
    let (store, project) = write_large(dir.path(), &Spec::of(size), SEED).unwrap();
    let mut bounds = Bounds::of(format!("store: the session on {}", size.name()));
    assert_eq!(bytes_of(&store), written(&project).0);
    bounds.hold("bytes of the file", bytes_of(&store), today.bytes_of_a_save);
    let before = count::here();
    let (_, opened) = Store::open(dir.path()).unwrap();
    let counted = count::here().since(before);
    bounds.hold("parses to open", counted.parsed, today.parses_to_open);
    bounds.hold("values to open", counted.valued, today.values_to_open);
    bounds.hold("copies to open", counted.copies, today.copies_to_open);
    assert_eq!(opened, project, "the engine opens what was written");
    drop(opened);

    let steps = session(&project);
    let mut history = History::new(project);
    let mut same = |change: Change, _: &[Op]| change;
    // What is written if every transaction is kept as it is made: the whole file each time.
    let mut kept = 0;
    for step in &steps {
        let transactions: u64 = match step {
            Step::Change { change, .. } => {
                history
                    .change(vec![read(change)], "desktop", |change, _| change)
                    .unwrap();
                1
            }
            Step::Gesture { name, changes } => {
                for (at, change) in changes.iter().enumerate() {
                    let end = at + 1 == changes.len();
                    history
                        .change_in_gesture(vec![read(change)], "desktop", &mut same, name, end)
                        .unwrap();
                }
                u64::try_from(changes.len()).unwrap()
            }
            Step::Undo => {
                history.undo("desktop").unwrap().unwrap();
                1
            }
            Step::Redo => {
                history.redo("desktop").unwrap().unwrap();
                1
            }
            Step::Save => {
                store.save(history.project()).unwrap();
                bounds.hold("bytes of the save", bytes_of(&store), today.bytes_of_a_save);
                0
            }
        };
        if transactions > 0 {
            kept += transactions * written(history.project()).0;
        }
    }
    bounds.hold(
        "bytes to keep the session",
        kept,
        today.bytes_to_keep_the_session,
    );
    let (_, saved) = Store::open(dir.path()).unwrap();
    assert_eq!(&saved, history.project(), "what was saved is read back");
    bounds.finish();
}

#[test]
fn the_store_writes_no_more_than_today_to_keep_the_session_on_the_middle_size() {
    keep(Size::M, &M);
}

#[test]
#[ignore = "a film is more than a gigabyte on disk today: run by name, in a release build"]
fn the_store_writes_no_more_than_today_to_keep_the_session_on_a_film() {
    keep(Size::L, &L);
}
