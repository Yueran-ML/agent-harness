//! The tracks and the people of faces, tried on faces made by hand: no model and no picture.
//!
//! The bounds of this file, each a guess until it is first run:
//!
//! | what | bound |
//! |---|---|
//! | a mean of unit vectors, against its value worked out by hand | 1e-5 |
//! | the sharpness of a crop of one grey | 1e-6 |
//! | the sharpness of a checker of black and white samples | above 0.99 |
//! | the frontality of a face looking ahead, and of one turned aside | 0.4 and 0.1, within 1e-6 |
//! | the quality of a face, against the product worked out by hand | 1e-6 |

#![allow(
    clippy::float_cmp,
    reason = "a box that a track was given is the one it keeps, to the bit"
)]

use columbina_model::people::{FaceCluster, FaceSample, FaceTrack, Faces, MediaFaces, Person};
use columbina_model::time::Rate;
use columbina_model::Id;

use super::{
    carry_manual, cluster, frontality, iou, named_in, quality, replace, settle, sharpness,
    track_of, Found, Tracker, CROP,
};

/// The length of an embedding of `SFace`.
const LENGTH: usize = 128;

/// The unit vector of an embedding's length along axis `index`.
fn axis(index: usize) -> Vec<f32> {
    let mut vector = vec![0.0; LENGTH];
    vector[index] = 1.0;
    vector
}

/// The unit vector between axes `from` and `to`, turned from `from` by `angle` radians.
fn between(from: usize, to: usize, angle: f32) -> Vec<f32> {
    let mut vector = vec![0.0; LENGTH];
    vector[from] = angle.cos();
    vector[to] = angle.sin();
    vector
}

/// Whether two vectors are within 1e-5 of each other, value by value.
fn close(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
}

/// A face of `frame` (its sample's number too) at `rect`, of `score`, its quality its score, its
/// embedding along the first axis.
fn face(frame: i64, rect: [f32; 4], score: f32) -> Found {
    Found {
        frame,
        rect,
        score,
        quality: score,
        embedding: axis(0),
    }
}

/// The frames of each track.
fn frames_of(tracks: &[FaceTrack]) -> Vec<Vec<i64>> {
    tracks
        .iter()
        .map(|track| track.samples.iter().map(|sample| sample.frame).collect())
        .collect()
}

/// A person of the project.
fn person(id: &str, name: &str) -> Person {
    Person {
        id: id.to_owned(),
        name: name.to_owned(),
        role: String::new(),
    }
}

/// A track of one sample, numbered `number`, of `embedding`, `person`'s or nobody's.
fn track(number: u32, embedding: Vec<f32>, person: Option<&str>, manual: bool) -> FaceTrack {
    FaceTrack {
        track: number,
        samples: vec![FaceSample {
            frame: i64::from(number),
            rect: [0.1, 0.1, 0.2, 0.2],
            score: 0.9,
        }],
        best: 0,
        embedding,
        person: person.map(str::to_owned),
        manual,
    }
}

/// The faces of one media, of identity `d1`, at 25 frames a second.
fn entry(tracks: Vec<FaceTrack>) -> MediaFaces {
    MediaFaces {
        media: "d1".to_owned(),
        rate: Rate { num: 25, den: 1 },
        tracks,
    }
}

/// A library of the tracks of one media and of the clusters `people`.
fn library(tracks: Vec<FaceTrack>, people: Vec<FaceCluster>) -> Faces {
    Faces {
        version: 1,
        kind: "faces".to_owned(),
        model: "yunet/1+sface/1".to_owned(),
        media: vec![entry(tracks)],
        people,
    }
}

/// The cluster of `person` at `centroid`.
fn cluster_at(person: &str, centroid: Vec<f32>) -> FaceCluster {
    FaceCluster {
        person: person.to_owned(),
        centroid,
    }
}

/// Names a new person by the axis that its centroid lies most along, moved on by the tries.
fn by_axis(centroid: &[f32], attempt: u32) -> Id {
    let most = centroid
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(index, _)| index);
    format!("pe-{:08x}", most + attempt as usize)
}

/// The person of each track of the first media.
fn persons(faces: &Faces) -> Vec<Option<String>> {
    faces.media[0]
        .tracks
        .iter()
        .map(|track| track.person.clone())
        .collect()
}

