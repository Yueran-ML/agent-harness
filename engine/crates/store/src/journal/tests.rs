//! The journal: that a project is opened as its file with its records done to it, whatever the
//! engine was doing when it ended, and that a change is kept for what it holds.
//!
//! The numbers of the last tests are upper bounds, in the tables [`M`] and [`L`]: guesses,
//! each to be set by its first run. The test of the middle size runs with the others; that of
//! a film writes its file of more than a gigabyte once, and is run by name, in a release
//! build:
//!
//! ```text
//! cargo test --release -p columbina-store --lib journal -- --include-ignored --nocapture
//! ```

use std::thread;
use std::time::{Duration, Instant};

use columbina_model::samples::bounds::Bounds;
use columbina_model::samples::large::{Size, Spec};
use columbina_model::samples::session::{session, Step};
use columbina_model::{Applied, Change, Clip, History, Time};
use serde_json::json;

use super::*;
use crate::samples::write_large;
use crate::{Limits, Saver, Store, PROJECT_TMP};

/// The most that the journal may come to hold of the session on one size.
struct Most {
    /// Bytes of the records of one step of the session: a trim, a ripple, a move, the whole
    /// drag of the wheel (60 revisions), a step back or forth. The largest is the ripple,
    /// which holds each clip that it cuts in two.
    a_step: u64,
    /// Bytes of the records of the whole session: beside it, the file of the project was
    /// written whole for each of the 65 revisions before the journal (`tests/large.rs`).
    the_session: u64,
}

/// The middle size. Guesses, from what the clients are told of the same steps
/// (`server/src/session/counts.rs`).
const M: Most = Most {
    a_step: 1_000_000,      // a guess, to be set by the first run
    the_session: 3_000_000, // a guess, to be set by the first run
};

/// A film. The session is what the plan of phase 6 holds the journal to (4 MB); a step is a
/// guess.
const L: Most = Most {
    a_step: 2_000_000,      // a guess, to be set by the first run
    the_session: 4_000_000, // the plan's number, never measured
};

/// The seed of the projects of the benchmarks.
const SEED: u64 = 6;

/// Limits by which a saver never writes the project whole of itself.
const NEVER: Limits = Limits {
    idle: Duration::from_secs(3600),
    bytes: u64::MAX,
    records: u64::MAX,
};

/// The files of a directory as the engine left them when it ended in the middle of a save.
struct Left<'a> {
    /// What the engine was doing.
    step: &'a str,
    /// `project.json`.
    project: &'a [u8],
    /// `project.json.tmp`, where there is one.
    project_tmp: Option<&'a [u8]>,
    /// `project.journal`.
    journal: &'a [u8],
    /// `project.journal.tmp`, where there is one.
    journal_tmp: Option<&'a [u8]>,
}

// The sample: timeline t1 at 25/1, with c1 on V1 and c2 on A1, each on frames [0, 100) and cut
// from m1, which lasts 250 frames; next_id is 3.

/// Put a clip with no id, cut from m1 from its start, on `track` of t1.
fn insert(track: &str, start: i64, length: i64) -> Op {
    let source_in = Time {
        ticks: 0,
        scale: 15360,
    };
    Op::InsertClip {
        timeline: "t1".into(),
        track: track.into(),
        clip: Clip::of_media("", "m1", source_in, start, length),
    }
}

/// How many steps [`step`] has.
const STEPS: usize = 6;

/// Do step `at` of an editing of the sample project: transactions of the agent and of the
/// desktop, a step back, a change of the engine that is no step, and the step forth again.
fn step(history: &mut History, at: usize) -> Applied {
    match at {
        // Makes c3.
        0 => history.apply(vec![insert("V1", 100, 50)], "agent").unwrap(),
        // Makes c4.
        1 => {
            let moved = Op::MoveClip {
                timeline: "t1".into(),
                id: "c1".into(),
                track: "V1".into(),
                start: 300,
            };
            let ops = vec![moved, insert("A1", 100, 10)];
            history.apply(ops, "desktop").unwrap()
        }
        2 => history.undo("desktop").unwrap().unwrap(),
        3 => {
            let read = Op::SetMediaStreams {
                id: "m1".into(),
                layout: Some("stereo".into()),
                streams: Some(vec![]),
            };
            history.apply_unrecorded(vec![read], "engine").unwrap()
        }
        4 => history.redo("agent").unwrap().unwrap(),
        // Makes c5.
        _ => history.apply(vec![insert("V1", 500, 20)], "agent").unwrap(),
    }
}

/// Do every step of the editing, and give what each did.
fn edit(history: &mut History) -> Vec<Applied> {
    (0..STEPS).map(|at| step(history, at)).collect()
}

/// What the records of `revisions` hold.
fn payloads(revisions: &[Applied]) -> Vec<Vec<u8>> {
    revisions
        .iter()
        .map(|applied| entry(applied.next_id, &applied.done).unwrap())
        .collect()
}

/// A project as its file holds it.
fn pretty(project: &Project) -> Vec<u8> {
    (serde_json::to_string_pretty(project).unwrap() + "\n").into_bytes()
}

/// A directory that holds the sample project, saved, and its store.
fn saved() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = Store::open(dir.path()).unwrap();
    store.save(&Project::sample()).unwrap();
    (dir, store)
}

/// The journal of `store`, to add records to.
fn journal_of(store: &Store) -> Appender {
    Appender::open(store.dir(), store.base().unwrap()).unwrap()
}

/// A saver of `store` that writes as soon as it is told, and whole by `limits`.
fn saver(store: &Store, limits: Limits) -> Saver {
    Saver::with_limits(store.clone(), Duration::from_millis(1), limits, |_| {}).unwrap()
}

/// Tell `saver` of the revision of `history` that did `applied`, and wait for it to be kept.
fn tell(saver: &Saver, history: &History, applied: &Applied) {
    saver.committed(history.snapshot(), applied.next_id, &applied.done);
    assert!(saver.settle(), "the revision was not kept");
}

