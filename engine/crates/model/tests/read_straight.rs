//! That a project of this schema read straight from the bytes of its file
//! ([`Project::from_slice_with`]) is the project that its JSON gives
//! ([`Project::from_value_upgrading`]), as every project was read before: for the samples, the
//! large projects of the benchmarks, and every project file of the tests; that bytes it does not
//! read are left to the JSON; and that a project of an earlier schema is still read through it.

use columbina_model::count;
use columbina_model::project::named_schema;
use columbina_model::samples::large::{large, Size, Spec};
use columbina_model::samples::schema3_project;
use columbina_model::{Project, Proxy, SCHEMA};
use serde_json::Value;

/// The project that the JSON of `bytes` gives, as it was read before, with `prepare` done to
/// that JSON first; or what is wrong with it, as it says.
fn through_json(bytes: &[u8], prepare: impl FnOnce(&mut Value)) -> Result<Project, String> {
    let mut value: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    prepare(&mut value);
    Project::from_value_upgrading(value)
        .map(|(project, _)| project)
        .map_err(|error| error.to_string())
}

/// The project read straight from `bytes`, where it is read so.
fn straight(bytes: &[u8], prepare: impl FnOnce(&mut Project)) -> Option<Result<Project, String>> {
    Project::from_slice_with(bytes, prepare)
        .map_err(|error| error.to_string())
        .transpose()
}

/// That `bytes` are read straight, to what their JSON gives.
fn same_both_ways(bytes: &[u8], what: &str) {
    let read = straight(bytes, |_| {}).unwrap_or_else(|| panic!("{what} is read straight"));
    assert_eq!(read, through_json(bytes, |_| {}), "{what}");
}

/// The bytes of a project as the engine writes its file: pretty JSON and a newline.
fn file_of(project: &Project) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(project).unwrap();
    bytes.push(b'\n');
    bytes
}

#[test]
fn the_sample_is_read_straight_to_what_its_json_gives() {
    same_both_ways(&file_of(&Project::sample()), "the sample");
    let mut compact = serde_json::to_vec(&Project::sample()).unwrap();
    compact.push(b'\n');
    same_both_ways(&compact, "the sample written compact");
}

#[test]
fn the_large_project_of_the_middle_size_is_read_straight_to_what_its_json_gives() {
    let project = large(&Spec::of(Size::M), 6);
    let bytes = file_of(&project);
    same_both_ways(&bytes, "the middle size");
    assert_eq!(
        straight(&bytes, |_| {}).unwrap().unwrap(),
        project,
        "and it is the project that was written"
    );
}

#[test]
fn the_project_of_the_tests_written_in_this_schema_is_read_straight_to_what_its_json_gives() {
    let bytes = include_bytes!("data/schema6-before-markers.json");
    assert_eq!(named_schema(bytes), Some(u64::from(SCHEMA)));
    same_both_ways(bytes, "schema6-before-markers.json");
}

#[test]
fn a_project_of_an_earlier_schema_is_not_read_straight_and_is_upgraded_through_its_json() {
    let files: [(&str, &[u8]); 5] = [
        ("schema1.json", include_bytes!("data/schema1.json")),
        ("schema2.json", include_bytes!("data/schema2.json")),
        ("schema3.json", include_bytes!("data/schema3.json")),
        ("schema4.json", include_bytes!("data/schema4.json")),
        ("schema5.json", include_bytes!("data/schema5.json")),
    ];
    for (name, bytes) in files {
        let mut called = false;
        assert_eq!(
            straight(bytes, |_| {
                called = true;
            }),
            None,
            "{name}"
        );
        assert!(!called, "{name}: nothing is done to what is not read");
        let read = through_json(bytes, |_| {}).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(read.schema, SCHEMA, "{name}");
    }
    let seeded = serde_json::to_vec_pretty(&schema3_project(6)).unwrap();
    assert_eq!(straight(&seeded, |_| {}), None);
    assert!(through_json(&seeded, |_| {}).is_ok());
}

#[test]
fn a_project_read_straight_is_parsed_once_and_never_made_a_value() {
    let bytes = file_of(&large(&Spec::of(Size::M), 6));
    let before = count::here();
    straight(&bytes, |_| {}).unwrap().unwrap();
    let counted = count::here().since(before);
    assert_eq!((counted.parsed, counted.valued, counted.copies), (1, 0, 0));
    let before = count::here();
    through_json(&bytes, |_| {}).unwrap();
    let counted = count::here().since(before);
    assert_eq!((counted.parsed, counted.valued), (0, 1));
}