#[test]
fn two_faces_that_cross_keep_their_own_tracks() {
    let mut tracker = Tracker::new();
    for sample in 0..10_i64 {
        let step = sample as f32 * 0.04;
        let rightward = Found {
            embedding: axis(0),
            ..face(sample, [0.2 + step, 0.4, 0.1, 0.1], 0.9)
        };
        let leftward = Found {
            embedding: axis(1),
            ..face(sample, [0.56 - step, 0.4, 0.1, 0.1], 0.9)
        };
        tracker.push(sample, vec![leftward, rightward]);
    }
    let tracks = tracker.finish();
    assert_eq!(frames_of(&tracks), vec![(0..10).collect::<Vec<i64>>(); 2]);
    let xs = |track: &FaceTrack| -> Vec<f32> {
        track.samples.iter().map(|sample| sample.rect[0]).collect()
    };
    assert!(xs(&tracks[0]).windows(2).all(|pair| pair[1] < pair[0]));
    assert!(xs(&tracks[1]).windows(2).all(|pair| pair[1] > pair[0]));
    assert!(close(&tracks[0].embedding, &axis(1)));
    assert!(close(&tracks[1].embedding, &axis(0)));
}

#[test]
fn a_track_goes_on_over_two_missed_samples_and_another_begins_after_three() {
    let mut tracker = Tracker::new();
    let still = [0.3, 0.3, 0.2, 0.2];
    for sample in [0, 1, 4, 8] {
        tracker.push(sample, vec![face(sample, still, 0.9)]);
    }
    assert_eq!(frames_of(&tracker.finish()), vec![vec![0, 1, 4], vec![8]]);
}

#[test]
fn a_less_sure_face_goes_on_a_track_but_begins_none() {
    let mut tracker = Tracker::new();
    let rect = [0.3, 0.3, 0.2, 0.2];
    let elsewhere = [0.7, 0.6, 0.2, 0.2];
    tracker.push(0, vec![face(0, rect, 0.9)]);
    tracker.push(1, vec![face(1, elsewhere, 0.5), face(1, rect, 0.5)]);
    tracker.push(2, vec![face(2, rect, 0.3)]);
    assert_eq!(frames_of(&tracker.finish()), vec![vec![0, 1]]);
}

#[test]
fn a_sure_face_is_matched_before_a_less_sure_one_that_fits_better() {
    let mut tracker = Tracker::new();
    let rect = [0.3, 0.3, 0.2, 0.2];
    let beside = [0.35, 0.3, 0.2, 0.2];
    tracker.push(0, vec![face(0, rect, 0.9)]);
    tracker.push(1, vec![face(1, rect, 0.5), face(1, beside, 0.8)]);
    let tracks = tracker.finish();
    assert_eq!(frames_of(&tracks), vec![vec![0, 1]]);
    assert_eq!(tracks[0].samples[1].rect, beside);
}

#[test]
fn a_sure_face_that_no_track_takes_begins_one() {
    let mut tracker = Tracker::new();
    tracker.push(0, vec![face(0, [0.1, 0.1, 0.2, 0.2], 0.9)]);
    tracker.push(1, vec![face(1, [0.6, 0.6, 0.2, 0.2], 0.7)]);
    let tracks = tracker.finish();
    assert_eq!(frames_of(&tracks), vec![vec![0], vec![1]]);
    assert_eq!(
        tracks.iter().map(|track| track.track).collect::<Vec<u32>>(),
        [0, 1]
    );
}

#[test]
fn a_track_shows_its_best_face_and_is_known_by_the_mean_of_its_five_best() {
    let qualities = [0.1, 0.9, 0.5, 0.8, 0.2, 0.7, 0.6];
    let faces: Vec<Found> = (0_i64..)
        .zip(qualities)
        .map(|(frame, quality)| Found {
            quality,
            embedding: if quality >= 0.5 { axis(0) } else { axis(1) },
            ..face(frame, [0.2, 0.2, 0.3, 0.3], 0.9)
        })
        .collect();
    let track = track_of(3, &faces);
    assert_eq!(track.track, 3);
    assert_eq!(track.best, 1);
    assert_eq!(track.samples.len(), 7);
    assert_eq!(track.samples[4].frame, 4);
    assert!(close(&track.embedding, &axis(0)));
    assert_eq!(track.person, None);
    assert!(!track.manual);
}