#[test]
fn a_project_is_opened_as_its_file_with_the_records_of_its_journal_done_to_it() {
    let (dir, store) = saved();
    let file = fs::read(store.project_path()).unwrap();
    let mut history = History::new(Project::sample());
    let revisions = edit(&mut history);
    let mut journal = journal_of(&store);
    // Two of them written together, and the others each on its own.
    journal.append(&payloads(&revisions[..2])).unwrap();
    for revision in &revisions[2..] {
        journal
            .append(&payloads(std::slice::from_ref(revision)))
            .unwrap();
    }
    assert_eq!(journal.records(), wide(STEPS));
    let held = fs::metadata(store.journal_path()).unwrap().len();
    assert_eq!(journal.bytes(), held);

    let (opened, project) = Store::open(dir.path()).unwrap();

    // The same project, with the same ids, and the same `next_id`.
    assert_eq!(&project, history.project());
    // Neither file was written to open it, and records may be added where the journal ends.
    assert_eq!(fs::read(store.project_path()).unwrap(), file);
    assert_eq!(fs::metadata(store.journal_path()).unwrap().len(), held);
    assert_eq!(opened.base(), store.base());
    assert_eq!(journal_of(&opened).records(), wide(STEPS));
}

#[test]
fn a_record_at_the_end_that_is_not_whole_is_dropped_and_cut_off_and_is_no_error() {
    let (dir, store) = saved();
    let mut history = History::new(Project::sample());
    let first = history.apply(vec![insert("V1", 100, 50)], "agent").unwrap();
    let after_first = history.snapshot();
    let second = history.apply(vec![insert("V1", 200, 50)], "agent").unwrap();
    let mut journal = journal_of(&store);
    journal.append(&payloads(&[first])).unwrap();
    let whole = fs::read(store.journal_path()).unwrap();
    journal
        .append(&payloads(std::slice::from_ref(&second)))
        .unwrap();
    let both = fs::read(store.journal_path()).unwrap();

    // The second record as far as it was written when the power failed: a byte of it, its
    // length alone, all that comes before what it holds, and all but its last byte.
    for torn in [
        whole.len() + 1,
        whole.len() + 4,
        whole.len() + FRAME,
        both.len() - 1,
    ] {
        fs::write(store.journal_path(), &both[..torn]).unwrap();
        let (opened, project) = Store::open(dir.path()).unwrap();
        assert_eq!(project, *after_first, "cut at {torn}");
        assert_eq!(
            fs::read(store.journal_path()).unwrap(),
            whole,
            "cut at {torn}"
        );
        assert_eq!(opened.base(), store.base(), "cut at {torn}");
    }
    // All of it there, with a byte that is not what was written.
    let mut spoiled = both.clone();
    let last = spoiled.len() - 1;
    spoiled[last] ^= 1;
    fs::write(store.journal_path(), &spoiled).unwrap();
    let (opened, project) = Store::open(dir.path()).unwrap();
    assert_eq!(project, *after_first);
    assert_eq!(fs::read(store.journal_path()).unwrap(), whole);

    // The journal is added to where it was cut, and holds what it would have held.
    let mut journal = journal_of(&opened);
    assert_eq!(journal.records(), 1);
    journal.append(&payloads(&[second])).unwrap();
    assert_eq!(fs::read(store.journal_path()).unwrap(), both);
    let (_, project) = Store::open(dir.path()).unwrap();
    assert_eq!(&project, history.project());
}

#[test]
fn a_journal_whose_end_was_not_cut_is_cut_before_it_is_added_to() {
    let (dir, store) = saved();
    let mut history = History::new(Project::sample());
    let revisions = edit(&mut history);
    journal_of(&store)
        .append(&payloads(&revisions[..1]))
        .unwrap();
    let whole = fs::read(store.journal_path()).unwrap();
    let mut torn = whole.clone();
    torn.extend_from_slice(&[7; 9]);
    fs::write(store.journal_path(), &torn).unwrap();

    let mut journal = journal_of(&store);

    assert_eq!(fs::read(store.journal_path()).unwrap(), whole);
    journal.append(&payloads(&revisions[1..])).unwrap();
    let (_, project) = Store::open(dir.path()).unwrap();
    assert_eq!(&project, history.project());
}

#[test]
fn a_journal_of_another_snapshot_or_of_another_schema_is_not_read() {
    let (dir, store) = saved();
    let mut history = History::new(Project::sample());
    let revisions = edit(&mut history);
    journal_of(&store).append(&payloads(&revisions)).unwrap();
    let records = fs::read(store.journal_path()).unwrap();

    // Another project is put in the place of the file, as a copy from elsewhere is.
    let mut other = Project::sample();
    other.timelines[0].name = "Another".into();
    let file = pretty(&other);
    let base = digest(&file);
    fs::write(store.project_path(), &file).unwrap();
    let (opened, project) = Store::open(dir.path()).unwrap();
    assert_eq!(project, other);
    assert_eq!(
        opened.recovered_journals()[0].reason,
        BackupReason::Snapshot
    );
    assert!(!opened.recovered_journals()[0].missing);
    assert_eq!(
        fs::read(&opened.recovered_journals()[0].path).unwrap(),
        records
    );
    // The journal is left as it is, and begun again when records are added for this project.
    assert_eq!(fs::read(store.journal_path()).unwrap(), records);
    assert_eq!(opened.base(), Some(base));
    let journal = journal_of(&opened);
    assert_eq!((journal.records(), journal.bytes()), (0, wide(HEAD)));
    assert_eq!(fs::read(store.journal_path()).unwrap(), head(&base));

    // A journal of this project whose operations are of another schema.
    let mut foreign = head(&base).to_vec();
    foreign[8..12].copy_from_slice(&(SCHEMA + 1).to_le_bytes());
    let sum = check(&[&foreign[..44]]);
    foreign[44..].copy_from_slice(&sum);
    foreign.extend_from_slice(&frame(&base, 1, &payloads(&revisions[..1])[0]).unwrap());
    fs::write(store.journal_path(), &foreign).unwrap();
    let (opened, project) = Store::open(dir.path()).unwrap();
    assert_eq!(project, other);
    assert_eq!(fs::read(store.journal_path()).unwrap(), foreign);
    assert_eq!(opened.recovered_journals()[0].reason, BackupReason::Schema);
    assert!(opened.recovered_journals()[0].missing);
    let copy = opened.recovered_journals()[0].path.clone();
    assert_eq!(fs::read(&copy).unwrap(), foreign);
    let (again, _) = Store::open(dir.path()).unwrap();
    assert_eq!(again.recovered_journals()[0].path, copy);
    journal_of(&again);
    assert_eq!(fs::read(copy).unwrap(), foreign);
}

