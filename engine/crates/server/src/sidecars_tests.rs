//! The sidecars of camera raw: which settings they hold, when they are written, and what
//! keeps them from being written. None of these has been run yet.
//!
//! The one time of these tests is [`SHORT`], the quiet time: short, so that they do not wait
//! long, and long beside what twenty calls take, so that a burst of them is over before it
//! has passed. It is a guess until the tests are run on a machine that is busy.

use serde_json::{json, Value};

use super::*;

/// The quiet time of the tests.
const SHORT: Duration = Duration::from_millis(200);

/// What was written: the file, and the settings, in the order that they were written in.
type Written = Arc<Mutex<Vec<(PathBuf, CameraRaw)>>>;

/// What was told of sidecars that could not be written.
type Told = Arc<Mutex<Vec<Failed>>>;

/// Sidecars that write nowhere and keep what they would have written, or fail with `fails`
/// as a volume that cannot be written to does; with what they wrote and what they told.
fn sidecars(fails: bool) -> (Sidecars, Written, Told) {
    let written = Written::default();
    let told = Told::default();
    let write = {
        let written = Arc::clone(&written);
        move |path: &Path, settings: &CameraRaw| {
            if fails {
                return Err(MediaError::Io(std::io::Error::from(
                    std::io::ErrorKind::PermissionDenied,
                )));
            }
            written
                .lock()
                .unwrap()
                .push((path.to_owned(), settings.clone()));
            Ok(())
        }
    };
    let report = {
        let told = Arc::clone(&told);
        move |failed: Failed| told.lock().unwrap().push(failed)
    };
    let sidecars = Sidecars::new(SHORT, Box::new(write), Box::new(report)).unwrap();
    (sidecars, written, told)
}

fn settings(value: Value) -> CameraRaw {
    serde_json::from_value(value).unwrap()
}

fn op(value: Value) -> Op {
    serde_json::from_value(value).unwrap()
}

/// The sample, its media a file of camera raw; and the id of that media.
fn shot() -> (Project, String) {
    let mut project = Project::sample();
    "D:/shots/A001_C003.braw".clone_into(&mut project.media[0].path);
    let media = project.media[0].id.clone();
    (project, media)
}

/// Set what the media `media` of `project` sets, as `set_media_raw` does, and give the
/// operation that did it.
fn set(project: &mut Project, media: &str, raw: &Value) -> Op {
    let found = project
        .media
        .iter_mut()
        .find(|found| found.id == media)
        .unwrap();
    found.raw = (!raw.is_null()).then(|| settings(raw.clone()));
    op(json!({"op": "set_media_raw", "id": media, "raw": raw}))
}

#[test]
fn a_burst_of_changes_of_the_settings_of_media_writes_its_sidecar_once_with_the_last_of_them() {
    let (sidecars, written, told) = sidecars(false);
    let (mut project, media) = shot();

    // A control that is dragged: twenty changes, one after another.
    for step in 1..=20 {
        let done = set(
            &mut project,
            &media,
            &json!({"exposure": f64::from(step) / 10.0}),
        );
        let kept = sidecars.changed(&project, &[done], &Writer::User);
        assert_eq!(kept, [] as [String; 0]);
    }
    sidecars.settle();

    assert_eq!(
        *written.lock().unwrap(),
        [(
            PathBuf::from("D:/shots/A001_C003.braw"),
            settings(json!({"exposure": 2.0}))
        )]
    );
    assert_eq!(*told.lock().unwrap(), [] as [Failed; 0]);

    // A change after it was written is written by itself; taking the settings away writes a
    // sidecar that says none.
    let done = set(&mut project, &media, &Value::Null);
    sidecars.changed(&project, &[done], &Writer::User);
    sidecars.settle();
    let written = written.lock().unwrap();
    assert_eq!(written.len(), 2);
    assert_eq!(written[1].1, CameraRaw::default());
}

#[test]
fn nothing_is_written_while_the_switch_is_off_nor_what_was_due_when_it_was_switched_off() {
    let (sidecars, written, _) = sidecars(false);
    let (mut project, media) = shot();
    assert!(sidecars.on());

    // Due, and switched off before the quiet time has passed: it is let go.
    let done = set(&mut project, &media, &json!({"exposure": 0.5}));
    sidecars.changed(&project, &[done], &Writer::User);
    sidecars.configure(false);
    assert!(!sidecars.on());
    // Changed while it is off: nothing is noted.
    let done = set(&mut project, &media, &json!({"exposure": 1.0}));
    sidecars.changed(&project, &[done], &Writer::User);
    sidecars.settle();
    std::thread::sleep(SHORT * 3);
    assert_eq!(written.lock().unwrap().len(), 0);

    // Switched on again, the next change is written; what was changed meanwhile is not, until
    // then.
    sidecars.configure(true);
    let done = set(&mut project, &media, &json!({"exposure": 1.5}));
    sidecars.changed(&project, &[done], &Writer::User);
    sidecars.settle();
    let written = written.lock().unwrap();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].1, settings(json!({"exposure": 1.5})));
}