#[test]
fn a_best_face_without_an_embedding_is_passed_over_for_the_next_best() {
    let faces: Vec<Found> = [(0.9, Vec::new()), (0.8, axis(2)), (0.1, axis(3))]
        .into_iter()
        .zip(0_i64..)
        .map(|((quality, embedding), frame)| Found {
            quality,
            embedding,
            ..face(frame, [0.2, 0.2, 0.3, 0.3], 0.9)
        })
        .collect();
    let track = track_of(0, &faces);
    assert_eq!(track.best, 0);
    assert!(close(
        &track.embedding,
        &between(2, 3, std::f32::consts::FRAC_PI_4)
    ));
    let none = track_of(
        1,
        &[face(0, [0.2, 0.2, 0.3, 0.3], 0.9)].map(|found| Found {
            embedding: Vec::new(),
            ..found
        }),
    );
    assert_eq!(none.embedding, [] as [f32; 0]);
}

#[test]
fn a_crop_of_one_grey_is_not_sharp_and_a_fine_checker_is() {
    let side = CROP;
    let grey = vec![0.5; side * side];
    assert!(sharpness(&grey, side).abs() < 1e-6);
    let checker: Vec<f32> = (0..side * side)
        .map(|at| {
            if (at / side + at % side).is_multiple_of(2) {
                1.0
            } else {
                0.0
            }
        })
        .collect();
    assert!(sharpness(&checker, side) > 0.99);
    assert!(sharpness(&checker[..side], side).abs() < 1e-6);
    assert!(sharpness(&[1.0, 0.0, 1.0, 0.0], 2).abs() < 1e-6);
}

#[test]
fn a_face_that_looks_ahead_is_more_frontal_than_one_turned_aside() {
    assert!((frontality([30.0, 40.0], [70.0, 40.0], 100.0) - 0.4).abs() < 1e-6);
    assert!((frontality([45.0, 40.0], [55.0, 40.0], 100.0) - 0.1).abs() < 1e-6);
    assert!(frontality([30.0, 40.0], [70.0, 40.0], 0.0).abs() < 1e-6);
    assert!((quality(0.9, 0.5, 0.4) - 0.18).abs() < 1e-6);
    assert!(quality(2.0, f32::NAN, 0.5).abs() < 1e-6);
}

#[test]
fn boxes_overlap_by_what_they_share_over_what_both_cover() {
    let rect = [0.2, 0.2, 0.2, 0.2];
    assert!((iou(rect, rect) - 1.0).abs() < 1e-6);
    assert!(iou(rect, [0.5, 0.5, 0.2, 0.2]).abs() < 1e-6);
    assert!((iou(rect, [0.3, 0.2, 0.2, 0.2]) - 1.0 / 3.0).abs() < 1e-6);
}

#[test]
fn tracks_go_to_the_person_whose_centroid_is_near_enough_and_the_rest_to_new_people() {
    let mut faces = library(
        vec![
            track(0, axis(0), None, false),
            track(1, between(0, 1, 0.3), None, false),
            track(2, axis(5), None, false),
        ],
        vec![cluster_at("pe-ada", axis(0))],
    );
    let people = cluster(&mut faces, &[person("pe-ada", "Ada")], &by_axis);
    assert_eq!(people, [person("pe-ada", "Ada"), person("pe-00000005", "")]);
    assert_eq!(
        persons(&faces),
        [
            Some("pe-ada".to_owned()),
            Some("pe-ada".to_owned()),
            Some("pe-00000005".to_owned())
        ]
    );
    let ada = &faces.people[0];
    assert_eq!(ada.person, "pe-ada");
    assert!(close(&ada.centroid, &between(0, 1, 0.15)));
    assert!(close(&faces.people[1].centroid, &axis(5)));
}

#[test]
fn tracks_near_nobody_are_gathered_into_new_unnamed_people_in_the_order_found() {
    let mut faces = library(
        vec![
            track(0, axis(4), None, false),
            track(1, axis(2), None, false),
            track(2, between(2, 3, 0.2), None, false),
        ],
        Vec::new(),
    );
    let people = cluster(&mut faces, &[], &by_axis);
    assert_eq!(
        people,
        [person("pe-00000004", ""), person("pe-00000002", "")]
    );
    assert_eq!(
        persons(&faces),
        [
            Some("pe-00000004".to_owned()),
            Some("pe-00000002".to_owned()),
            Some("pe-00000002".to_owned())
        ]
    );
}