#[test]
fn opening_a_project_counts_the_bytes_that_it_reads_and_the_records_that_it_does_again() {
    let (dir, store) = saved();
    let mut history = History::new(Project::sample());
    let revisions = edit(&mut history);
    journal_of(&store).append(&payloads(&revisions)).unwrap();
    let file = fs::metadata(store.project_path()).unwrap().len();
    let journal = fs::metadata(store.journal_path()).unwrap().len();
    let before = reading_progress();
    let (_, project) = Store::open(dir.path()).unwrap();
    assert_eq!(&project, history.project());
    // At least: other tests of this process may read projects at the same time.
    assert!(
        reading_progress() - before >= file + journal + wide(revisions.len()),
        "{} of {file} + {journal} bytes and {} records",
        reading_progress() - before,
        revisions.len()
    );
}

#[test]
fn a_journal_of_whole_records_with_no_project_json_beside_it_is_kept_and_told_of() {
    let (dir, store) = saved();
    let mut history = History::new(Project::sample());
    let revisions = edit(&mut history);
    journal_of(&store).append(&payloads(&revisions)).unwrap();
    let records = fs::read(store.journal_path()).unwrap();
    // The file of the project is gone (a copy of the folder that left it out): its edits are
    // certainly not in the project that is opened, a new one.
    fs::remove_file(store.project_path()).unwrap();
    let (opened, project) = Store::open(dir.path()).unwrap();
    assert_eq!(project, Project::new());
    let backup = &opened.recovered_journals()[0];
    assert_eq!(backup.reason, BackupReason::Snapshot);
    assert!(backup.missing, "the user is told of the edits kept aside");
    assert_eq!(fs::read(&backup.path).unwrap(), records);

    // A journal of only part of a record and no file: nothing whole is missing.
    let (dir, store) = saved();
    journal_of(&store).append(&payloads(&revisions)).unwrap();
    let whole = fs::read(store.journal_path()).unwrap();
    fs::write(store.journal_path(), &whole[..HEAD + 10]).unwrap();
    fs::remove_file(store.project_path()).unwrap();
    let (opened, _) = Store::open(dir.path()).unwrap();
    assert!(!opened.recovered_journals()[0].missing);
}

#[test]
fn different_refusals_keep_different_copies_and_reopening_reuses_identical_bytes() {
    let (dir, store) = saved();
    let mut copies = Vec::new();
    for id in ["absent-one", "absent-two", "absent-one"] {
        let mut journal = head(&store.base().unwrap()).to_vec();
        let payload = entry(
            3,
            &[Op::RemoveClip {
                timeline: "t1".into(),
                id: id.into(),
            }],
        )
        .unwrap();
        journal.extend(frame(&store.base().unwrap(), 1, &payload).unwrap());
        fs::write(store.journal_path(), &journal).unwrap();
        let (opened, project) = Store::open(dir.path()).unwrap();
        assert_eq!(project, Project::sample());
        let backup = &opened.recovered_journals()[0];
        assert!(backup.missing);
        assert_eq!(backup.reason, BackupReason::Refused);
        assert_eq!(fs::read(&backup.path).unwrap(), journal);
        assert_eq!(
            fs::metadata(store.journal_path()).unwrap().len(),
            wide(HEAD)
        );
        copies.push(backup.path.clone());
    }
    assert_ne!(copies[0], copies[1]);
    assert_eq!(copies[0], copies[2]);
    assert!(copies.iter().all(|path| path.is_file()));
}

/// A journal of `store` whose one whole record the project refuses: opening it copies it to
/// `project.journal.refused[.N]` and cuts it.
fn refused_journal(store: &Store) -> Vec<u8> {
    let mut journal = head(&store.base().unwrap()).to_vec();
    let payload = entry(
        3,
        &[Op::RemoveClip {
            timeline: "t1".into(),
            id: "absent".into(),
        }],
    )
    .unwrap();
    journal.extend(frame(&store.base().unwrap(), 1, &payload).unwrap());
    fs::write(store.journal_path(), &journal).unwrap();
    journal
}

/// The read-only mark of the file at `path` set or cleared.
#[allow(
    clippy::permissions_set_readonly_false,
    reason = "a copy of a journal that another user left read-only, and its mark cleared again"
)]
fn read_only(path: &Path, on: bool) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(on);
    fs::set_permissions(path, permissions).unwrap();
}

/// A copy of the journal under the next name, flushed, and the journal cut only then: whatever
/// the file is that has the first name, the project opens.
fn opened_with_the_next_copy(dir: &Path, store: &Store, journal: &[u8], first: &Path) {
    let (opened, project) = Store::open(dir).unwrap();
    assert_eq!(project, Project::sample());
    let backup = &opened.recovered_journals()[0];
    assert_eq!(backup.path, dir.join(format!("{JOURNAL_REFUSED}.1")));
    assert_ne!(backup.path, first);
    assert!(backup.missing);
    assert_eq!(fs::read(&backup.path).unwrap(), journal);
    assert_eq!(
        fs::metadata(store.journal_path()).unwrap().len(),
        wide(HEAD)
    );
}

