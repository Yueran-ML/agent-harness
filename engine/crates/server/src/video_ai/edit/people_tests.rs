//! The job of people and the methods of the People window, tried with a fake detector, fake
//! embeddings and grey pictures: no model, no file of media, no engine.
//!
//! The bounds of this file, each a guess until it is first run:
//!
//! | what | bound |
//! |---|---|
//! | a mean of unit vectors, against its value worked out by hand | 1e-5 |
//! | the centre and the side of the square of a face, against those worked out by hand | 1e-3 px |
//! | the quality of a face on a grey picture | 1e-6 |

#![allow(
    clippy::float_cmp,
    reason = "a box that a face was found at is the one it keeps, to the bit"
)]

use std::cell::Cell;
use std::collections::BTreeSet;
use std::io::Cursor;

use columbina_infer::models::region::yunet::Face;
use columbina_infer::{Cancel, InferError};
use columbina_model::people::{FaceCluster, FaceSample, FaceTrack, Faces, MediaFaces, Person};
use columbina_model::time::Rate;
use columbina_model::{Id, Media, Project};
use columbina_pixels::{Plane, Store};
use serde_json::{json, Value};

use super::{
    analyse, analyses, assigned, assignee_of, changes_of, check_rect, chosen, empty_library,
    face_png, face_size, face_square, found_of, in_pixels, library_of, listed, made_of,
    new_person, person_of_centroid, reason_of, reset_changes, result_of, sample_frames,
    unchanged, Assignee, JobFailure, Made, Models, Pictures, Progress, Steps,
};
use crate::rpc::Fault;

/// The rate of the pictures of the tests.
const RATE: Rate = Rate { num: 25, den: 1 };

/// The box of the faces that the tests' tracks are made of.
const R: [f32; 4] = [0.1, 0.1, 0.2, 0.2];

/// The length of an embedding of `SFace`.
const LENGTH: usize = 128;

/// The unit vector of an embedding's length along axis `index`.
fn axis(index: usize) -> Vec<f32> {
    let mut vector = vec![0.0; LENGTH];
    vector[index] = 1.0;
    vector
}

/// Whether two vectors are within 1e-5 of each other, value by value.
fn close(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
}

/// The digest of the identity of the file of media `m1` of the sample project.
fn first() -> String {
    "0".repeat(64)
}

/// The digest of the identity of the file of media `m2`.
fn second() -> String {
    "1".repeat(64)
}

/// The sample project with a second media, `m2`, of another file.
fn project() -> Project {
    let mut project = Project::sample();
    let mut other = (*project.media[0]).clone();
    other.id = "m2".to_owned();
    other.name = "other.mp4".to_owned();
    other.identity.digest = second();
    project.media.push(other.into());
    project
}

/// The media `id` of `project`.
fn media_of<'p>(project: &'p Project, id: &str) -> &'p Media {
    project
        .media
        .iter()
        .map(|media| &**media)
        .find(|media| media.id == id)
        .expect("the media is in the project")
}

/// A person of the project.
fn someone(id: &str, name: &str) -> Person {
    Person {
        id: id.to_owned(),
        name: name.to_owned(),
        role: String::new(),
    }
}

/// A sample of a face at `frame`, of box [`R`].
fn sample(frame: i64) -> FaceSample {
    FaceSample {
        frame,
        rect: R,
        score: 0.9,
    }
}

/// A track numbered `number` of one sample (at frame `number`), of `embedding`, nobody's.
fn track(number: u32, embedding: Vec<f32>) -> FaceTrack {
    FaceTrack {
        track: number,
        samples: vec![sample(i64::from(number))],
        best: 0,
        embedding,
        person: None,
        manual: false,
    }
}

/// `track` given to `person`, by hand where `manual`.
fn of(person: &str, manual: bool, track: FaceTrack) -> FaceTrack {
    FaceTrack {
        person: Some(person.to_owned()),
        manual,
        ..track
    }
}

/// The faces of the file of identity `digest`.
fn entry(digest: String, tracks: Vec<FaceTrack>) -> MediaFaces {
    MediaFaces {
        media: digest,
        rate: RATE,
        tracks,
    }
}

