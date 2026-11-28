//! The people of a picture (spec §13.2.3): the pose detector and its landmarks on the picture at
//! the level whose long side is nearest 1024, each person with the 33 points of its body and the
//! mask that the landmarks give, its points taken into the pixels of the picture as it is stored
//! and its mask made the corner samples of the cells of 4 pixels of the picture (an `r8` set once
//! it is stored, `super::cache`); the people named `b1`, `b2`, … by the area of their
//! rectangles, the largest first.

use columbina_infer::models::{pose, Pose};
use columbina_model::layers::Affine;
use columbina_model::photo_analysis::Person;
use columbina_pixels::Plane;

use super::detect::{self, Seen};
use super::{Failed, Runs, POSE_DETECTOR};

/// A person found: what an analysis says of it, its mask still to be stored (`mask` none), and
/// that mask as the corner samples of the cells of the picture, 0..255 (none where the pose gave
/// none).
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub person: Person,
    pub mask: Option<Plane<u8>>,
}

/// The people of `seen`, a picture of `picture` pixels (as it is stored) as the models see it,
/// named by their area.
///
/// # Errors
/// A model of the pose cannot run (`model`), or its run is cancelled (`cancelled`).
pub fn people(seen: &Seen, picture: (u32, u32), runs: &Runs<'_>) -> Result<Vec<Found>, Failed> {
    let poses = pose::people(&seen.plane, runs.pose_detector, runs.pose_landmarks)
        .map_err(|error| Failed::of_model(POSE_DETECTOR.id, &error))?;
    let from = seen.picture_to_plane();
    let grid = detect::grid(picture);
    let mut found: Vec<Found> = poses
        .iter()
        .map(|pose| found_of(pose, seen, from.as_ref(), grid))
        .collect();
    found.sort_by(|a, b| area(&b.person).total_cmp(&area(&a.person)));
    for (index, person) in found.iter_mut().enumerate() {
        person.person.id = format!("b{}", index + 1);
    }
    Ok(found)
}

/// The person that `pose` (found on `seen`) is, in pixels of the picture, not yet named; its
/// mask read at the corner samples of the cells (`grid` of them), where `from` takes the
/// picture's pixels to those of `seen`.
fn found_of(pose: &Pose, seen: &Seen, from: Option<&Affine>, grid: (u32, u32)) -> Found {
    let keypoints = pose
        .keypoints
        .iter()
        .map(|&[x, y, visibility, presence]| {
            let (across, down) = seen.picture_of(x, y);
            [
                finite(across),
                finite(down),
                finite(f64::from(visibility)).clamp(0.0, 1.0),
                finite(f64::from(presence)).clamp(0.0, 1.0),
            ]
        })
        .collect();
    let mask = pose
        .mask
        .as_ref()
        .zip(from)
        .map(|(plane, from)| detect::bytes(&detect::on_grid(plane, from, grid)));
    Found {
        person: Person {
            id: String::new(),
            score: finite(f64::from(pose.score)).clamp(0.0, 1.0),
            rect: seen.rect_in_picture(pose.rect),
            keypoints,
            mask: None,
        },
        mask,
    }
}

/// The area of the rectangle of a person, in pixels of the picture.
#[must_use]
pub fn area(person: &Person) -> f64 {
    person.rect[2] * person.rect[3]
}

/// `value`, or 0 where it is not a number.
fn finite(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}