#[test]
fn a_copy_whose_name_is_taken_by_a_read_only_file_is_made_under_the_next_name() {
    // Another user's read-only copy of other bytes, as a backup put back leaves it.
    let (dir, store) = saved();
    let journal = refused_journal(&store);
    let taken = dir.path().join(JOURNAL_REFUSED);
    fs::write(&taken, b"a journal of another day").unwrap();
    read_only(&taken, true);
    opened_with_the_next_copy(dir.path(), &store, &journal, &taken);
    assert_eq!(fs::read(&taken).unwrap(), b"a journal of another day");
    read_only(&taken, false);

    // The same bytes, read-only: it cannot be opened to be flushed, so it is not taken for the
    // copy either, and a new one is written beside it.
    let (dir, store) = saved();
    let journal = refused_journal(&store);
    let taken = dir.path().join(JOURNAL_REFUSED);
    fs::write(&taken, &journal).unwrap();
    read_only(&taken, true);
    opened_with_the_next_copy(dir.path(), &store, &journal, &taken);
    assert_eq!(fs::read(&taken).unwrap(), journal);
    read_only(&taken, false);
}

#[cfg(windows)]
#[test]
fn a_copy_is_kept_and_logged_in_a_folder_whose_name_is_not_unicode() {
    use std::os::windows::ffi::OsStringExt;
    let parent = tempfile::tempdir().unwrap();
    // A name of Windows that holds half of a surrogate pair: no text, and no UTF-8.
    let dir = parent
        .path()
        .join(std::ffi::OsString::from_wide(&[0x66, 0xD800]));
    fs::create_dir(&dir).unwrap();
    let (store, _) = Store::open(&dir).unwrap();
    store.save(&Project::sample()).unwrap();
    let journal = refused_journal(&store);
    let (opened, _) = Store::open(&dir).unwrap();
    let backup = &opened.recovered_journals()[0];
    assert_eq!(backup.reason, BackupReason::Refused);
    assert_eq!(fs::read(&backup.path).unwrap(), journal);
}

#[cfg(windows)]
#[test]
fn a_copy_whose_name_is_held_by_another_program_is_made_under_the_next_name() {
    use std::os::windows::fs::OpenOptionsExt;
    let (dir, store) = saved();
    let journal = refused_journal(&store);
    let backup = dir.path().join(JOURNAL_REFUSED);
    fs::write(&backup, &journal).unwrap();
    let exclusive = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&backup)
        .unwrap();
    opened_with_the_next_copy(dir.path(), &store, &journal, &backup);
    drop(exclusive);
    assert_eq!(fs::read(backup).unwrap(), journal);
}

/// The SHA-256 of `bytes`, of all of them.
fn sha256(bytes: &[u8]) -> Digest {
    let mut sum = [0; 32];
    sum.copy_from_slice(&<Sha256 as sha2::Digest>::digest(bytes));
    sum
}

#[test]
fn the_digest_leaves_out_the_carriage_return_before_each_newline_and_no_other() {
    // A file as the engine writes it, and as git for Windows checks it out.
    let file = pretty(&Project::sample());
    let checked_out = String::from_utf8(file.clone())
        .unwrap()
        .replace('\n', "\r\n");
    assert_eq!(digest(&file), sha256(&file));
    assert_eq!(digest(checked_out.as_bytes()), digest(&file));
    // However many there are.
    let many = "a\r\n".repeat(100_000);
    let plain = "a\n".repeat(100_000);
    assert_eq!(digest(many.as_bytes()), sha256(plain.as_bytes()));
    // What a file holds, and what its digest is the SHA-256 of.
    for (held, taken) in [
        ("", ""),
        ("a\nb", "a\nb"),
        ("a\r\nb", "a\nb"),
        ("\r\n\r\n", "\n\n"),
        // One with no newline after it counts: alone, at the end, after a newline, and before
        // one that has a newline after it.
        ("a\rb", "a\rb"),
        ("\r", "\r"),
        ("a\r\nb\r", "a\nb\r"),
        ("a\n\rb", "a\n\rb"),
        ("a\r\r\nb", "a\r\nb"),
    ] {
        assert_eq!(
            digest(held.as_bytes()),
            sha256(taken.as_bytes()),
            "{held:?}"
        );
    }
}

#[test]
fn a_journal_is_read_beside_its_snapshot_whose_line_ends_git_changed() {
    let (dir, store) = saved();
    let file = fs::read_to_string(store.project_path()).unwrap();
    let mut history = History::new(Project::sample());
    let revisions = edit(&mut history);
    journal_of(&store).append(&payloads(&revisions)).unwrap();

    // Checked out with `\r\n`: no record is lost, and more are added after them.
    fs::write(store.project_path(), file.replace('\n', "\r\n")).unwrap();
    let (opened, project) = Store::open(dir.path()).unwrap();
    assert_eq!(&project, history.project());
    assert_eq!(opened.base(), store.base());
    let next = history.apply(vec![insert("V1", 700, 10)], "agent").unwrap();
    let mut journal = journal_of(&opened);
    assert_eq!(journal.records(), wide(STEPS));
    journal.append(&payloads(&[next])).unwrap();

    // And with `\n` again: nor is the one that was added beside `\r\n`.
    fs::write(store.project_path(), file).unwrap();
    let (opened, project) = Store::open(dir.path()).unwrap();
    assert_eq!(&project, history.project());
    assert_eq!(journal_of(&opened).records(), wide(STEPS) + 1);
}