#[test]
fn only_bytes_that_begin_by_naming_the_schema_as_json_writes_it_name_one() {
    let named = [
        ("{\"schema\":6,", Some(6)),
        ("{\"schema\": 6 }", Some(6)),
        ("\r\n\t {\r\n  \"schema\" :\t6\n,", Some(6)),
        ("{\"schema\": 0,", Some(0)),
        ("{\"schema\": 123,", Some(123)),
        ("{\"schema\": 6.0,", None),
        ("{\"schema\": 6e0,", None),
        ("{\"schema\": 06,", None),
        ("{\"schema\": -6,", None),
        ("{\"schema\": \"6\",", None),
        ("{\"schema\": 6", None),
        ("{\"bins\": [], \"schema\": 6}", None),
        ("[{\"schema\": 6}]", None),
        ("{\"schema\": 99999999999999999999999,", None),
        ("", None),
    ];
    for (bytes, schema) in named {
        assert_eq!(named_schema(bytes.as_bytes()), schema, "{bytes:?}");
    }
}

#[test]
fn a_file_that_names_its_schema_later_is_left_to_its_json() {
    // Written from a `Value`, whose keys are in order: `schema` is not the first of them.
    let value = serde_json::to_value(Project::sample()).unwrap();
    let bytes = serde_json::to_vec_pretty(&value).unwrap();
    assert_eq!(named_schema(&bytes), None);
    assert_eq!(straight(&bytes, |_| {}), None);
    assert_eq!(through_json(&bytes, |_| {}), Ok(Project::sample()));
}

#[test]
fn a_file_with_a_field_twice_is_left_to_its_json_which_takes_the_last() {
    let file = String::from_utf8(file_of(&Project::sample())).unwrap();
    let twice = file.replacen("\"next_id\":", "\"next_id\": 1,\n  \"next_id\":", 1);
    assert_ne!(twice, file);
    let mut called = false;
    assert_eq!(
        straight(twice.as_bytes(), |_| {
            called = true;
        }),
        None
    );
    assert!(!called);
    assert_eq!(
        through_json(twice.as_bytes(), |_| {}),
        Ok(Project::sample())
    );
}

#[test]
fn a_file_that_is_not_a_project_of_this_schema_is_left_to_its_json_which_says_why() {
    let file = String::from_utf8(file_of(&Project::sample())).unwrap();
    let unknown = file.replacen("\"next_id\":", "\"no_such_field\": 1,\n  \"next_id\":", 1);
    let not_json = file.replacen('}', "", 1);
    for bytes in [
        unknown.as_bytes(),
        not_json.as_bytes(),
        b"{\"schema\": 6}".as_slice(),
    ] {
        assert_eq!(straight(bytes, |_| {}), None);
    }
    assert!(through_json(unknown.as_bytes(), |_| {}).is_err());
    assert!(through_json(b"{\"schema\": 6}", |_| {}).is_err());
}

#[test]
fn a_project_that_is_not_valid_is_refused_with_what_its_json_says() {
    // Two media of one id: read, but refused where it is checked.
    let mut project = Project::sample();
    project.media.push(project.media[0].clone());
    let bytes = file_of(&project);
    let refused = through_json(&bytes, |_| {}).unwrap_err();
    assert_eq!(straight(&bytes, |_| {}), Some(Err(refused)));
}

#[test]
fn what_is_done_to_a_project_read_straight_is_done_before_it_is_checked_as_with_its_json() {
    // A proxy at a path that is not absolute is refused where a project is checked; taken away
    // before that, the project is read.
    let mut project = Project::sample();
    project.media[0].proxy = Some(Proxy {
        path: "proxies/m1.mov".to_owned(),
        width: 960,
        height: 540,
        codec: "prores".to_owned(),
        digest_of_source: project.media[0].identity.digest.clone(),
    });
    let bytes = file_of(&project);
    assert!(through_json(&bytes, |_| {}).is_err());
    assert_eq!(
        straight(&bytes, |_| {}).map(|read| read.is_err()),
        Some(true)
    );
    let json = through_json(&bytes, |value| {
        value["media"][0]["proxy"] = Value::Null;
    });
    let read = straight(&bytes, |project| {
        project.media[0].proxy = None;
    });
    assert_eq!(read, Some(json));
    assert_eq!(read.unwrap().unwrap(), Project::sample());
}
