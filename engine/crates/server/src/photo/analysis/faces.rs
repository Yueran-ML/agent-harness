//! The faces of a picture (spec §13.2.2): `BlazeFace` on the whole picture at the level whose
//! long side is nearest 2048, then on its tiles of 2 × 2 and 4 × 4 (and 8 × 8 where the picture
//! is longer than 8000 pixels at its full size) overlapping by a quarter, the boxes of all of them
//! taken into the picture and made one where they overlap ([`merged`]); then, of each face that
//! scores at least 0.5, the mesh of its 478 points, found twice on a part of the picture about it
//! at the finest level where it is at most 512 pixels wide (a presence below 0.5 leaves it out);
//! its pose estimated from the mesh ([`pose`]); and the faces named by their width, the widest
//! first, the subjects being those at least 0.4 times as wide as the widest ([`named`]).
//!
//! Every point and rectangle of a face is in pixels of the picture as it is stored; its pose is
//! of the face as it is shown, upright.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "the boxes of the models are of f32 and the picture's of f64; counts of faces are \
              small"
)]

use columbina_infer::models::{blazeface, face_mesh, FaceBox, Mesh};
use columbina_model::photo_analysis::{mesh, Face};

use super::detect::{self, Pictures, Seen};
use super::{Failed, Runs, Steps, FACES, FACE_DETECTOR, FACE_MESH};

/// How much neighbouring tiles overlap, as a share of a tile's side.
pub const OVERLAP: f32 = 0.25;

/// The share of their union that two boxes of one face have in common at least.
pub const IOU: f64 = 0.3;

/// The least score of a face that is kept.
pub const LEAST_SCORE: f64 = 0.5;

/// How wide a subject is at least, as a share of the widest face.
pub const SUBJECT: f64 = 0.4;

/// The share of their union that the meshes of two faces have in common beyond which they are
/// taken for one face, the one of the better score kept.
pub const SAME_FACE: f64 = 0.5;

/// How far the part of the picture that a mesh is found on reaches from the middle of its face,
/// as a share of the longer side of its box: room for the crop of the mesh (1.5 times the box,
/// turned) and for its second pass.
const REACH: f64 = 1.3;

/// The points of a mesh: 468 of the face and 10 of the irises.
const MESH_POINTS: usize = 478;

/// How far in front of the line from point 234 to point 454 the tip of the nose is, as a share of
/// the face's width (an estimate of the average face): what turns the tip's offset along that line
/// into the angle of the face's yaw.
const NOSE_DEPTH: f64 = 0.5;

/// Where the tip of the nose lies on the line from the top of the forehead (10) to the chin (152)
/// of a face that looks straight ahead, as a share of the way (an estimate of the average face).
const LEVEL_NOSE: f64 = 0.6;

/// How far in front of the line from the forehead to the chin the tip of the nose is, as a share
/// of that line's length (an estimate of the average face).
const NOSE_DEPTH_DOWN: f64 = 0.4;

/// A face that the detector found, in pixels of the picture: its box (x, y, width, height), its
/// score, and its six points (the eyes on the viewer's left and right, the tip of the nose, the
/// middle of the mouth, the ears on the viewer's left and right).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub rect: [f64; 4],
    pub score: f64,
    pub points: [[f64; 2]; 6],
}

/// The faces of the picture that `pictures` reads, named by their width ([`named`]).
///
/// # Errors
/// A picture cannot be drawn (`picture`), a model cannot run (`model`), or the job is cancelled
/// (`cancelled`).
pub fn faces(
    pictures: &dyn Pictures,
    runs: &Runs<'_>,
    steps: &mut Steps<'_>,
) -> Result<Vec<Face>, Failed> {
    let size = pictures.size();
    let seen = pictures.whole(detect::FACES_LONG)?;
    let grids = detect::grids(size);
    let mut found = Vec::new();
    for (done, &grid) in grids.iter().enumerate() {
        steps.at(FACES, share(done, grids.len(), 0.0, 0.25))?;
        let boxes = if grid <= 1 {
            blazeface::detect(&seen.plane, runs.faces)
        } else {
            blazeface::detect_tiled(&seen.plane, runs.faces, grid, OVERLAP)
        }
        .map_err(|error| Failed::of_model(FACE_DETECTOR.id, &error))?;
        found.extend(boxes.iter().map(|face| found_in(&seen, face)));
    }
    let found: Vec<Found> = merged(found)
        .into_iter()
        .filter(|face| face.score >= LEAST_SCORE)
        .collect();
    let mut faces = Vec::with_capacity(found.len());
    for (done, face) in found.iter().enumerate() {
        steps.at(FACES, share(done, found.len(), 0.25, 0.5))?;
        if let Some(made) = meshed(pictures, face, runs)? {
            faces.push(made);
        }
    }
    Ok(named(distinct(faces)))
}

