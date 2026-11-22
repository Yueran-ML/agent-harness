//! Opening a project reads its file once: a project of this schema is read straight from the
//! bytes of the file, with no `serde_json::Value` of all of it, to the project that its JSON
//! gave before; a project of an earlier schema is upgraded from its JSON, as before; and the
//! digest that the journal is of is taken from the same bytes.
//!
//! What opening may do, by count, is in [`MOST`] (the table of this file). The numbers are what
//! reading the code says, not yet measured.

use std::fs;

use columbina_model::count;
use columbina_model::samples::large::{large, Size, Spec};
use columbina_model::{Project, Proxy};
use columbina_store::{Store, PROJECT_FILE};
use serde_json::Value;

/// The most that opening a project of this schema may do, by count (guesses from reading the
/// code, until the first run): read it straight once, make no `Value` of all of it, copy it
/// never.
struct Most {
    /// Projects read straight from bytes.
    parsed: u64,
    /// Projects read from a `Value` of all of them.
    valued: u64,
    /// Copies of a whole project.
    copies: u64,
}

/// See [`Most`].
const MOST: Most = Most {
    parsed: 1, // a guess, from reading
    valued: 0, // a guess, from reading
    copies: 0, // a guess, from reading
};

/// The project files of the tests, by name: those of the schema of this engine and those of
/// earlier ones.
const FILES: [(&str, &str); 6] = [
    (
        "schema6-before-markers.json",
        include_str!("../../model/tests/data/schema6-before-markers.json"),
    ),
    (
        "schema1.json",
        include_str!("../../model/tests/data/schema1.json"),
    ),
    (
        "schema2.json",
        include_str!("../../model/tests/data/schema2.json"),
    ),
    (
        "schema3.json",
        include_str!("../../model/tests/data/schema3.json"),
    ),
    (
        "schema4.json",
        include_str!("../../model/tests/data/schema4.json"),
    ),
    (
        "schema5.json",
        include_str!("../../model/tests/data/schema5.json"),
    ),
];

/// The bytes of a project as the engine writes its file.
fn file_of(project: &Project) -> Vec<u8> {
    (serde_json::to_string_pretty(project).unwrap() + "\n").into_bytes()
}

/// The project that the JSON of `bytes` gives, as projects were read before.
fn as_before(bytes: &[u8]) -> Project {
    let value: Value = serde_json::from_slice(bytes).unwrap();
    Project::from_value_upgrading(value).unwrap().0
}

/// Open a directory that holds `bytes` as its project, and give the project and what opening
/// it counted.
fn opened(bytes: &[u8]) -> (Project, count::Counted) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(PROJECT_FILE), bytes).unwrap();
    let before = count::here();
    let (_, project) = Store::open(dir.path()).unwrap();
    (project, count::here().since(before))
}

#[test]
fn every_project_of_the_tests_opens_to_what_its_json_gave_before() {
    for (name, text) in FILES {
        let (project, _) = opened(text.as_bytes());
        assert_eq!(project, as_before(text.as_bytes()), "{name}");
    }
    for project in [Project::sample(), large(&Spec::of(Size::M), 6)] {
        let bytes = file_of(&project);
        let (read, _) = opened(&bytes);
        assert_eq!(read, as_before(&bytes));
        assert_eq!(read, project);
    }
}

#[test]
fn a_project_of_this_schema_is_opened_with_one_parse_and_no_value_of_all_of_it() {
    let bytes = file_of(&large(&Spec::of(Size::M), 6));
    let (_, counted) = opened(&bytes);
    assert!(counted.parsed <= MOST.parsed, "{counted:?}");
    assert_eq!(counted.valued, MOST.valued, "{counted:?}");
    assert_eq!(counted.copies, MOST.copies, "{counted:?}");
    assert_eq!(counted.parsed + counted.valued, 1, "it is read once");
}

#[test]
fn a_project_of_an_earlier_schema_is_upgraded_from_its_json_as_before() {
    for (name, text) in &FILES[1..] {
        let (project, counted) = opened(text.as_bytes());
        assert_eq!(project, as_before(text.as_bytes()), "{name}");
        assert_eq!((counted.parsed, counted.valued), (0, 1), "{name}");
    }
}

#[test]
fn what_the_engine_takes_away_as_it_opens_a_project_is_taken_away_either_way_it_is_read() {
    // A proxy at a path that is not absolute is refused where the project is checked: taken
    // away first, from the JSON or from the project read straight, the project is opened.
    let mut project = Project::sample();
    project.media[0].proxy = Some(Proxy {
        path: "proxies/m1.mov".to_owned(),
        width: 960,
        height: 540,
        codec: "prores".to_owned(),
        digest_of_source: project.media[0].identity.digest.clone(),
    });
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(PROJECT_FILE), file_of(&project)).unwrap();
    assert!(Store::open(dir.path()).is_err());
    let mut by_json = 0;
    let mut by_read = 0;
    let (_, read) = Store::open_with(
        dir.path(),
        |value| {
            by_json += 1;
            value["media"][0]["proxy"] = Value::Null;
        },
        |project| {
            by_read += 1;
            project.media[0].proxy = None;
        },
    )
    .unwrap();
    assert_eq!(read, Project::sample());
    assert_eq!((by_json, by_read), (0, 1));
}
