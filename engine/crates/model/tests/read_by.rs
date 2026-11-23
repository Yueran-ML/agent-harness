//! Which source of camera raw read media when it was taken in: written only where there is
//! one, so that a project of none is written as it always was.
use columbina_model::{apply, Op, OpError, Project};
use serde_json::{json, Value};

fn written_media(project: &Project) -> Value {
    serde_json::to_value(project).unwrap()["media"][0].clone()
}

#[test]
fn a_project_whose_media_no_plugin_read_is_written_byte_for_byte_as_before() {
    let mut project = Project::sample();
    let bytes = serde_json::to_string(&project).unwrap();
    assert!(written_media(&project).get("read_by").is_none());
    assert!(!bytes.contains("\"read_by\""));

    // Named and taken away again, nothing of it is left in what is written.
    project.media[0].read_by = Some("acme-raw".to_owned());
    assert_ne!(serde_json::to_string(&project).unwrap(), bytes);
    project.media[0].read_by = None;
    assert_eq!(serde_json::to_string(&project).unwrap(), bytes);

    // What is written without it is read as media that no plugin read.
    let read = Project::from_value(serde_json::from_str(&bytes).unwrap()).unwrap();
    assert_eq!(read.media[0].read_by, None);
    assert_eq!(read.media[0], project.media[0]);
}

#[test]
fn the_source_that_read_media_is_written_and_read_back() {
    let mut project = Project::sample();
    project.media[0].read_by = Some("acme-raw".to_owned());

    assert_eq!(written_media(&project)["read_by"], json!("acme-raw"));
    let read = Project::from_value(serde_json::to_value(&project).unwrap()).unwrap();
    assert_eq!(read.media[0].read_by.as_deref(), Some("acme-raw"));
    assert_eq!(read.media[0], project.media[0]);
}

#[test]
fn media_that_names_what_is_no_id_of_a_source_as_what_read_it_is_refused() {
    let mut project = Project::sample();
    let before = Project::sample();
    for name in ["", "Acme RAW", "acme/raw"] {
        let mut media = columbina_model::Media::clone(&project.media[0]);
        media.id = String::new();
        media.path = "C:/media/second.acme".into();
        media.read_by = Some(name.to_owned());

        let error = apply(&mut project, Op::AddMedia { media, index: None }).unwrap_err();

        assert_eq!(error, OpError::OutOfRange { what: "read_by" }, "{name}");
        assert_eq!(project, before, "{name}");
    }
}