/// The share of the progress of `done` steps of `count`, between `from` and `to`.
fn share(done: usize, count: usize, from: f64, to: f64) -> f64 {
    if count == 0 {
        return to;
    }
    from + (to - from) * done as f64 / count as f64
}

/// A face that the detector found on `seen`, taken into the pixels of the picture.
#[must_use]
pub fn found_in(seen: &Seen, face: &FaceBox) -> Found {
    Found {
        rect: seen.rect_in_picture(face.rect),
        score: f64::from(face.score),
        points: face.points.map(|[x, y]| {
            let (across, down) = seen.picture_of(x, y);
            [across, down]
        }),
    }
}

/// The share of their union that the rectangles `a` and `b` (x, y, width, height) have in
/// common; 0 where their union is nothing.
#[must_use]
pub fn iou(a: [f64; 4], b: [f64; 4]) -> f64 {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    let common = (x1 - x0).max(0.0) * (y1 - y0).max(0.0);
    let union = a[2] * a[3] + b[2] * b[3] - common;
    if union > 0.0 {
        common / union
    } else {
        0.0
    }
}

/// `found` made one list, the best first: of the best of those left, it and every face whose box
/// has more than [`IOU`] in common with it made one, their boxes and points the means of theirs
/// weighed by their scores, its score the best one's (the weighted suppression of `MediaPipe`).
/// Faces of a score or a box that is not a number are left out.
#[must_use]
pub fn merged(mut found: Vec<Found>) -> Vec<Found> {
    found.retain(|face| face.score.is_finite() && face.rect.iter().all(|value| value.is_finite()));
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept = Vec::new();
    let mut left = found;
    while let Some(top) = left.first().copied() {
        let mut near = vec![top];
        let mut far = Vec::new();
        for face in left.into_iter().skip(1) {
            if iou(top.rect, face.rect) > IOU {
                near.push(face);
            } else {
                far.push(face);
            }
        }
        kept.push(weighted(top, &near));
        left = far;
    }
    kept
}

/// The faces of `near` made one: their boxes and points weighed by their scores, the score of
/// `top`.
fn weighted(top: Found, near: &[Found]) -> Found {
    let total: f64 = near.iter().map(|face| face.score).sum();
    if !total.is_finite() || total <= 0.0 {
        return top;
    }
    let mut rect = [0.0; 4];
    let mut points = [[0.0; 2]; 6];
    for face in near {
        let weight = face.score / total;
        for (sum, value) in rect.iter_mut().zip(face.rect) {
            *sum += weight * value;
        }
        for (sum, point) in points.iter_mut().zip(face.points) {
            sum[0] += weight * point[0];
            sum[1] += weight * point[1];
        }
    }
    Found {
        rect,
        score: top.score,
        points,
    }
}

/// The face that `face` is, with its mesh found on a part of the picture about it; none where no
/// part of the picture is about it or the mesh finds no face there.
fn meshed(pictures: &dyn Pictures, face: &Found, runs: &Runs<'_>) -> Result<Option<Face>, Failed> {
    let side = face.rect[2].max(face.rect[3]);
    let Some(rect) = detect::around(face.rect, REACH, pictures.size()) else {
        return Ok(None);
    };
    let seen = pictures.part(rect, detect::mesh_scale(side))?;
    let Some(given) = boxed(face, &seen) else {
        return Ok(None);
    };
    let mesh = face_mesh::landmarks(&seen.plane, &given, runs.mesh)
        .map_err(|error| Failed::of_model(FACE_MESH.id, &error))?;
    Ok(mesh.and_then(|mesh| face_of(face, &mesh, &seen)))
}

/// `face` as a box of the detector in the pixels of `seen`; none where `seen` has no map back.
fn boxed(face: &Found, seen: &Seen) -> Option<FaceBox> {
    let from = seen.picture_to_plane()?;
    let [x, y, width, height] = face.rect;
    let rect = detect::bounds(
        [
            (x, y),
            (x + width, y),
            (x, y + height),
            (x + width, y + height),
        ]
        .map(|corner| from.apply(corner)),
    );
    Some(FaceBox {
        rect: rect.map(|value| value as f32),
        score: face.score as f32,
        points: face.points.map(|[across, down]| {
            let (x, y) = from.apply((across, down));
            [x as f32, y as f32]
        }),
    })
}