#[test]
fn the_engine_may_end_at_any_step_of_a_save_and_the_project_that_was_kept_last_is_opened() {
    let (dir, store) = saved();
    let mut history = History::new(Project::sample());
    let revisions = edit(&mut history);
    journal_of(&store).append(&payloads(&revisions)).unwrap();
    let kept = history.snapshot();
    // The file before the save and its journal, and the file after it and its journal.
    let before = fs::read(store.project_path()).unwrap();
    let records = fs::read(store.journal_path()).unwrap();
    let after = pretty(&kept);
    let begun = head(&digest(&after)).to_vec();
    let lefts = [
        Left {
            step: "as project.json.tmp is written",
            project: &before,
            project_tmp: Some(&after[..after.len() / 2]),
            journal: &records,
            journal_tmp: None,
        },
        Left {
            step: "before project.json.tmp is put in place",
            project: &before,
            project_tmp: Some(&after),
            journal: &records,
            journal_tmp: None,
        },
        Left {
            step: "once project.json.tmp is in place",
            project: &after,
            project_tmp: None,
            journal: &records,
            journal_tmp: None,
        },
        Left {
            step: "as project.journal.tmp is written",
            project: &after,
            project_tmp: None,
            journal: &records,
            journal_tmp: Some(&begun[..20]),
        },
        Left {
            step: "before project.journal.tmp is put in place",
            project: &after,
            project_tmp: None,
            journal: &records,
            journal_tmp: Some(&begun),
        },
        Left {
            step: "once project.journal.tmp is in place",
            project: &after,
            project_tmp: None,
            journal: &begun,
            journal_tmp: None,
        },
    ];
    for left in &lefts {
        let step = left.step;
        fs::write(store.project_path(), left.project).unwrap();
        fs::write(store.journal_path(), left.journal).unwrap();
        for (name, bytes) in [
            (PROJECT_TMP, left.project_tmp),
            (JOURNAL_TMP, left.journal_tmp),
        ] {
            if let Some(bytes) = bytes {
                fs::write(dir.path().join(name), bytes).unwrap();
            }
        }

        let (opened, project) = Store::open(dir.path()).unwrap();

        // The project that was kept last: no record is lost, and none is done twice.
        assert_eq!(project, *kept, "{step}");
        assert!(
            opened
                .recovered_journals()
                .iter()
                .all(|backup| !backup.missing),
            "{step}"
        );
        assert_eq!(
            fs::read(store.journal_path()).unwrap(),
            left.journal,
            "{step}"
        );
        for name in [PROJECT_TMP, JOURNAL_TMP, JOURNAL_REFUSED] {
            assert!(!dir.path().join(name).exists(), "{step}: {name}");
        }
        // And the next change is kept by a record, whichever journal was left.
        let mut more = History::new(project);
        let next = more.apply(vec![insert("V1", 700, 10)], "agent").unwrap();
        journal_of(&opened).append(&payloads(&[next])).unwrap();
        let (_, again) = Store::open(dir.path()).unwrap();
        assert_eq!(&again, more.project(), "{step}");
    }
}

#[test]
fn a_whole_record_that_the_project_refuses_ends_what_is_done_and_the_journal_is_kept_beside() {
    let (dir, store) = saved();
    let mut history = History::new(Project::sample());
    let first = history.apply(vec![insert("V1", 100, 50)], "agent").unwrap();
    let after_first = history.snapshot();
    let second = history.apply(vec![insert("V1", 200, 50)], "agent").unwrap();
    // Between the two, a record of a clip that is not there.
    let gone = Op::RemoveClip {
        timeline: "t1".into(),
        id: "c9".into(),
    };
    let mut all = payloads(&[first]);
    all.push(entry(second.next_id, &[gone]).unwrap());
    all.extend(payloads(&[second]));
    journal_of(&store).append(&all).unwrap();
    let written = fs::read(store.journal_path()).unwrap();

    let (opened, project) = Store::open(dir.path()).unwrap();

    assert_eq!(project, *after_first);
    assert_eq!(fs::read(dir.path().join(JOURNAL_REFUSED)).unwrap(), written);
    // What is left of the journal is what was done, and records are added after it.
    assert_eq!(journal_of(&opened).records(), 1);
    let (_, again) = Store::open(dir.path()).unwrap();
    assert_eq!(again, *after_first);
}

#[test]
fn a_record_is_done_whole_or_not_at_all() {
    let mut history = History::new(Project::sample());
    let ops = vec![insert("V1", 100, 50), insert("A1", 100, 10)];
    let applied = history.apply(ops, "agent").unwrap();
    let gone = Op::RemoveClip {
        timeline: "t1".into(),
        id: "c9".into(),
    };
    let refused = Entry {
        next_id: applied.next_id,
        done: vec![applied.done[0].clone(), applied.done[1].clone(), gone],
    };
    let mut project = Project::sample();

    assert!(refused.replay(&mut project).is_err());
    assert_eq!(project, Project::sample());

    let whole: Entry =
        serde_json::from_slice(&entry(applied.next_id, &applied.done).unwrap()).unwrap();
    whole.replay(&mut project).unwrap();
    assert_eq!(&project, history.project());
}

#[test]
fn a_refused_record_is_taken_back_whatever_next_id_it_and_those_before_it_give() {
    let remove = |id: &str| Op::RemoveClip {
        timeline: "t1".into(),
        id: id.into(),
    };
    // Each gives one below the ids of the project, as no record of the engine does.
    let done = Entry {
        next_id: 1,
        done: vec![],
    };
    let refused = Entry {
        next_id: 1,
        done: vec![remove("c1"), remove("c9")],
    };
    let mut project = Project::sample();

    // The `next_id` of the project does not go back, and so c1 is put back.
    done.replay(&mut project).unwrap();
    assert_eq!(project, Project::sample());
    assert!(refused.replay(&mut project).is_err());
    assert_eq!(project, Project::sample());
}

/// An operation, as a client writes it.
fn op(written: serde_json::Value) -> Op {
    serde_json::from_value(written).unwrap()
}