#[test]
fn a_sidecar_that_cannot_be_written_fails_no_change_and_is_told_once_of_its_media() {
    let (sidecars, written, told) = sidecars(true);
    let (mut project, media) = shot();

    // Three changes, each after the one before was tried: each is done, and comes back at
    // once with nothing kept from the sidecar by a rule.
    for step in 1..=3 {
        let done = set(
            &mut project,
            &media,
            &json!({"iso": f64::from(step) * 100.0}),
        );
        let kept = sidecars.changed(&project, &[done], &Writer::User);
        assert_eq!(kept, [] as [String; 0]);
        sidecars.settle();
    }

    assert_eq!(written.lock().unwrap().len(), 0);
    let told = told.lock().unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].media, media);
    assert_eq!(told[0].path, "D:/shots/A001_C003.braw");
    assert_ne!(told[0].message, "");
    // The project holds the settings all the same.
    assert_eq!(project.media[0].raw, Some(settings(json!({"iso": 300.0}))));
}

#[test]
fn a_sidecar_holds_what_its_media_sets_and_nothing_of_a_clip_or_of_the_project() {
    let (project, media) = shot();
    let timeline = project.timelines[0].id.clone();
    let clip = project.timelines[0]
        .tracks
        .iter()
        .find_map(|track| track.clips.first())
        .unwrap()
        .id
        .clone();
    let of_clip = op(json!({
        "op": "set_clip_raw", "timeline": timeline, "clip": clip, "raw": {"exposure": 2.0}
    }));
    let of_project = op(json!({
        "op": "set_raw_default", "source": "blackmagic-raw", "raw": {"iso": 400.0}
    }));
    let of_media = op(json!({"op": "set_media_raw", "id": media, "raw": {"tint": 3.0}}));

    // Neither the settings of a clip nor those of the project are of a sidecar.
    assert_eq!(
        media_set(&[of_clip.clone(), of_project.clone()]),
        [] as [&str; 0]
    );
    // Media that is set twice is written once.
    assert_eq!(
        media_set(&[
            of_clip.clone(),
            of_media.clone(),
            of_project.clone(),
            of_media.clone()
        ]),
        [media.as_str()]
    );

    // What is written is what the media sets, whatever a clip of it and the project set.
    let (sidecars, written, _) = sidecars(false);
    let mut project = project;
    project.media[0].raw = Some(settings(json!({"tint": 3.0})));
    project.timelines[0].tracks[0].clips[0].raw = Some(settings(json!({"exposure": 2.0})));
    project
        .raw
        .insert("blackmagic-raw".to_owned(), settings(json!({"iso": 400.0})));
    sidecars.changed(&project, &[of_clip, of_project], &Writer::User);
    sidecars.settle();
    assert_eq!(written.lock().unwrap().len(), 0);
    sidecars.changed(&project, &[of_media], &Writer::User);
    sidecars.settle();
    let written = written.lock().unwrap();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].1, settings(json!({"tint": 3.0})));
}

#[test]
fn a_change_of_the_agent_is_written_only_beside_files_in_folders_that_it_may_write_to() {
    let (sidecars, written, _) = sidecars(false);
    let (mut project, media) = shot();
    let within = Writer::Agent {
        roots: vec![PathBuf::from("D:/shots")],
    };
    let outside = Writer::Agent {
        roots: vec![PathBuf::from("D:/work"), PathBuf::from("D:/shot")],
    };
    assert!(within.may_write(Path::new("D:/shots/A001_C003.braw")));
    assert!(within.may_write(Path::new("D:/shots/day2/A002.braw")));
    // A folder whose name begins as a root does is not within it.
    assert!(!outside.may_write(Path::new("D:/shots/A001_C003.braw")));
    assert!(Writer::User.may_write(Path::new("D:/shots/A001_C003.braw")));

    // Outside: the change is kept in the project alone, and the media is answered.
    let done = set(&mut project, &media, &json!({"exposure": 0.5}));
    let kept = sidecars.changed(&project, &[done], &outside);
    assert_eq!(kept, std::slice::from_ref(&media));
    sidecars.settle();
    assert_eq!(written.lock().unwrap().len(), 0);

    // Within: it is written.
    let done = set(&mut project, &media, &json!({"exposure": 1.0}));
    let kept = sidecars.changed(&project, &[done], &within);
    assert_eq!(kept, [] as [String; 0]);
    sidecars.settle();
    assert_eq!(written.lock().unwrap().len(), 1);
}

#[test]
fn what_is_due_when_the_sidecars_are_let_go_is_written_before_they_are() {
    let (sidecars, written, _) = sidecars(false);
    let (mut project, media) = shot();
    let done = set(&mut project, &media, &json!({"exposure": 0.5}));
    sidecars.changed(&project, &[done], &Writer::User);

    drop(sidecars);

    assert_eq!(written.lock().unwrap().len(), 1);
}

#[test]
fn nothing_is_written_through_a_registry_of_a_file_that_no_source_reads() {
    let registry = Registry::new();
    let none = CameraRaw::default();
    assert!(through(&registry, Path::new("D:/shots/clip.mp4"), &none).is_ok());
    // Of a format whose plugin is not there, it is the plugin that is told of.
    let error = through(&registry, Path::new("D:/shots/A001_C003.braw"), &none).unwrap_err();
    assert_eq!(error.reason(), "needs_plugin");
}