/// The face of `found` whose mesh is `mesh`, found on `seen`: its points taken into the picture
/// (the depth scaled as the plane is), its pose, width and rectangle (the bounds of its points);
/// not yet named. None where the mesh is not of 478 points of numbers.
#[must_use]
pub fn face_of(found: &Found, mesh: &Mesh, seen: &Seen) -> Option<Face> {
    if mesh.points.len() < MESH_POINTS {
        return None;
    }
    let depth = seen.scale();
    let landmarks: Vec<[f64; 3]> = mesh
        .points
        .iter()
        .take(MESH_POINTS)
        .map(|&[x, y, z]| {
            let (across, down) = seen.picture_of(x, y);
            [across, down, f64::from(z) * depth]
        })
        .collect();
    if landmarks.iter().flatten().any(|value| !value.is_finite()) {
        return None;
    }
    let (yaw, pitch, roll) = pose(&mesh.points);
    let width = distance(landmarks[mesh::RIGHT_SIDE], landmarks[mesh::LEFT_SIDE]);
    let rect = detect::bounds(landmarks.iter().map(|point| (point[0], point[1])));
    Some(Face {
        id: String::new(),
        score: found.score,
        presence: f64::from(mesh.presence).clamp(0.0, 1.0),
        rect,
        landmarks,
        yaw,
        pitch,
        roll,
        width,
        subject: false,
    })
}

/// The distance between two points, across the picture (their depth left out).
fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The pose of a face from the points of its mesh on an upright picture of one scale each way:
/// its yaw, pitch and roll in degrees (spec §13.2.2). The yaw is from where the tip of the nose
/// (1) lies between the sides of the face (234 and 454), positive where the face is turned
/// towards its left (the viewer's right); the pitch from where it lies between the top of the
/// forehead (10) and the chin (152), positive where the face is turned up; the roll is the angle
/// of the line from the outer corner of the right eye (33) to that of the left eye (263),
/// positive where it falls to the viewer's right. Estimates of an average face; 0 where the
/// points do not tell.
#[must_use]
pub fn pose(points: &[[f32; 3]]) -> (f64, f64, f64) {
    let at = |index: usize| {
        points.get(index).map_or((0.0, 0.0), |point| {
            (f64::from(point[0]), f64::from(point[1]))
        })
    };
    let tip = at(mesh::NOSE_TIP);
    let across = along(at(mesh::RIGHT_SIDE), at(mesh::LEFT_SIDE), tip);
    let yaw = ((across - 0.5) / NOSE_DEPTH).atan().to_degrees();
    let down = along(at(mesh::FOREHEAD), at(mesh::CHIN), tip);
    let pitch = ((LEVEL_NOSE - down) / NOSE_DEPTH_DOWN).atan().to_degrees();
    let (right, left) = (at(mesh::RIGHT_EYE[0]), at(mesh::LEFT_EYE[0]));
    // Of two points in one place, atan2(0, 0) is 0.
    let roll = (left.1 - right.1).atan2(left.0 - right.0).to_degrees();
    (finite(yaw), finite(pitch), finite(roll))
}

/// Where `point` lies along the line from `from` to `to`, as a share of the way (its projection
/// on the line); ½ where the line is of no length.
fn along(from: (f64, f64), to: (f64, f64), point: (f64, f64)) -> f64 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = dx * dx + dy * dy;
    if !length.is_finite() || length <= f64::EPSILON {
        return 0.5;
    }
    ((point.0 - from.0) * dx + (point.1 - from.1) * dy) / length
}

/// `value`, or 0 where it is not a number.
fn finite(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// `faces` with every face whose mesh has more than [`SAME_FACE`] of their union in common with
/// one of a better score left out: one face that two boxes of the detector were left apart for.
#[must_use]
pub fn distinct(mut faces: Vec<Face>) -> Vec<Face> {
    faces.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Face> = Vec::with_capacity(faces.len());
    for face in faces {
        if kept
            .iter()
            .all(|other| iou(other.rect, face.rect) <= SAME_FACE)
        {
            kept.push(face);
        }
    }
    kept
}

/// `faces` sorted by their width, the widest first, named `f1`, `f2`, … so, the subjects being
/// those at least [`SUBJECT`] times as wide as the widest.
#[must_use]
pub fn named(mut faces: Vec<Face>) -> Vec<Face> {
    faces.sort_by(|a, b| b.width.total_cmp(&a.width));
    let widest = faces.first().map_or(0.0, |face| face.width);
    for (index, face) in faces.iter_mut().enumerate() {
        face.id = format!("f{}", index + 1);
        face.subject = face.width >= SUBJECT * widest;
    }
    faces
}