/// The operations that set the proxy and the scaled file of m1, each in `folder`.
fn set_files(folder: &str) -> Vec<Op> {
    let proxy = json!({
        "path": format!("{folder}/m1.mov"), "width": 960, "height": 540, "codec": "prores",
        "digest_of_source": "0".repeat(64),
    });
    let scaled = json!({
        "path": format!("{folder}/m1-ss2.mov"), "width": 3840, "height": 2160, "codec": "prores",
        "digest_of_source": "0".repeat(64), "settings": "0".repeat(32),
    });
    vec![
        op(json!({ "op": "set_proxy", "media": "m1", "proxy": proxy })),
        op(json!({ "op": "set_media_ai", "id": "m1", "scaled": scaled })),
    ]
}

/// Take away from `project` each proxy and each scaled file that is not in `/own/`, as the
/// engine, as it opens a project, takes away each that is not where it keeps them.
fn own_only(project: &mut Project) {
    for media in &mut project.media {
        let proxy = media.proxy.as_ref();
        if proxy.is_some_and(|proxy| !proxy.path.starts_with("/own/")) {
            media.proxy = None;
        }
        let scaled = media.ai.scaled.as_ref();
        if scaled.is_some_and(|scaled| !scaled.path.starts_with("/own/")) {
            media.ai.scaled = None;
        }
    }
}

/// Open the project of `dir`, whose file names no such file, with [`own_only`]; and give how
/// often a change was made to its JSON, and how often to the project.
fn open_own(dir: &Path) -> (Store, Project, (usize, usize)) {
    let (mut by_json, mut by_read) = (0, 0);
    let (store, project) = Store::open_with(
        dir,
        |_| by_json += 1,
        |project| {
            by_read += 1;
            own_only(project);
        },
    )
    .unwrap();
    (store, project, (by_json, by_read))
}

#[test]
fn what_is_taken_away_as_a_project_is_opened_is_taken_away_again_after_its_records() {
    let (dir, store) = saved();
    let mut history = History::new(Project::sample());
    let set = history
        .apply_unrecorded(set_files("/elsewhere"), "engine")
        .unwrap();
    let inserted = history.apply(vec![insert("V1", 100, 50)], "agent").unwrap();
    let records = payloads(&[set, inserted]);
    let mut taken = Project::clone(history.project());
    own_only(&mut taken);
    assert_ne!(&taken, history.project());

    // Read straight, and from its JSON, whose keys are in order, so that `schema` is not first:
    // the change is made once as the file is read, and once more after the records.
    let value = serde_json::to_value(Project::sample()).unwrap();
    let in_order = serde_json::to_vec_pretty(&value).unwrap();
    for (file, expected) in [(pretty(&Project::sample()), (0, 2)), (in_order, (1, 1))] {
        fs::write(store.project_path(), &file).unwrap();
        let mut journal = Appender::open(dir.path(), digest(&file)).unwrap();
        journal.append(&records).unwrap();

        let (_, project, calls) = open_own(dir.path());

        assert_eq!(project, taken);
        assert_eq!(calls, expected);
    }
}

#[test]
fn what_is_taken_away_is_taken_away_again_after_a_refused_record_too() {
    let (dir, store) = saved();
    // There is no m9, so what the record did before that is taken back. A part of it would be
    // left only by a fault of the model: the change is made once more whatever is left.
    let mut done = set_files("/elsewhere");
    done.push(op(json!({ "op": "remove_media", "id": "m9" })));
    let record = entry(Project::sample().next_id, &done).unwrap();
    journal_of(&store).append(&[record]).unwrap();

    let (_, project, calls) = open_own(dir.path());

    assert_eq!(project, Project::sample());
    assert_eq!(calls, (0, 2));
    assert!(dir.path().join(JOURNAL_REFUSED).exists());
}

#[test]
fn a_project_without_a_whole_record_of_its_own_is_changed_only_as_its_file_is_read() {
    let (dir, store) = saved();
    let begun = fs::read(store.journal_path()).unwrap();
    let mut history = History::new(Project::sample());
    let payload = payloads(&[step(&mut history, 0)]).remove(0);
    // A record that was not written whole, and one of another snapshot.
    let base = store.base().unwrap();
    let mut torn = [begun.clone(), frame(&base, 1, &payload).unwrap()].concat();
    torn.pop();
    let another = digest(b"another");
    let foreign = [
        head(&another).to_vec(),
        frame(&another, 1, &payload).unwrap(),
    ]
    .concat();

    for journal in [begun, torn, foreign] {
        fs::write(store.journal_path(), journal).unwrap();
        let (_, project, calls) = open_own(dir.path());
        assert_eq!(project, Project::sample());
        assert_eq!(calls, (0, 1));
    }
    // And where there is no journal.
    fs::remove_file(store.journal_path()).unwrap();
    let (_, project, calls) = open_own(dir.path());
    assert_eq!(project, Project::sample());
    assert_eq!(calls, (0, 1));
}

#[test]
fn records_made_without_what_was_taken_away_are_done_again_to_the_project_that_has_it() {
    let (dir, store) = saved();
    let mut history = History::new(Project::sample());
    let set = history
        .apply_unrecorded(set_files("/elsewhere"), "engine")
        .unwrap();
    journal_of(&store).append(&payloads(&[set])).unwrap();
    let (opened, project, _) = open_own(dir.path());
    assert_eq!(project, Project::sample());

    // Operations that check the media again, on the project without the two: the first every
    // media, as a whole, and the second what m1 holds of the AI features. Then m1 is taken
    // away, and put back by a step back, without them.
    let scale = json!({ "factor": 2, "sharpness": 0.5, "noise": 0.5 });
    let mut history = History::new(project);
    let mut revisions = Vec::new();
    for ops in [
        vec![op(json!({ "op": "set_media", "id": "m1", "width": 1280 }))],
        vec![op(
            json!({ "op": "set_media_ai", "id": "m1", "super_scale": scale }),
        )],
        vec![
            op(json!({ "op": "remove_clip", "timeline": "t1", "id": "c1" })),
            op(json!({ "op": "remove_clip", "timeline": "t1", "id": "c2" })),
            op(json!({ "op": "remove_media", "id": "m1" })),
        ],
    ] {
        let applied = history.apply(ops, "agent").unwrap();
        revisions.push((applied, history.snapshot()));
    }
    let undone = history.undo("agent").unwrap().unwrap();
    revisions.push((undone, history.snapshot()));

    // Each is done again to the project that the first record gave the two, and none is refused.
    let mut journal = journal_of(&opened);
    for (applied, after) in revisions {
        journal.append(&payloads(&[applied])).unwrap();
        let (again, project, _) = open_own(dir.path());
        assert_eq!(project, *after);
        assert_eq!(journal_of(&again).records(), journal.records());
    }
    assert!(!dir.path().join(JOURNAL_REFUSED).exists());
}