#[test]
fn tracks_assigned_by_hand_keep_their_person_and_untagged_ones_stay_nobody_s() {
    let mut faces = library(
        vec![
            track(0, axis(0), Some("pe-bo"), true),
            track(1, axis(0), None, true),
            track(2, axis(0), None, false),
        ],
        vec![cluster_at("pe-ada", axis(0)), cluster_at("pe-bo", axis(7))],
    );
    let people = cluster(
        &mut faces,
        &[person("pe-ada", "Ada"), person("pe-bo", "Bo")],
        &by_axis,
    );
    assert_eq!(people, [person("pe-ada", "Ada"), person("pe-bo", "Bo")]);
    assert_eq!(
        persons(&faces),
        [Some("pe-bo".to_owned()), None, Some("pe-ada".to_owned())]
    );
    assert!(faces.media[0].tracks[0].manual);
    assert!(faces.media[0].tracks[1].manual);
    assert!(!faces.media[0].tracks[2].manual);
}

#[test]
fn an_unnamed_person_left_without_tracks_is_let_go_and_a_named_one_keeps_its_cluster() {
    let mut faces = library(
        vec![track(0, axis(3), Some("pe-gone"), true)],
        vec![
            cluster_at("pe-ada", axis(0)),
            cluster_at("pe-left", axis(1)),
        ],
    );
    let people = settle(
        &mut faces,
        &[
            person("pe-ada", "Ada"),
            person("pe-left", ""),
            Person {
                role: "Host".to_owned(),
                ..person("pe-host", "")
            },
        ],
    );
    assert_eq!(
        people,
        [
            person("pe-ada", "Ada"),
            Person {
                role: "Host".to_owned(),
                ..person("pe-host", "")
            }
        ]
    );
    assert_eq!(faces.people, [cluster_at("pe-ada", axis(0))]);
    assert_eq!(persons(&faces), [None]);
    assert!(faces.media[0].tracks[0].manual);
}

#[test]
fn a_new_person_whose_id_is_taken_is_named_again() {
    let mut faces = library(vec![track(0, axis(5), None, false)], Vec::new());
    let people = cluster(&mut faces, &[person("pe-00000005", "Taken")], &by_axis);
    assert_eq!(
        people,
        [person("pe-00000005", "Taken"), person("pe-00000006", "")]
    );
    assert_eq!(persons(&faces), [Some("pe-00000006".to_owned())]);
}

#[test]
fn a_media_names_its_named_people_only_in_the_order_of_the_project() {
    let faces = library(
        vec![
            track(0, axis(0), Some("pe-ada"), false),
            track(1, axis(1), Some("pe-new"), false),
            track(2, axis(2), Some("pe-bo"), true),
            track(3, axis(0), Some("pe-ada"), false),
        ],
        Vec::new(),
    );
    let people = [
        person("pe-bo", "Bo"),
        person("pe-new", ""),
        person("pe-ada", "Ada"),
    ];
    assert_eq!(
        named_in(&faces, &people, "d1"),
        ["pe-bo".to_owned(), "pe-ada".to_owned()]
    );
    assert_eq!(named_in(&faces, &people, "d2"), [] as [Id; 0]);
}

#[test]
fn what_was_assigned_by_hand_outlives_an_analysis_made_again() {
    let at = |frame: i64, x: f32| FaceSample {
        frame,
        rect: [x, 0.2, 0.2, 0.2],
        score: 0.9,
    };
    let old = entry(vec![FaceTrack {
        samples: vec![at(0, 0.1), at(13, 0.1), at(25, 0.1)],
        ..track(0, axis(0), Some("pe-bo"), true)
    }]);
    let mut made = entry(vec![
        FaceTrack {
            samples: vec![at(0, 0.1), at(13, 0.12), at(25, 0.1), at(38, 0.1)],
            ..track(0, axis(0), None, false)
        },
        FaceTrack {
            samples: vec![at(0, 0.6), at(13, 0.6)],
            ..track(1, axis(1), None, false)
        },
    ]);
    carry_manual(&old, &mut made);
    assert_eq!(made.tracks[0].person.as_deref(), Some("pe-bo"));
    assert!(made.tracks[0].manual);
    assert_eq!(made.tracks[1].person, None);
    assert!(!made.tracks[1].manual);
}

#[test]
fn the_faces_of_a_media_replace_its_own_and_go_after_those_of_others() {
    let mut faces = library(vec![track(0, axis(0), None, false)], Vec::new());
    replace(&mut faces, entry(vec![track(4, axis(4), None, false)]));
    assert_eq!(faces.media.len(), 1);
    assert_eq!(faces.media[0].tracks[0].track, 4);
    replace(
        &mut faces,
        MediaFaces {
            media: "d2".to_owned(),
            ..entry(Vec::new())
        },
    );
    assert_eq!(
        faces
            .media
            .iter()
            .map(|media| media.media.as_str())
            .collect::<Vec<&str>>(),
        ["d1", "d2"]
    );
}