/// The cluster of `person` at `centroid`.
fn centred(person: &str, centroid: Vec<f32>) -> FaceCluster {
    FaceCluster {
        person: person.to_owned(),
        centroid,
    }
}

/// A face of box `rect` (shares) and `score`, its five points where those of a face looking ahead
/// are.
fn face_at(rect: [f32; 4], score: f32) -> Face {
    let [left, top, wide, high] = rect;
    let at = |x: f32, y: f32| [left + x * wide, top + y * high];
    Face {
        rect,
        points: [
            at(0.3, 0.4),
            at(0.7, 0.4),
            at(0.5, 0.6),
            at(0.35, 0.8),
            at(0.65, 0.8),
        ],
        score,
    }
}

/// What a detector of the tests finds at each of its calls, one after another: boxes and scores.
type Found = Vec<Vec<([f32; 4], f32)>>;

/// A detector that finds, at its nth call, the faces of `table[n]`, and none past its end.
fn detector(table: Found) -> impl Fn(&Plane<[f32; 3]>) -> Result<Vec<Face>, InferError> {
    let calls = Cell::new(0_usize);
    move |_| {
        let call = calls.get();
        calls.set(call + 1);
        Ok(table.get(call).map_or_else(Vec::new, |faces| {
            faces
                .iter()
                .map(|&(rect, score)| face_at(rect, score))
                .collect()
        }))
    }
}

/// The embedding of a face by the half of a picture 640 wide that its right eye is in: the
/// first axis on the left, the second on the right.
fn embed_by_side(_: &Plane<[f32; 3]>, points: &[[f32; 2]; 5]) -> Result<Vec<f32>, InferError> {
    Ok(axis(if points[0][0] < 320.0 { 0 } else { 1 }))
}

/// An embedder that never runs well.
fn broken_embedder(_: &Plane<[f32; 3]>, _: &[[f32; 2]; 5]) -> Result<Vec<f32>, InferError> {
    Err(InferError::Run("broken".to_owned()))
}

/// Grey pictures of 640 × 360, `frames` of them at [`RATE`].
struct Grey {
    frames: i64,
}

impl Pictures for Grey {
    fn picture(&mut self, frame: i64) -> Option<Plane<[f32; 3]>> {
        (0..self.frames)
            .contains(&frame)
            .then(|| Plane::new(640, 360, [0.5; 3]))
    }

    fn frames(&self) -> i64 {
        self.frames
    }

    fn rate(&self) -> Rate {
        RATE
    }
}

/// Opens every media as two seconds of grey pictures: frames 0, 13, 25 and 38 are read.
fn two_seconds(_: &Media) -> Result<Box<dyn Pictures>, JobFailure> {
    Ok(Box::new(Grey { frames: 50 }))
}

/// The faces that `analyse` finds of `media` with `detect` and `embed`, telling the shares of its
/// progress to `told`, cancelled by `cancel`.
fn analysed(
    media: &[&Media],
    detect: &dyn Fn(&Plane<[f32; 3]>) -> Result<Vec<Face>, InferError>,
    embed: &dyn Fn(&Plane<[f32; 3]>, &[[f32; 2]; 5]) -> Result<Vec<f32>, InferError>,
    cancel: &Cancel,
    told: &mut Vec<f64>,
) -> Result<Vec<MediaFaces>, JobFailure> {
    let models = Models {
        detector: "yunet",
        detect,
        embedder: "sface",
        embed,
    };
    let mut progress = |progress: Progress| {
        told.push(progress.share);
    };
    let mut steps = Steps::new(&mut progress, cancel);
    analyse(media, &mut two_seconds, &models, &mut steps)
}

/// The frames of each track of `entry`.
fn frames_of(entry: &MediaFaces) -> Vec<Vec<i64>> {
    entry
        .tracks
        .iter()
        .map(|track| track.samples.iter().map(|sample| sample.frame).collect())
        .collect()
}

/// The reason of a refusal, owned.
fn refusal<T>(result: Result<T, Fault>) -> Option<String> {
    result
        .err()
        .and_then(|fault| reason_of(&fault).map(str::to_owned))
}