#[test]
fn a_revision_is_kept_by_its_record_and_the_project_is_written_whole_as_the_saver_ends() {
    let (dir, store) = saved();
    let file = fs::read(store.project_path()).unwrap();
    let saver = saver(&store, NEVER);
    let mut history = History::new(Project::sample());

    for at in 0..STEPS {
        let applied = step(&mut history, at);
        tell(&saver, &history, &applied);
    }

    // The file of the project was not written, and the journal holds what the saver added.
    assert_eq!(saver.saves(), 0);
    assert_eq!(fs::read(store.project_path()).unwrap(), file);
    let held = fs::metadata(store.journal_path()).unwrap().len();
    assert_eq!(held, wide(HEAD) + saver.appended());
    assert!((1..=wide(STEPS)).contains(&saver.appends()));
    let (_, kept) = Store::open(dir.path()).unwrap();
    assert_eq!(&kept, history.project());

    // As it ends, the project is written whole, as it always was, and the journal begins again.
    drop(saver);
    let whole = pretty(history.project());
    assert_eq!(fs::read(store.project_path()).unwrap(), whole);
    assert_eq!(
        fs::read(store.journal_path()).unwrap(),
        head(&digest(&whole))
    );
    let (_, kept) = Store::open(dir.path()).unwrap();
    assert_eq!(&kept, history.project());
}

#[test]
fn a_flush_writes_whole_the_project_that_only_the_journal_holds() {
    let (_dir, store) = saved();
    let saver = saver(&store, NEVER);
    let mut history = History::new(Project::sample());
    let applied = step(&mut history, 0);
    tell(&saver, &history, &applied);
    assert_eq!(saver.saves(), 0);

    saver.flush().unwrap();

    assert_eq!(saver.saves(), 1);
    assert_eq!(
        fs::read(store.project_path()).unwrap(),
        pretty(history.project())
    );
    // And nothing more where nothing has changed since.
    saver.flush().unwrap();
    assert_eq!(saver.saves(), 1);
}

#[test]
fn the_project_is_written_whole_once_the_journal_holds_more_than_it_may() {
    let (_dir, store) = saved();
    let limits = Limits {
        records: 2,
        ..NEVER
    };
    let saver = saver(&store, limits);
    let mut history = History::new(Project::sample());

    for at in 0..2 {
        let applied = step(&mut history, at);
        tell(&saver, &history, &applied);
    }
    assert_eq!(saver.saves(), 0);
    // The third record is one more than the journal may hold.
    let applied = step(&mut history, 2);
    tell(&saver, &history, &applied);
    assert_eq!(saver.saves(), 1);
    let whole = pretty(history.project());
    assert_eq!(fs::read(store.project_path()).unwrap(), whole);
    assert_eq!(
        fs::read(store.journal_path()).unwrap(),
        head(&digest(&whole))
    );
    // The next is a record of the journal that was begun.
    let applied = step(&mut history, 3);
    tell(&saver, &history, &applied);
    assert_eq!(saver.saves(), 1);
    assert_eq!(journal_of(&store).records(), 1);

    // By its bytes as by its records.
    drop(saver);
    let limits = Limits {
        bytes: wide(HEAD),
        ..NEVER
    };
    let saver = self::saver(&store, limits);
    let applied = step(&mut history, 4);
    tell(&saver, &history, &applied);
    assert_eq!(saver.saves(), 1);
}

#[test]
fn the_project_is_written_whole_once_nothing_has_changed_for_a_while() {
    let (_dir, store) = saved();
    let limits = Limits {
        idle: Duration::from_millis(50),
        ..NEVER
    };
    let saver = saver(&store, limits);
    let mut history = History::new(Project::sample());
    let applied = step(&mut history, 0);
    tell(&saver, &history, &applied);

    let deadline = Instant::now() + Duration::from_secs(10);
    while saver.saves() == 0 {
        assert!(Instant::now() < deadline, "the project was not written");
        thread::sleep(Duration::from_millis(5));
    }

    assert_eq!(
        fs::read(store.project_path()).unwrap(),
        pretty(history.project())
    );
    // And not again while nothing changes.
    thread::sleep(Duration::from_millis(200));
    assert_eq!(saver.saves(), 1);
}

#[test]
fn a_project_with_no_journal_beside_it_is_written_whole_at_its_first_change_and_by_records_after() {
    // A project as an engine before the journal left it.
    let (dir, store) = saved();
    fs::remove_file(store.journal_path()).unwrap();
    let (store, project) = Store::open(dir.path()).unwrap();
    assert_eq!(store.base(), None);
    let saver = saver(&store, NEVER);
    let mut history = History::new(project);

    let applied = step(&mut history, 0);
    tell(&saver, &history, &applied);
    assert_eq!((saver.saves(), saver.appends()), (1, 0));
    let whole = pretty(history.project());
    assert_eq!(fs::read(store.project_path()).unwrap(), whole);

    let applied = step(&mut history, 1);
    tell(&saver, &history, &applied);
    assert_eq!((saver.saves(), saver.appends()), (1, 1));
    assert_eq!(fs::read(store.project_path()).unwrap(), whole);
    let (_, kept) = Store::open(dir.path()).unwrap();
    assert_eq!(&kept, history.project());
}