/// A picture of `width` × `height` of squares of 8 pixels, black and white.
fn checker(width: u32, height: u32) -> Plane<[f32; 3]> {
    let data = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| {
            if (x / 8 + y / 8) % 2 == 0 {
                [1.0; 3]
            } else {
                [0.0; 3]
            }
        })
        .collect();
    Plane {
        width,
        height,
        data,
    }
}

/// A library of the faces of `media` and the clusters `people`.
fn library(media: Vec<MediaFaces>, people: Vec<FaceCluster>) -> Faces {
    Faces {
        media,
        people,
        ..empty_library()
    }
}

/// Makes every new person `pe-0000beef`.
fn beef(_: &BTreeSet<Id>) -> Id {
    "pe-0000beef".to_owned()
}

#[test]
fn two_pictures_are_read_a_second_at_the_frames_nearest_their_times() {
    assert_eq!(sample_frames(50, RATE), [0, 13, 25, 38]);
    assert_eq!(sample_frames(1, RATE), [0]);
    assert_eq!(sample_frames(0, RATE), [0]);
    assert_eq!(sample_frames(5, Rate { num: 1, den: 1 }), [0, 1, 2, 3, 4]);
    assert_eq!(
        sample_frames(
            31,
            Rate {
                num: 30_000,
                den: 1001
            }
        ),
        [0, 15, 30]
    );
}