#[test]
fn a_change_that_no_record_tells_is_written_whole_and_so_is_what_follows_it_until_then() {
    let (_dir, store) = saved();
    // A saver that waits an hour after its first save, so that what is told after it waits.
    let saver =
        Saver::with_limits(store.clone(), Duration::from_secs(3600), NEVER, |_| {}).unwrap();
    let mut history = History::new(Project::sample());
    let applied = step(&mut history, 0);
    tell(&saver, &history, &applied);
    assert_eq!((saver.saves(), saver.appends()), (0, 1));

    // A change by nothing that tells what it did, and a revision after it, before either is
    // kept: the record of the revision would be done to a project that the disk does not hold.
    let mut renamed = Project::clone(history.project());
    renamed.timelines[0].name = "Renamed".into();
    saver.changed(renamed.clone());
    let mut history = History::new(renamed);
    let applied = step(&mut history, 1);
    saver.committed(history.snapshot(), applied.next_id, &applied.done);
    saver.flush().unwrap();

    assert_eq!((saver.saves(), saver.appends()), (1, 1));
    assert_eq!(
        fs::read(store.project_path()).unwrap(),
        pretty(history.project())
    );
    assert_eq!(journal_of(&store).records(), 0);
}

/// A change of the session, read as the engine reads it.
fn read(change: &serde_json::Value) -> Change {
    serde_json::from_value(change.clone()).unwrap()
}

/// Write a project of `size`, do the session on it through a saver, and hold what the journal
/// comes to hold to `most`.
fn keep(size: Size, most: &Most) {
    let dir = tempfile::tempdir().unwrap();
    let (store, project) = write_large(dir.path(), &Spec::of(size), SEED).unwrap();
    let file = fs::metadata(store.project_path()).unwrap().len();
    let steps = session(&project);
    let mut history = History::new(project);
    let saver = saver(&store, NEVER);
    let mut bounds = Bounds::of(format!(
        "store: the journal of the session on {}",
        size.name()
    ));
    let mut same = |change: Change, _: &[Op]| change;

    for (at, step) in steps.iter().enumerate() {
        let before = saver.appended();
        match step {
            Step::Change { change, .. } => {
                let changed = history
                    .change(vec![read(change)], "desktop", |change, _| change)
                    .unwrap();
                tell(&saver, &history, &changed.applied);
            }
            Step::Gesture { name, changes } => {
                for (index, change) in changes.iter().enumerate() {
                    let end = index + 1 == changes.len();
                    let changed = history
                        .change_in_gesture(vec![read(change)], "desktop", &mut same, name, end)
                        .unwrap();
                    tell(&saver, &history, &changed.applied);
                }
            }
            Step::Undo => {
                let applied = history.undo("desktop").unwrap().unwrap();
                tell(&saver, &history, &applied);
            }
            Step::Redo => {
                let applied = history.redo("desktop").unwrap().unwrap();
                tell(&saver, &history, &applied);
            }
            // The save of the session writes the file: what is counted here is the journal.
            Step::Save => continue,
        }
        bounds.hold(
            format!("bytes of the records of step {at}, {}", step.name()),
            saver.appended() - before,
            most.a_step,
        );
    }

    assert_eq!(saver.saves(), 0, "the file of the project was written");
    assert_eq!(fs::metadata(store.project_path()).unwrap().len(), file);
    bounds.hold(
        "bytes of the records of the session",
        saver.appended(),
        most.the_session,
    );
    // The records lead from the file to the project as it was edited.
    let (_, kept) = Store::open(dir.path()).unwrap();
    assert_eq!(&kept, history.project(), "the records were done again");
    drop(saver);
    let (_, again) = Store::open(dir.path()).unwrap();
    assert_eq!(&again, history.project(), "what was saved is read back");
    bounds.finish();
}

/// Run by name in the consolidated resource-gated measurements, like the existing L fixture.
#[test]
#[ignore = "large project recovery measurement; run explicitly with --ignored --nocapture"]
fn a_limit_sized_ripple_journal_on_l_is_replayed_and_measured() {
    let dir = tempfile::tempdir().unwrap();
    let (store, project) = write_large(dir.path(), &Spec::of(Size::L), SEED).unwrap();
    let ripple = session(&project)
        .into_iter()
        .find_map(|step| match step {
            Step::Change {
                name: "ripple",
                change,
            } => Some(change),
            _ => None,
        })
        .unwrap();
    let mut history = History::new(project);
    let first = history
        .change(vec![read(&ripple)], "desktop", |change, _| change)
        .unwrap();
    let undo = history.undo("desktop").unwrap().unwrap();
    let pair = payloads(&[first.applied, undo]);
    let mut journal = journal_of(&store);
    while journal.bytes() < crate::JOURNAL_MOST_BYTES
        && journal.records() < crate::JOURNAL_MOST_RECORDS
    {
        journal.append(&pair).unwrap();
    }
    let began = Instant::now();
    let (opened, project) = Store::open(dir.path()).unwrap();
    let replay = began.elapsed();
    assert_eq!(&project, history.project());
    assert_eq!(opened.recovered_journals(), []);
    let began = Instant::now();
    opened.save(&project).unwrap();
    let save = began.elapsed();
    let began = Instant::now();
    let (_, again) = Store::open(dir.path()).unwrap();
    assert_eq!(again, project);
    eprintln!(
        "recovery L: records={} journal_bytes={} replay_ms={} snapshot_ms={} reopened_ms={}",
        journal.records(),
        journal.bytes(),
        replay.as_millis(),
        save.as_millis(),
        began.elapsed().as_millis()
    );
}

#[test]
fn the_session_on_the_middle_size_is_kept_by_records_of_what_it_changed() {
    keep(Size::M, &M);
}

#[test]
#[ignore = "a film is more than a gigabyte on disk: run by name, in a release build"]
fn the_session_on_a_film_is_kept_by_records_of_what_it_changed() {
    keep(Size::L, &L);
}