#[test]
fn the_faces_of_a_media_are_found_by_the_detector_given_and_tracked_through_its_pictures() {
    let project = project();
    let left = [0.1, 0.2, 0.2, 0.3];
    let right = [0.6, 0.2, 0.2, 0.3];
    let detect = detector(vec![
        vec![(left, 0.9), (right, 0.9)],
        vec![(left, 0.9)],
        vec![(left, 0.5), (right, 0.8)],
        vec![],
    ]);
    let mut told = Vec::new();
    let found = analysed(
        &[media_of(&project, "m1")],
        &detect,
        &embed_by_side,
        &Cancel::new(),
        &mut told,
    )
    .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].media, first());
    assert_eq!(found[0].rate, RATE);
    assert_eq!(frames_of(&found[0]), [vec![0, 13, 25], vec![0, 25]]);
    assert_eq!(found[0].tracks[1].samples[1].rect, right);
    assert!(close(&found[0].tracks[0].embedding, &axis(0)));
    assert!(close(&found[0].tracks[1].embedding, &axis(1)));
    assert_eq!(told.len(), 4);
    assert!(told.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn the_faces_of_media_of_one_file_are_found_once() {
    let mut project = project();
    let mut again = (*project.media[0]).clone();
    again.id = "m3".to_owned();
    project.media.push(again.into());
    let asked = chosen(
        &project,
        &["m1".to_owned(), "m3".to_owned(), "m2".to_owned()],
    )
    .unwrap();
    assert_eq!(
        asked
            .iter()
            .map(|media| media.id.as_str())
            .collect::<Vec<&str>>(),
        ["m1", "m2"]
    );
}

#[test]
fn the_job_refuses_no_media_media_that_is_not_there_and_media_without_a_picture() {
    let mut project = project();
    project.media[1].facts.video = None;
    assert_eq!(chosen(&project, &[]).unwrap_err().reason, "no_media");
    assert_eq!(
        chosen(&project, &["m9".to_owned()]).unwrap_err().reason,
        "no_media"
    );
    assert_eq!(
        chosen(&project, &["m2".to_owned()]).unwrap_err().reason,
        "no_media"
    );
}

#[test]
fn a_model_that_fails_fails_the_job_with_its_id() {
    let project = project();
    let media = [media_of(&project, "m1")];
    let broken = |_: &Plane<[f32; 3]>| -> Result<Vec<Face>, InferError> {
        Err(InferError::Missing("yunet".to_owned()))
    };
    let failed = analysed(
        &media,
        &broken,
        &embed_by_side,
        &Cancel::new(),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(failed.reason, "model");
    assert_eq!(failed.result, Some(json!({"model": "yunet"})));
    let detect = detector(vec![vec![([0.1, 0.2, 0.2, 0.3], 0.9)]]);
    let failed = analysed(
        &media,
        &detect,
        &broken_embedder,
        &Cancel::new(),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(failed.reason, "model");
    assert_eq!(failed.result, Some(json!({"model": "sface"})));
}

#[test]
fn a_run_cancelled_and_a_job_cancelled_stop_it_as_cancelled() {
    let project = project();
    let media = [media_of(&project, "m1")];
    let stopped = |_: &Plane<[f32; 3]>| -> Result<Vec<Face>, InferError> {
        Err(InferError::Cancelled)
    };
    let failed = analysed(
        &media,
        &stopped,
        &embed_by_side,
        &Cancel::new(),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(failed.reason, "cancelled");
    let calls = Cell::new(0_usize);
    let counted = |_: &Plane<[f32; 3]>| -> Result<Vec<Face>, InferError> {
        calls.set(calls.get() + 1);
        Ok(Vec::new())
    };
    let cancel = Cancel::new();
    cancel.cancel();
    let failed = analysed(&media, &counted, &embed_by_side, &cancel, &mut Vec::new()).unwrap_err();
    assert_eq!(failed.reason, "cancelled");
    assert_eq!(calls.get(), 0);
}

#[test]
fn a_face_on_a_grey_picture_is_of_no_quality_and_on_a_detailed_one_of_some() {
    let grey = Plane::new(640, 360, [0.5; 3]);
    let face = face_at([0.4, 0.3, 0.2, 0.3], 0.9);
    let points = in_pixels(face.points, &grey);
    assert!((points[0][0] - (0.4 + 0.3 * 0.2) * 640.0).abs() < 1e-3);
    assert!(
        found_of(&grey, 7, &face, &points, axis(0))
            .quality
            .abs()
            < 1e-6
    );
    let found = found_of(&checker(640, 360), 7, &face, &points, axis(0));
    assert!(found.quality > 0.0);
    assert_eq!(found.frame, 7);
    assert_eq!(found.rect, face.rect);
    assert_eq!(found.score, face.score);
}

#[test]
fn faces_of_nobody_known_make_new_unnamed_people_and_name_no_media() {
    let project = project();
    let made = made_of(
        &project,
        None,
        vec![entry(first(), vec![track(0, axis(0)), track(1, axis(1))])],
    )
    .unwrap();
    assert_eq!(made.people.len(), 2);
    assert!(made.people.iter().all(|person| person.name.is_empty()
        && person.id.starts_with("pe-")
        && person.id.len() == 11));
    assert_ne!(made.people[0].id, made.people[1].id);
    assert_eq!(made.media, [] as [(Id, Vec<Id>); 0]);
    assert_eq!(made.faces.model, "yunet/1+sface/1");
    assert_eq!(made.faces.kind, "faces");
    assert_eq!(made.faces.version, 1);
    assert_eq!(made.faces.people.len(), 2);
    let changes = changes_of(&made, Some("ab"));
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["op"], "set_project_ai");
    assert_eq!(changes[0]["faces"], "ab");
    assert_eq!(changes[0]["people"].as_array().map(Vec::len), Some(2));
}

#[test]
fn faces_near_a_named_person_are_hers_and_her_name_is_written_to_the_media() {
    let mut project = project();
    project.ai.people = vec![someone("pe-ada", "Ada")];
    let made = made_of(
        &project,
        Some(library(Vec::new(), vec![centred("pe-ada", axis(0))])),
        vec![entry(first(), vec![track(0, axis(0)), track(1, axis(1))])],
    )
    .unwrap();
    assert_eq!(made.people.len(), 2);
    assert_eq!(made.people[0], someone("pe-ada", "Ada"));
    assert_eq!(
        made.faces.media[0].tracks[0].person.as_deref(),
        Some("pe-ada")
    );
    assert_eq!(
        made.media,
        [("m1".to_owned(), vec!["pe-ada".to_owned()])]
    );
    let changes = changes_of(&made, Some("ab"));
    assert_eq!(
        changes[1],
        json!({"op": "set_media_ai", "id": "m1", "people": ["pe-ada"]})
    );
}

#[test]
fn what_was_assigned_by_hand_is_kept_in_other_media_and_in_the_media_analysed_again() {
    let mut project = project();
    project.ai.people = vec![someone("pe-ada", "Ada"), someone("pe-bo", "Bo")];
    project.media[1].ai.people = vec!["pe-bo".to_owned()];
    let old = library(
        vec![
            entry(second(), vec![of("pe-bo", true, track(0, axis(0)))]),
            entry(first(), vec![of("pe-bo", true, track(0, axis(0)))]),
        ],
        vec![centred("pe-ada", axis(0)), centred("pe-bo", axis(5))],
    );
    let made = made_of(
        &project,
        Some(old),
        vec![entry(
            first(),
            vec![track(0, axis(0)), track(4, axis(0))],
        )],
    )
    .unwrap();
    let by_digest = |digest: &str| -> &MediaFaces {
        made.faces
            .media
            .iter()
            .find(|entry| entry.media == digest)
            .expect("the entry is kept")
    };
    let kept = &by_digest(&second()).tracks[0];
    assert_eq!(kept.person.as_deref(), Some("pe-bo"));
    assert!(kept.manual);
    let again = &by_digest(&first()).tracks;
    assert_eq!(again[0].person.as_deref(), Some("pe-bo"));
    assert!(again[0].manual);
    assert_eq!(again[1].person.as_deref(), Some("pe-ada"));
    assert!(!again[1].manual);
    assert_eq!(
        made.media,
        [(
            "m1".to_owned(),
            vec!["pe-ada".to_owned(), "pe-bo".to_owned()]
        )]
    );
}

#[test]
fn the_faces_of_files_that_no_media_is_of_are_let_go() {
    let project = project();
    let old = library(
        vec![entry("9".repeat(64), vec![track(0, axis(3))])],
        Vec::new(),
    );
    let made = made_of(&project, Some(old), vec![entry(first(), Vec::new())]).unwrap();
    assert_eq!(
        made.faces
            .media
            .iter()
            .map(|entry| entry.media.clone())
            .collect::<Vec<String>>(),
        [first()]
    );
    assert_eq!(
        made_of(&project, None, vec![entry("9".repeat(64), Vec::new())])
            .unwrap_err()
            .reason,
        "stale"
    );
}

#[test]
fn the_job_tells_how_many_people_and_tracks_it_found() {
    let made = Made {
        faces: library(
            vec![
                entry(
                    first(),
                    vec![
                        of("pe-a", false, track(0, axis(0))),
                        of("pe-a", false, track(1, axis(0))),
                        track(2, axis(1)),
                    ],
                ),
                entry(second(), vec![of("pe-b", false, track(0, axis(2)))]),
            ],
            Vec::new(),
        ),
        people: Vec::new(),
        media: Vec::new(),
    };
    assert_eq!(
        result_of(&made, &[first()]),
        json!({"people": 1, "tracks": 3})
    );
}

#[test]
fn a_commit_of_people_is_stale_once_the_people_or_a_media_that_it_names_changed() {
    let mut project = project();
    project.ai.people = vec![someone("pe-ada", "Ada")];
    let made = Made {
        faces: empty_library(),
        people: project.ai.people.clone(),
        media: vec![("m1".to_owned(), vec!["pe-ada".to_owned()])],
    };
    let check = unchanged(&project, &made, &[]);
    assert!(check(&project));
    let mut renamed = project.clone();
    renamed.ai.people[0].name = "Ada B".to_owned();
    assert!(!check(&renamed));
    let mut named = project.clone();
    named.media[0].ai.people = vec!["pe-ada".to_owned()];
    assert!(!check(&named));
    let mut analysed = project.clone();
    analysed.ai.faces = Some("ab".repeat(32));
    assert!(!check(&analysed));
    let mut other = project.clone();
    other.media[1].name = "renamed.mp4".to_owned();
    assert!(check(&other));
}

#[test]
fn a_new_person_is_named_pe_and_eight_hexadecimal_digits() {
    let id = person_of_centroid(&axis(0), 0);
    assert_eq!(id.len(), 11);
    assert!(id.starts_with("pe-"));
    assert!(id
        .chars()
        .skip(3)
        .all(|digit| digit.is_ascii_hexdigit() && !digit.is_ascii_uppercase()));
    assert_eq!(person_of_centroid(&axis(0), 0), id);
    assert_ne!(person_of_centroid(&axis(0), 1), id);
    assert_ne!(person_of_centroid(&axis(1), 0), id);
    let taken: BTreeSet<Id> = [id.clone()].into();
    let made = new_person(&taken);
    assert_ne!(made, id);
    assert!(made.starts_with("pe-"));
    assert_ne!(new_person(&taken), made);
}

#[test]
fn the_person_given_tracks_is_an_id_nobody_or_a_new_person() {
    assert_eq!(
        assignee_of(&json!("pe-ada")).unwrap(),
        Assignee::Person("pe-ada".to_owned())
    );
    assert_eq!(assignee_of(&Value::Null).unwrap(), Assignee::Untag);
    assert_eq!(
        assignee_of(&json!({"new": {"name": "Cy"}})).unwrap(),
        Assignee::New("Cy".to_owned())
    );
    assert_eq!(
        assignee_of(&json!({"new": {}})).unwrap(),
        Assignee::New(String::new())
    );
    assert_eq!(refusal(assignee_of(&json!(3))), Some("person".to_owned()));
    assert_eq!(
        refusal(assignee_of(&json!({"new": {"name": "x".repeat(101)}}))),
        Some("person".to_owned())
    );
    assert_eq!(
        refusal(assignee_of(&json!({"old": {}}))),
        Some("person".to_owned())
    );
}

/// The project and the library that the tests of `people.assign` start from: Ada named, `pe-x`
/// not, two tracks of `m1`, the first `pe-x`'s.
fn assigning() -> (Project, Faces) {
    let mut project = project();
    project.ai.people = vec![someone("pe-ada", "Ada"), someone("pe-x", "")];
    let faces = library(
        vec![entry(
            first(),
            vec![of("pe-x", false, track(0, axis(1))), track(1, axis(2))],
        )],
        vec![centred("pe-ada", axis(0)), centred("pe-x", axis(1))],
    );
    (project, faces)
}

#[test]
fn assign_gives_tracks_to_a_person_by_hand_and_writes_her_name_to_the_media() {
    let (project, faces) = assigning();
    let (made, person) = assigned(
        &project,
        faces,
        "m1",
        &[0],
        &Assignee::Person("pe-ada".to_owned()),
        &beef,
    )
    .unwrap();
    assert_eq!(person.as_deref(), Some("pe-ada"));
    let given = &made.faces.media[0].tracks[0];
    assert_eq!(given.person.as_deref(), Some("pe-ada"));
    assert!(given.manual);
    assert_eq!(made.faces.media[0].tracks[1].person, None);
    assert_eq!(made.people, [someone("pe-ada", "Ada")]);
    assert_eq!(
        made.media,
        [("m1".to_owned(), vec!["pe-ada".to_owned()])]
    );
    assert_eq!(made.faces.people.len(), 1);
    assert!(close(&made.faces.people[0].centroid, &axis(1)));
}

#[test]
fn untag_takes_tracks_from_everybody_by_hand_and_new_person_makes_one_named() {
    let (project, faces) = assigning();
    let (made, person) = assigned(
        &project,
        faces.clone(),
        "m1",
        &[0],
        &Assignee::Untag,
        &beef,
    )
    .unwrap();
    assert_eq!(person, None);
    let untagged = &made.faces.media[0].tracks[0];
    assert_eq!(untagged.person, None);
    assert!(untagged.manual);
    assert_eq!(made.people, [someone("pe-ada", "Ada")]);
    let (made, person) = assigned(
        &project,
        faces,
        "m1",
        &[0, 1],
        &Assignee::New("Cy".to_owned()),
        &beef,
    )
    .unwrap();
    assert_eq!(person.as_deref(), Some("pe-0000beef"));
    assert_eq!(made.people.last(), Some(&someone("pe-0000beef", "Cy")));
    assert!(made.faces.media[0]
        .tracks
        .iter()
        .all(|track| track.person.as_deref() == Some("pe-0000beef") && track.manual));
    assert_eq!(
        made.media,
        [("m1".to_owned(), vec!["pe-0000beef".to_owned()])]
    );
}

#[test]
fn assign_refuses_media_tracks_and_people_that_are_not_there() {
    let (project, faces) = assigning();
    let tried = |media: &str, tracks: &[u32], assignee: &Assignee| {
        refusal(assigned(
            &project,
            faces.clone(),
            media,
            tracks,
            assignee,
            &beef,
        ))
    };
    assert_eq!(tried("m9", &[0], &Assignee::Untag), Some("media".to_owned()));
    assert_eq!(tried("m2", &[0], &Assignee::Untag), Some("media".to_owned()));
    assert_eq!(tried("m1", &[], &Assignee::Untag), Some("tracks".to_owned()));
    assert_eq!(tried("m1", &[7], &Assignee::Untag), Some("tracks".to_owned()));
    assert_eq!(
        tried("m1", &[0], &Assignee::Person("pe-nobody".to_owned())),
        Some("person".to_owned())
    );
}

#[test]
fn reset_takes_the_names_from_media_then_every_person_and_the_library() {
    let mut project = project();
    assert_eq!(reset_changes(&project), [] as [Value; 0]);
    project.ai.people = vec![someone("pe-ada", "Ada")];
    project.ai.faces = Some("ab".repeat(32));
    project.media[0].ai.people = vec!["pe-ada".to_owned()];
    assert_eq!(
        reset_changes(&project),
        [
            json!({"op": "set_media_ai", "id": "m1", "people": []}),
            json!({"op": "set_project_ai", "people": [], "faces": null}),
        ]
    );
}

#[test]
fn the_picture_of_a_face_is_96_pixels_unless_asked_and_at_most_256() {
    assert_eq!(face_size(None).unwrap(), 96);
    assert_eq!(face_size(Some(1)).unwrap(), 1);
    assert_eq!(face_size(Some(256)).unwrap(), 256);
    assert_eq!(refusal(face_size(Some(257))), Some("size".to_owned()));
    assert_eq!(refusal(face_size(Some(0))), Some("size".to_owned()));
    assert!(check_rect([0.1, 0.1, 0.2, 0.2]).is_ok());
    assert_eq!(
        refusal(check_rect([0.1, 0.1, 0.0, 0.2])),
        Some("rect".to_owned())
    );
    assert_eq!(
        refusal(check_rect([f32::NAN, 0.1, 0.2, 0.2])),
        Some("rect".to_owned())
    );
}

#[test]
fn the_square_of_a_face_is_larger_than_its_box_and_kept_within_the_picture() {
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    let middle = face_square([0.4, 0.4, 0.1, 0.2], 1000, 500);
    assert!(near(middle.side, 130.0));
    assert!(near(middle.centre[0], 450.0) && near(middle.centre[1], 250.0));
    let corner = face_square([0.0, 0.0, 0.1, 0.1], 1000, 500);
    assert!(near(corner.side, 130.0));
    assert!(near(corner.centre[0], 65.0) && near(corner.centre[1], 65.0));
    let whole = face_square([0.0, 0.0, 1.0, 1.0], 1000, 500);
    assert!(near(whole.side, 500.0));
    assert!(near(whole.centre[0], 500.0) && near(whole.centre[1], 250.0));
    assert!(near(whole.angle, 0.0));
}

#[test]
fn the_picture_of_a_face_is_a_png_of_the_size_asked() {
    let picture = Plane::new(640, 360, [0.5; 3]);
    let png = face_png(&picture, [0.4, 0.4, 0.1, 0.2], 32).unwrap();
    let reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    assert_eq!((reader.info().width, reader.info().height), (32, 32));
    assert_eq!(reader.info().color_type, png::ColorType::Rgba);
}

#[test]
fn people_list_tells_each_person_s_media_tracks_and_face_and_the_tracks_of_nobody() {
    let mut project = project();
    project.ai.people = vec![someone("pe-ada", "Ada"), someone("pe-bo", "")];
    let faces = library(
        vec![
            entry(
                first(),
                vec![
                    of("pe-ada", false, track(0, axis(0))),
                    FaceTrack {
                        samples: vec![sample(3), sample(5)],
                        best: 1,
                        ..of("pe-ada", true, track(1, axis(0)))
                    },
                    track(2, axis(1)),
                ],
            ),
            entry(second(), vec![of("pe-ada", false, track(0, axis(0)))]),
            entry("9".repeat(64), vec![of("pe-bo", false, track(0, axis(2)))]),
        ],
        Vec::new(),
    );
    let told = listed(&project, Some(&faces));
    let ada = &told["people"][0];
    assert_eq!(ada["id"], "pe-ada");
    assert_eq!(ada["name"], "Ada");
    assert_eq!(ada["role"], "");
    assert_eq!(ada["media"], json!(["m1", "m2"]));
    assert_eq!(ada["tracks"], 3);
    assert_eq!(
        ada["sample"],
        json!({"media": "m1", "frame": 5, "rect": R})
    );
    assert_eq!(ada["faces"].as_array().map(Vec::len), Some(3));
    assert_eq!(
        ada["faces"][1],
        json!({"media": "m1", "track": 1, "frame": 5, "rect": R, "manual": true})
    );
    let bo = &told["people"][1];
    assert_eq!(bo["tracks"], 0);
    assert_eq!(bo["sample"], Value::Null);
    assert_eq!(bo["media"], json!([]));
    assert_eq!(
        told["unassigned"],
        json!([{"media": "m1", "track": 2, "frame": 2, "rect": R, "manual": false}])
    );
    let none = listed(&project, None);
    assert_eq!(none["people"][0]["tracks"], 0);
    assert_eq!(none["unassigned"], json!([]));
}

#[test]
fn the_library_is_read_by_its_digest_and_one_of_another_version_is_none() {
    let pixels = Store::in_memory();
    let mut project = project();
    assert_eq!(library_of(&pixels, &project), None);
    project.ai.faces = Some(analyses::put(&pixels, &empty_library()).unwrap());
    assert_eq!(library_of(&pixels, &project), Some(empty_library()));
    let other = Faces {
        version: 2,
        ..empty_library()
    };
    project.ai.faces = Some(analyses::put(&pixels, &other).unwrap());
    assert_eq!(library_of(&pixels, &project), None);
    project.ai.faces = Some("f".repeat(64));
    assert_eq!(library_of(&pixels, &project), None);
}

#[test]
fn the_job_commits_what_its_fake_detector_and_embedder_found_as_people_of_the_project() {
    let mut project = project();
    project.ai.people = vec![someone("pe-ada", "Ada")];
    let detect = detector(vec![
        vec![([0.1, 0.2, 0.2, 0.3], 0.9), ([0.6, 0.2, 0.2, 0.3], 0.9)],
        vec![([0.1, 0.2, 0.2, 0.3], 0.9), ([0.6, 0.2, 0.2, 0.3], 0.9)],
    ]);
    let found = analysed(
        &[media_of(&project, "m1")],
        &detect,
        &embed_by_side,
        &Cancel::new(),
        &mut Vec::new(),
    )
    .unwrap();
    let made = made_of(
        &project,
        Some(library(Vec::new(), vec![centred("pe-ada", axis(0))])),
        found,
    )
    .unwrap();
    let digests = [first()];
    assert_eq!(result_of(&made, &digests), json!({"people": 2, "tracks": 2}));
    let changes = changes_of(&made, Some("cd"));
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["faces"], "cd");
    assert_eq!(changes[0]["people"][0], json!({"id": "pe-ada", "name": "Ada"}));
    assert_eq!(changes[0]["people"][1]["name"], Value::Null);
    assert_eq!(
        changes[1],
        json!({"op": "set_media_ai", "id": "m1", "people": ["pe-ada"]})
    );
    assert!(unchanged(&project, &made, &digests)(&project));
}
