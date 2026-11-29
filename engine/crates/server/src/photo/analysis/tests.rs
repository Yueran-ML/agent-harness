//! The analysis of the picture of a photo, held to what it is: faces painted on a picture that is
//! stored turned are found through the tiles at their places in the picture as it is stored,
//! named by their width, the narrow one no subject; an analysis is stored by the key of its
//! picture, its masks first, and another version of that picture takes it; a change of the lens
//! gives another key and wants the photo analysed again, one job per photo and key at a time, and
//! none where the pixel store takes no writes; a pasted beauty layer is wanted and takes its
//! analysis as no step, a locked one too; an analysis of the same picture is kept unless forced;
//! `photo.analysis` answers in output pixels with the band of each person; the outlines are the
//! ovals of the faces.
//!
//! Every model is a fake here, and nothing runs ONNX Runtime: `BlazeFace` finds the white regions
//! of what it is given that do not touch the edge of the picture inside its letterbox (a face cut
//! by the edge of a tile is not one), the mesh puts its points on the bounds of the white region
//! of its crop, the pose finds no one and every part is the background.
//!
//! # Bounds guessed (to be checked at the first run)
//!
//! | bound | value | what it holds |
//! |---|---|---|
//! | [`PLACED`] | 6 pixels | a face's rectangle and width from those painted |

#![allow(
    clippy::needless_pass_by_value,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the fakes take their inputs as a run of a model does, and count pixels in floats"
)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use columbina_infer::{Cancel, InferError, Input, Output, OutputData};
use columbina_model::beauty::{Beauty, Reshape, Style};
use columbina_model::grade::Composite;
use columbina_model::layers::{Affine, Hash, Layer, LayerContent};
use columbina_model::lens::Lens;
use columbina_model::photo_analysis::{mesh, pose, Analysis, Face, Person, ANALYSIS_VERSION};
use columbina_model::{Frame, History, Look, Op, Project};
use columbina_pixels::{Digest, Format, PixelsError, Plane, Rect, Store};
use serde_json::{json, Value};

use super::cache::{self, Made};
use super::detect::{self, Pictures, Seen};
use super::{
    after, analyse, answer, faces, filled, needed, outcome, outlines, people, wanted, Runs, Steps,
};
use crate::photo::geometry::Dihedral;
use crate::photo::jobs::Jobs;
use crate::photo::store::analysis_key;
use crate::photo::Hooks;
use crate::rpc::Fault;

/// How far a face's rectangle and width may be from those painted, in pixels of the picture (a
/// guess: the letterboxes, the tiles and the crops of the mesh each resample the picture).
const PLACED: f64 = 6.0;

/// The cells of the anchors of the fake `BlazeFace`, each way, on its square.
const FACE_CELLS: usize = 48;

/// The anchors of the pose detector.
const POSE_ANCHORS: usize = 2254;

/// The points of a mesh.
const MESH_POINTS: usize = 478;

/// A picture made for the tests: grey, with white rectangles (the faces) at their places in the
/// picture as it is stored, put upright by `upright`; drawn whole at a level, or a part at a
/// scale, as the engine's background is.
struct Painted {
    size: (u32, u32),
    upright: Dihedral,
    faces: Vec<[f64; 4]>,
}

impl Painted {
    /// The colour of the picture at a point of it as it is stored.
    fn value(&self, (x, y): (f64, f64)) -> [f32; 3] {
        let white = self.faces.iter().any(|face| {
            x >= face[0] && x < face[0] + face[2] && y >= face[1] && y < face[1] + face[3]
        });
        if white {
            [1.0; 3]
        } else {
            [0.5; 3]
        }
    }

    fn upright_size(&self) -> (f64, f64) {
        let (width, height) = self.upright.size(self.size);
        (f64::from(width), f64::from(height))
    }

    /// The point of the picture as it is stored that a point of the upright picture is.
    fn stored(&self, point: (f64, f64)) -> (f64, f64) {
        self.upright.inverse().apply(point, self.upright_size())
    }

    /// `size` pixels of the upright picture from `origin` (upright pixels) at `scale`, and the map
    /// from them to the picture as it is stored.
    fn drawn(&self, origin: (f64, f64), scale: f64, size: (u32, u32)) -> Seen {
        let mut plane = Plane::new(size.0, size.1, [0.0; 3]);
        for v in 0..size.1 {
            for u in 0..size.0 {
                let shown = (
                    origin.0 + (f64::from(u) + 0.5) / scale,
                    origin.1 + (f64::from(v) + 0.5) / scale,
                );
                *plane.at_mut(u, v) = self.value(self.stored(shown));
            }
        }
        let map = |u: f64, v: f64| self.stored((origin.0 + u / scale, origin.1 + v / scale));
        let (at, across, down) = (map(0.0, 0.0), map(1.0, 0.0), map(0.0, 1.0));
        Seen {
            plane,
            to_picture: Affine([
                across.0 - at.0,
                across.1 - at.1,
                down.0 - at.0,
                down.1 - at.1,
                at.0,
                at.1,
            ]),
        }
    }
}

impl Pictures for Painted {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn upright(&self) -> Dihedral {
        self.upright
    }

    fn whole(&self, long: u32) -> Result<Seen, Fault> {
        let mut level = 0;
        while self.size.0.max(self.size.1).div_ceil(1_u32 << level) > long.max(1) && level < 16 {
            level += 1;
        }
        let stored = (
            self.size.0.div_ceil(1_u32 << level),
            self.size.1.div_ceil(1_u32 << level),
        );
        let scale = 1.0 / f64::from(1_u32 << level);
        Ok(self.drawn((0.0, 0.0), scale, self.upright.size(stored)))
    }

    fn part(&self, rect: Rect, scale: f64) -> Result<Seen, Fault> {
        let size = (f64::from(self.size.0), f64::from(self.size.1));
        let corners = [
            (rect.x0, rect.y0),
            (rect.x1, rect.y0),
            (rect.x0, rect.y1),
            (rect.x1, rect.y1),
        ]
        .map(|(x, y)| self.upright.apply((x as f64, y as f64), size));
        let [x, y, width, height] = detect::bounds(corners);
        let pixels = (
            (width * scale).ceil().max(1.0) as u32,
            (height * scale).ceil().max(1.0) as u32,
        );
        Ok(self.drawn((x, y), scale, pixels))
    }
}

fn output(name: &str, shape: &[i64], values: Vec<f32>) -> Output {
    Output {
        name: name.to_owned(),
        shape: shape.to_vec(),
        data: OutputData::F32(values),
    }
}

/// The samples of the one input of a run, a square of RGB, and its side.
fn square(inputs: &[Input]) -> Result<(&[f32], usize), InferError> {
    match inputs {
        [Input::F32 { shape, data }]
            if shape.len() == 4 && shape[1] == shape[2] && shape[3] == 3 =>
        {
            Ok((data.as_slice(), shape[1]))
        }
        _ => Err(InferError::Run("a fake takes one square of RGB".to_owned())),
    }
}

/// `bounds` (x0, y0, x1, y1, the ends left out) grown to hold the pixel (x, y).
fn grow(bounds: &mut [usize; 4], x: usize, y: usize) {
    bounds[0] = bounds[0].min(x);
    bounds[1] = bounds[1].min(y);
    bounds[2] = bounds[2].max(x + 1);
    bounds[3] = bounds[3].max(y + 1);
}

/// The bounds (x0, y0, x1, y1, the ends left out) of the 4-connected regions of a square of RGB
/// of `side` pixels whose red is above `white`, but those that touch the bounds of where the red
/// is above `inside` (the picture inside its letterbox).
fn regions(pixels: &[f32], side: usize, white: f32, inside: f32) -> Vec<[usize; 4]> {
    let red = |index: usize| pixels[index * 3];
    let mut content = [side, side, 0, 0];
    for index in 0..side * side {
        if red(index) > inside {
            grow(&mut content, index % side, index / side);
        }
    }
    let mut seen = vec![false; side * side];
    let mut found = Vec::new();
    for start in 0..side * side {
        if seen[start] || red(start) <= white {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let mut bounds = [side, side, 0, 0];
        while let Some(index) = stack.pop() {
            let (x, y) = (index % side, index / side);
            grow(&mut bounds, x, y);
            let mut near = Vec::with_capacity(4);
            if x > 0 {
                near.push(index - 1);
            }
            if x + 1 < side {
                near.push(index + 1);
            }
            if y > 0 {
                near.push(index - side);
            }
            if y + 1 < side {
                near.push(index + side);
            }
            for next in near {
                if !seen[next] && red(next) > white {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        let touches = bounds[0] <= content[0]
            || bounds[1] <= content[1]
            || bounds[2] >= content[2]
            || bounds[3] >= content[3];
        if !touches {
            found.push(bounds);
        }
    }
    found
}

/// A fake `BlazeFace`: each white region of its square of 192 (values −1..1, the letterbox
/// black) that does not touch the edge of the picture in it is a face, at the anchor of the cell
/// of its middle, its eyes level.
fn face_detector(inputs: Vec<Input>) -> Result<Vec<Output>, InferError> {
    let (pixels, side) = square(&inputs)?;
    let anchors = FACE_CELLS * FACE_CELLS;
    let mut regressors = vec![0.0_f32; anchors * 16];
    let mut scores = vec![-10.0_f32; anchors];
    let cell = side as f32 / FACE_CELLS as f32;
    for [x0, y0, x1, y1] in regions(pixels, side, 0.5, -0.9) {
        let (x0, y0, x1, y1) = (x0 as f32, y0 as f32, x1 as f32, y1 as f32);
        let (width, height) = (x1 - x0, y1 - y0);
        let (cx, cy) = (x0 + width / 2.0, y0 + height / 2.0);
        let column = ((cx / cell) as usize).min(FACE_CELLS - 1);
        let row = ((cy / cell) as usize).min(FACE_CELLS - 1);
        let anchor = row * FACE_CELLS + column;
        let (ax, ay) = ((column as f32 + 0.5) * cell, (row as f32 + 0.5) * cell);
        let points = [
            [x0 + 0.3 * width, y0 + 0.4 * height],
            [x0 + 0.7 * width, y0 + 0.4 * height],
            [cx, y0 + 0.6 * height],
            [cx, y0 + 0.8 * height],
            [x0, cy],
            [x1, cy],
        ];
        let coords = &mut regressors[anchor * 16..anchor * 16 + 16];
        coords[..4].copy_from_slice(&[cx - ax, cy - ay, width, height]);
        for (k, [x, y]) in points.iter().enumerate() {
            coords[4 + 2 * k] = x - ax;
            coords[5 + 2 * k] = y - ay;
        }
        scores[anchor] = 10.0;
    }
    Ok(vec![
        output("regressors", &[1, 2304, 16], regressors),
        output("classificators", &[1, 2304, 1], scores),
    ])
}

/// A fake face mesh: the sides of the face (234, 454) on the left and right of the bounds of the
/// white of its crop (values 0..1), the forehead (10) and the chin (152) on their top and bottom,
/// the outer corners of the eyes (33, 263) level, every other point in the middle; no face where
/// the crop holds no white.
fn face_mesh(inputs: Vec<Input>) -> Result<Vec<Output>, InferError> {
    let (pixels, side) = square(&inputs)?;
    let mut bounds = [side, side, 0, 0];
    for index in 0..side * side {
        if pixels[index * 3] > 0.75 {
            grow(&mut bounds, index % side, index / side);
        }
    }
    if bounds[2] <= bounds[0] {
        return Ok(vec![
            output("landmarks", &[1, 1, 1, 1434], vec![0.0; MESH_POINTS * 3]),
            output("face_flag", &[1, 1, 1, 1], vec![-10.0]),
        ]);
    }
    let [x0, y0, x1, y1] = bounds.map(|value| value as f32);
    let (width, height) = (x1 - x0, y1 - y0);
    let (cx, cy) = (x0 + width / 2.0, y0 + height / 2.0);
    let mut points = vec![[cx, cy]; MESH_POINTS];
    points[mesh::RIGHT_SIDE] = [x0, cy];
    points[mesh::LEFT_SIDE] = [x1, cy];
    points[mesh::FOREHEAD] = [cx, y0];
    points[mesh::CHIN] = [cx, y1];
    points[mesh::RIGHT_EYE[0]] = [x0 + 0.25 * width, cy - 0.1 * height];
    points[mesh::LEFT_EYE[0]] = [x1 - 0.25 * width, cy - 0.1 * height];
    let landmarks = points.iter().flat_map(|&[x, y]| [x, y, 0.0]).collect();
    Ok(vec![
        output("landmarks", &[1, 1, 1, 1434], landmarks),
        output("face_flag", &[1, 1, 1, 1], vec![10.0]),
    ])
}

/// A fake pose detector that finds no one.
fn no_people(inputs: Vec<Input>) -> Result<Vec<Output>, InferError> {
    square(&inputs)?;
    Ok(vec![
        output("regressors", &[1, 2254, 12], vec![0.0; POSE_ANCHORS * 12]),
        output("classificators", &[1, 2254, 1], vec![-10.0; POSE_ANCHORS]),
    ])
}

/// The landmarks of a pose, never asked for where no one is found.
fn not_asked(inputs: Vec<Input>) -> Result<Vec<Output>, InferError> {
    drop(inputs);
    Err(InferError::Run(
        "the landmarks of a pose are asked for no one".to_owned(),
    ))
}

/// A fake Selfie Multiclass: every pixel the background.
fn background_parts(inputs: Vec<Input>) -> Result<Vec<Output>, InferError> {
    let (_, side) = square(&inputs)?;
    let mut scores = Vec::with_capacity(side * side * 6);
    for _ in 0..side * side {
        scores.extend([4.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    }
    Ok(vec![output("scores", &[1, 256, 256, 6], scores)])
}

/// A `BlazeFace` that is not installed.
fn missing_detector(inputs: Vec<Input>) -> Result<Vec<Output>, InferError> {
    drop(inputs);
    Err(InferError::Missing("blazeface_full".to_owned()))
}

fn runs() -> Runs<'static> {
    Runs {
        faces: &face_detector,
        mesh: &face_mesh,
        pose_detector: &no_people,
        pose_landmarks: &not_asked,
        parts: &background_parts,
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The numbers of the JSON array `value`, each near the one of `wanted`.
fn near_all<const N: usize>(value: &Value, wanted: [f64; N]) {
    let got: Vec<f64> = value
        .as_array()
        .unwrap_or_else(|| panic!("{value} is not an array"))
        .iter()
        .filter_map(Value::as_f64)
        .collect();
    assert_eq!(got.len(), N, "{value} is not of {N} numbers");
    for (got, wanted) in got.iter().zip(wanted) {
        assert!(near(*got, wanted), "{value}: {got} is not {wanted}");
    }
}

/// A project with a still of `size` stored upright (media `m9`) and a photo `p1` of it.
fn photo_project(size: (u32, u32)) -> Project {
    crate::photo::tests::project(Path::new("still.png"), size, 0, false)
}

fn face_of_width(width: f64) -> Face {
    Face {
        id: String::new(),
        score: 0.9,
        presence: 0.9,
        rect: [0.0, 0.0, width, width],
        landmarks: vec![[0.0; 3]; MESH_POINTS],
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        width,
        subject: false,
    }
}

/// A person standing in `rect`, its hips at row `hips` and its ankles at row `ankles`, every
/// point of it seen.
fn standing(id: &str, rect: [f64; 4], hips: f64, ankles: f64) -> Person {
    let middle = rect[0] + rect[2] / 2.0;
    let mut keypoints = vec![[middle, f64::midpoint(hips, ankles), 1.0, 1.0]; 33];
    for index in pose::HIPS {
        keypoints[index][1] = hips;
    }
    for index in pose::ANKLES {
        keypoints[index][1] = ankles;
    }
    Person {
        id: id.to_owned(),
        score: 0.9,
        rect,
        keypoints,
        mask: None,
    }
}

/// An analysis made of a picture of `picture` pixels for the key `key`: one face, one person
/// with a mask, and six parts, each a plane of one value.
fn made(key: &str, picture: (u32, u32)) -> Made {
    let grid = detect::grid(picture);
    let plane = |value: u8| Plane::new(grid.0, grid.1, value);
    Made {
        key: key.to_owned(),
        picture,
        upright: Dihedral::IDENTITY,
        models: BTreeMap::from([("blazeface_full".to_owned(), "1".to_owned())]),
        faces: vec![Face {
            id: "f1".to_owned(),
            ..face_of_width(20.0)
        }],
        people: vec![people::Found {
            person: standing("b1", [10.0, 5.0, 20.0, 40.0], 20.0, 40.0),
            mask: Some(plane(200)),
        }],
        parts: Some([
            plane(255),
            plane(0),
            plane(10),
            plane(20),
            plane(30),
            plane(40),
        ]),
    }
}

fn beauty_layer(id: &str, analysis: Option<Hash>, locked: bool) -> Layer {
    Layer {
        id: id.to_owned(),
        name: String::new(),
        content: LayerContent::Beauty(Box::new(Beauty {
            analysis,
            ..Beauty::styled(Style::Natural, 1.0)
        })),
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked,
        mask: None,
    }
}

fn reshape_layer(id: &str, analysis: Option<Hash>) -> Layer {
    Layer {
        content: LayerContent::Reshape(Box::new(Reshape {
            analysis,
            ..Reshape::styled(Style::Natural, 1.0)
        })),
        ..beauty_layer(id, None, false)
    }
}

fn grade_layer() -> Layer {
    Layer {
        content: LayerContent::Grade,
        ..beauty_layer("grade", None, false)
    }
}

/// The analysis of a beauty or reshape layer.
fn analysis_of(layer: &Layer) -> Option<&Hash> {
    match &layer.content {
        LayerContent::Beauty(beauty) => beauty.analysis.as_ref(),
        LayerContent::Reshape(reshape) => reshape.analysis.as_ref(),
        _ => None,
    }
}

/// `layer` with no analysis.
fn without_analysis(layer: &Layer) -> Layer {
    let mut layer = layer.clone();
    match &mut layer.content {
        LayerContent::Beauty(beauty) => beauty.analysis = None,
        LayerContent::Reshape(reshape) => reshape.analysis = None,
        _ => {}
    }
    layer
}

/// The changes of a job as operations.
fn operations(changes: &[Value]) -> Vec<Op> {
    changes
        .iter()
        .map(|change| serde_json::from_value(change.clone()).unwrap())
        .collect()
}

/// The photo `p1`'s current version's layers in `project`.
fn layers(project: &Project) -> &[Layer] {
    &project.photos[0].current().unwrap().layers
}

#[test]
fn faces_painted_on_a_turned_picture_are_found_through_the_tiles_at_their_places_as_it_is_stored() {
    // Stored 1600 × 1200 and shown turned a quarter clockwise: faces of 200, 120 and 60 pixels
    // wide as they are shown, the second cut by the tiles of 2 × 2 and the others by some of
    // 4 × 4 (a face cut by a tile is not found there).
    let painted = Painted {
        size: (1600, 1200),
        upright: Dihedral {
            quarters: 1,
            mirror: false,
        },
        faces: vec![
            [300.0, 200.0, 120.0, 200.0],
            [1100.0, 650.0, 72.0, 120.0],
            [700.0, 900.0, 40.0, 60.0],
        ],
    };
    let mut told: Vec<String> = Vec::new();
    let mut progress = |stage: &str, _: f64| told.push(stage.to_owned());
    let cancel = Cancel::new();
    let made = analyse(
        &painted,
        &runs(),
        "key",
        &mut Steps {
            progress: &mut progress,
            cancel: &cancel,
        },
    )
    .unwrap();
    let painted_faces = [
        ([300.0, 200.0, 120.0, 200.0], 200.0),
        ([1100.0, 650.0, 72.0, 120.0], 120.0),
        ([700.0, 900.0, 40.0, 60.0], 60.0),
    ];
    assert_eq!(made.faces.len(), painted_faces.len(), "{:?}", made.faces);
    for (face, (rect, width)) in made.faces.iter().zip(painted_faces) {
        for (got, at) in face.rect.iter().zip(rect) {
            assert!(
                (got - at).abs() <= PLACED,
                "{} is at {:?}, painted at {rect:?}",
                face.id,
                face.rect
            );
        }
        assert!(
            (face.width - width).abs() <= PLACED,
            "{} is {} wide, painted {width}",
            face.id,
            face.width
        );
        assert!(face.roll.abs() < 1.0, "{} rolls {}", face.id, face.roll);
        assert_eq!(face.landmarks.len(), MESH_POINTS);
    }
    let ids: Vec<&str> = made.faces.iter().map(|face| face.id.as_str()).collect();
    assert_eq!(ids, ["f1", "f2", "f3"]);
    let subjects: Vec<bool> = made.faces.iter().map(|face| face.subject).collect();
    assert_eq!(subjects, [true, true, false]);
    assert_eq!(
        made.upright,
        Dihedral {
            quarters: 1,
            mirror: false
        }
    );
    assert_eq!(made.picture, (1600, 1200));
    assert_eq!(made.people, [] as [people::Found; 0]);
    let grid = detect::grid((1600, 1200));
    let parts = made.parts.as_ref().unwrap();
    for part in parts {
        assert_eq!((part.width, part.height), grid);
    }
    // Every pixel is the background's.
    assert!(parts[0].data.iter().all(|&share| share > 200));
    assert_eq!(told.first().map(String::as_str), Some("faces"));
    assert!(told.iter().any(|stage| stage == "people"));
    assert_eq!(told.last().map(String::as_str), Some("parts"));
}

#[test]
fn faces_are_named_by_their_width_and_the_subjects_are_at_least_four_tenths_of_the_widest() {
    let named = faces::named(vec![
        face_of_width(50.0),
        face_of_width(200.0),
        face_of_width(90.0),
    ]);
    let ids: Vec<&str> = named.iter().map(|face| face.id.as_str()).collect();
    assert_eq!(ids, ["f1", "f2", "f3"]);
    let widths: Vec<i64> = named.iter().map(|face| face.width.round() as i64).collect();
    assert_eq!(widths, [200, 90, 50]);
    let subjects: Vec<bool> = named.iter().map(|face| face.subject).collect();
    assert_eq!(subjects, [true, true, false]);
}

#[test]
fn an_analysis_stops_when_it_is_cancelled_and_fails_at_once_at_a_model_that_is_missing() {
    let painted = Painted {
        size: (64, 48),
        upright: Dihedral::IDENTITY,
        faces: vec![],
    };
    let mut progress = |_: &str, _: f64| {};
    let cancelled = Cancel::new();
    cancelled.cancel();
    let stopped = analyse(
        &painted,
        &runs(),
        "key",
        &mut Steps {
            progress: &mut progress,
            cancel: &cancelled,
        },
    )
    .unwrap_err();
    assert_eq!(stopped.reason, "cancelled");
    let missing = Runs {
        faces: &missing_detector,
        ..runs()
    };
    let going = Cancel::new();
    let failed = analyse(
        &painted,
        &missing,
        "key",
        &mut Steps {
            progress: &mut progress,
            cancel: &going,
        },
    )
    .unwrap_err();
    assert_eq!(
        (failed.reason, failed.model),
        ("model", Some("blazeface_full"))
    );
    assert_eq!(
        failed.job().result,
        Some(json!({"model": "blazeface_full"}))
    );
}

#[test]
fn an_analysis_is_stored_by_the_key_of_its_picture_its_masks_first_and_another_version_takes_it() {
    let mut project = photo_project((64, 48));
    let look = project.photos[0].current().unwrap().clone();
    project.photos[0].versions.push(Look {
        name: "Version 2".to_owned(),
        ..look
    });
    let first = Arc::new(project.clone());
    project.photos[0].version = 1;
    let second = Arc::new(project);
    let key = analysis_key(&first, "p1").unwrap();
    assert_eq!(analysis_key(&second, "p1").as_deref(), Some(key.as_str()));
    let store = Store::in_memory();
    let (hash, written) = cache::write(&store, made(&key, (64, 48))).unwrap();
    let (cached, read) = cache::cached(&store, &key).unwrap();
    assert_eq!(cached, hash);
    assert_eq!(read, written);
    assert_eq!(cache::read(&store, &hash).unwrap(), written);
    assert_eq!(written.version, ANALYSIS_VERSION);
    assert_eq!(written.key, key);
    assert_eq!(written.picture, [64, 48]);
    assert_eq!(written.upright, [0, 0]);
    // The mask of its person and its six parts, each an r8 set of the corner samples of the
    // picture's cells of 4 pixels, in the store.
    let sets = written.sets();
    assert_eq!(sets.len(), 7);
    let grid = detect::grid((64, 48));
    for set in sets {
        let tiles = store.set(&Digest::parse(&set.0).unwrap()).unwrap();
        assert_eq!(
            (tiles.format, tiles.width, tiles.height, tiles.cell),
            (Format::R8, grid.0, grid.1, 4)
        );
    }
    assert_eq!(cache::known_key(&hash), Some(key));
    assert_eq!(cache::cached(&store, &"0".repeat(64)), None);
}

#[test]
fn a_change_of_the_lens_gives_another_key_and_wants_the_photo_analysed_again_once() {
    let store = Arc::new(Store::in_memory());
    let mut project = photo_project((64, 48));
    let key = analysis_key(&Arc::new(project.clone()), "p1").unwrap();
    let (hash, _) = cache::write(&store, made(&key, (64, 48))).unwrap();
    project.photos[0].current_mut().unwrap().layers =
        vec![beauty_layer("y1", Some(hash), false), grade_layer()];
    let fitting = Arc::new(project.clone());
    let unset = Op::SetPhotoLens {
        photo: "p1".into(),
        lens: None,
    };
    assert_eq!(
        wanted(&fitting, std::slice::from_ref(&unset)),
        [] as [(String, String); 0]
    );
    let lens = Lens {
        manual_distortion: 0.2,
        ..Lens::default()
    };
    project.photos[0].current_mut().unwrap().lens = Some(lens.clone());
    let corrected = Arc::new(project);
    let new_key = analysis_key(&corrected, "p1").unwrap();
    assert_ne!(new_key, key);
    let set = Op::SetPhotoLens {
        photo: "p1".into(),
        lens: Some(lens),
    };
    assert_eq!(
        wanted(&corrected, std::slice::from_ref(&set)),
        [("p1".to_owned(), new_key.clone())]
    );
    // What names no photo wants none.
    let other = Op::RemoveMedia { id: "m1".into() };
    assert_eq!(
        wanted(&corrected, std::slice::from_ref(&other)),
        [] as [(String, String); 0]
    );
    // After the revision, one job of the engine's own for the photo and its new key, however
    // often it is asked (the queue is not started: the job waits).
    let hooks = Hooks {
        jobs: Arc::new(Jobs::new()),
        pixels: Arc::clone(&store),
    };
    after(&hooks, &corrected, std::slice::from_ref(&set));
    after(&hooks, &corrected, std::slice::from_ref(&set));
    let queued = hooks
        .jobs
        .ask_internal("p1", "analyze", json!({ "key": new_key }));
    assert_eq!(queued, "pj1");
}

#[test]
fn no_analysis_is_asked_for_where_the_pixel_store_takes_no_writes() {
    let mut project = photo_project((64, 48));
    project.photos[0].current_mut().unwrap().layers =
        vec![beauty_layer("y1", None, false), grade_layer()];
    let project = Arc::new(project);
    let done = [Op::SetPhotoLens {
        photo: "p1".into(),
        lens: None,
    }];
    assert_eq!(wanted(&project, &done).len(), 1);
    // The id of a job of other fields, asked next, tells whether one was asked before it.
    let next = |pixels: Store| {
        let hooks = Hooks {
            jobs: Arc::new(Jobs::new()),
            pixels: Arc::new(pixels),
        };
        after(&hooks, &project, &done);
        hooks.jobs.ask_internal("p1", "analyze", json!({}))
    };
    assert_eq!(next(Store::in_memory()), "pj2");
    assert_eq!(next(Store::refusing(&PixelsError::Outside)), "pj1");
}

#[test]
fn a_pasted_beauty_layer_is_wanted_and_takes_its_analysis_as_a_change_that_is_no_step() {
    let store = Store::in_memory();
    let mut history = History::new(photo_project((64, 48)));
    let pasted = history
        .apply(
            vec![Op::AddLayer {
                photo: "p1".into(),
                layer: beauty_layer("", None, false),
                index: None,
            }],
            "desktop",
        )
        .unwrap();
    let project = history.snapshot();
    let key = analysis_key(&project, "p1").unwrap();
    assert_eq!(
        wanted(&project, &pasted.done),
        [("p1".to_owned(), key.clone())]
    );
    // The revision of the paste queues the job of the engine's own for it.
    let hooks = Hooks {
        jobs: Arc::new(Jobs::new()),
        pixels: Arc::new(Store::in_memory()),
    };
    after(&hooks, &project, &pasted.done);
    let queued = hooks
        .jobs
        .ask_internal("p1", "analyze", json!({ "key": key }));
    assert_eq!(queued, "pj1");
    let (hash, _) = cache::write(&store, made(&key, (64, 48))).unwrap();
    assert!(needed(&project, "p1", &key, &store));
    let job = outcome(&project, "p1", &key, &hash, false, &store, json!({}));
    assert!(job.unrecorded);
    assert!((job.check)(project.as_ref()));
    let filled_in = history
        .apply_unrecorded(operations(&job.changes), "engine")
        .unwrap();
    let after = history.snapshot();
    assert_eq!(analysis_of(&layers(&after)[0]), Some(&hash));
    // Only the analysis changed.
    assert_eq!(
        without_analysis(&layers(&after)[0]),
        without_analysis(&layers(&project)[0])
    );
    // What the engine put in wants nothing more, and a job queued before it does nothing.
    assert_eq!(wanted(&after, &filled_in.done), [] as [(String, String); 0]);
    assert!(!needed(&after, "p1", &key, &store));
    // No step: the one undo takes the paste back, and then there is nothing to undo.
    assert!(history.undo("desktop").is_some_and(|undone| undone.is_ok()));
    assert_eq!(layers(&history.snapshot()), [] as [Layer; 0]);
    assert!(!history.can_undo());
}

#[test]
fn a_locked_beauty_layer_takes_its_analysis_and_a_layer_changed_since_it_was_read_refuses_it() {
    let store = Store::in_memory();
    let mut project = photo_project((64, 48));
    project.photos[0].current_mut().unwrap().layers =
        vec![beauty_layer("y1", None, true), grade_layer()];
    let mut history = History::new(project);
    let project = history.snapshot();
    let key = analysis_key(&project, "p1").unwrap();
    let (hash, _) = cache::write(&store, made(&key, (64, 48))).unwrap();
    let job = outcome(&project, "p1", &key, &hash, false, &store, json!({}));
    history
        .apply_unrecorded(operations(&job.changes), "engine")
        .unwrap();
    let after = history.snapshot();
    assert!(layers(&after)[0].locked);
    assert_eq!(analysis_of(&layers(&after)[0]), Some(&hash));
    assert!(!history.can_undo());
    // A layer whose settings changed since the job read it is not filled in by it.
    let mut moved = Project::clone(&project);
    if let LayerContent::Beauty(beauty) =
        &mut moved.photos[0].current_mut().unwrap().layers[0].content
    {
        beauty.smoothing = 0.5;
    }
    assert!(!(job.check)(&moved));
}

#[test]
fn an_analysis_that_a_layer_names_is_found_where_the_index_lost_it_and_is_indexed_again() {
    let store = Store::in_memory();
    let key = "1".repeat(64);
    let analysis = Analysis {
        version: ANALYSIS_VERSION,
        key: key.clone(),
        picture: [64, 48],
        upright: [0, 0],
        models: BTreeMap::new(),
        faces: vec![],
        people: vec![],
        parts: None,
    };
    // Stored, but not in the index.
    let json = serde_json::to_vec(&analysis).unwrap();
    let hash = Hash(store.put_analysis(&json).unwrap().hex());
    assert_eq!(cache::cached(&store, &key), None);
    let mut look = Look::new("Version 1");
    look.layers = vec![beauty_layer("y1", Some(hash.clone()), false), grade_layer()];
    assert_eq!(cache::found(&store, None, &key), None);
    let (found, read) = cache::found(&store, Some(&look), &key).unwrap();
    assert_eq!(found, hash);
    assert_eq!(*read, analysis);
    assert_eq!(
        cache::cached(&store, &key).map(|(hash, _)| hash),
        Some(hash)
    );
}

#[test]
fn an_analysis_of_the_same_picture_is_kept_unless_the_analysis_is_forced() {
    let store = Store::in_memory();
    let mut project = photo_project((64, 48));
    let key = analysis_key(&Arc::new(project.clone()), "p1").unwrap();
    let (first, _) = cache::write(&store, made(&key, (64, 48))).unwrap();
    let mut again = made(&key, (64, 48));
    again.faces[0].score = 0.7;
    let (second, _) = cache::write(&store, again).unwrap();
    assert_ne!(first, second);
    project.photos[0].current_mut().unwrap().layers = vec![
        beauty_layer("y1", Some(first), false),
        reshape_layer("y2", None),
        grade_layer(),
    ];
    let project = Arc::new(project);
    let kept = filled(&project, "p1", &key, &second, false, &store);
    let kept: Vec<&str> = kept.iter().map(|fill| fill.layer.as_str()).collect();
    assert_eq!(kept, ["y2"]);
    let forced = filled(&project, "p1", &key, &second, true, &store);
    let forced: Vec<&str> = forced.iter().map(|fill| fill.layer.as_str()).collect();
    assert_eq!(forced, ["y1", "y2"]);
    // The index gives the analysis stored last for the key.
    assert_eq!(
        cache::cached(&store, &key).map(|(hash, _)| hash),
        Some(second)
    );
}

#[test]
fn photo_analysis_answers_in_output_pixels_with_the_band_of_each_person() {
    let mut project = photo_project((400, 300));
    project.photos[0].current_mut().unwrap().frame = Frame {
        turns: 1,
        ..Frame::default()
    };
    let analysis = Analysis {
        version: ANALYSIS_VERSION,
        key: "0".repeat(64),
        picture: [400, 300],
        upright: [0, 0],
        models: BTreeMap::new(),
        faces: vec![Face {
            id: "f1".to_owned(),
            rect: [50.0, 60.0, 100.0, 80.0],
            ..face_of_width(100.0)
        }],
        people: vec![standing("b1", [100.0, 50.0, 60.0, 200.0], 100.0, 200.0)],
        parts: None,
    };
    // Turned a quarter clockwise, a point (x, y) of the picture is at (300 − y, x) of the photo.
    let told = answer(&project, "p1", Some(&analysis), Some((2, 1))).unwrap();
    assert_eq!(told["photo"], json!("p1"));
    assert_eq!(told["analysed"], json!(true));
    assert_eq!(told["faces"][0]["id"], json!("f1"));
    near_all(&told["faces"][0]["rect"], [160.0, 50.0, 80.0, 100.0]);
    assert_eq!(told["faces"][0]["subject"], json!(false));
    assert_eq!(told["people"][0]["id"], json!("b1"));
    near_all(&told["people"][0]["rect"], [50.0, 100.0, 200.0, 60.0]);
    // From a tenth of the legs below the hips to the ankles, in rows of the upright picture.
    near_all(&told["people"][0]["band"], [110.0, 200.0]);
    assert_eq!(told["reshape"], json!({"bent": 2, "legs_faces": 1}));
    assert_eq!(
        answer(&project, "p1", None, None).unwrap(),
        json!({"photo": "p1", "analysed": false, "faces": [], "people": []})
    );
    assert!(answer(&project, "p9", None, None).is_err());
}

#[test]
fn the_outlines_of_an_analysis_are_the_ovals_of_its_faces_in_pixels_of_the_picture() {
    let face = Face {
        landmarks: (0..MESH_POINTS)
            .map(|index| [index as f64, 2.0 * index as f64, 0.0])
            .collect(),
        ..face_of_width(10.0)
    };
    let analysis = Analysis {
        version: ANALYSIS_VERSION,
        key: "0".repeat(64),
        picture: [400, 300],
        upright: [0, 0],
        models: BTreeMap::new(),
        faces: vec![
            face.clone(),
            Face {
                landmarks: vec![],
                ..face
            },
        ],
        people: vec![],
        parts: None,
    };
    let outlines = outlines(&analysis);
    assert_eq!(outlines.len(), 1);
    assert_eq!(outlines[0].len(), mesh::OVAL.len());
    for (point, &index) in outlines[0].iter().zip(&mesh::OVAL) {
        let at = index as f64;
        assert!(near(point[0], at) && near(point[1], 2.0 * at));
    }
}

#[test]
fn faces_are_meshed_at_the_finest_level_where_they_are_512_wide_at_most_and_long_pictures_in_eights(
) {
    assert!(near(detect::mesh_scale(512.0), 1.0));
    assert!(near(detect::mesh_scale(513.0), 0.5));
    assert!(near(detect::mesh_scale(1500.0), 0.25));
    assert_eq!(detect::grids((8000, 6000)), [1, 2, 4]);
    assert_eq!(detect::grids((6000, 8001)), [1, 2, 4, 8]);
}

#[test]
fn a_mask_of_an_analysis_is_read_at_the_corners_of_the_cells_of_the_picture() {
    // A plane of the picture at its full size whose value is its column.
    let plane = Plane {
        width: 16,
        height: 8,
        data: (0..128).map(|index| (index % 16) as f32).collect(),
    };
    let grid = detect::grid((16, 8));
    assert_eq!(grid, (5, 3));
    let samples = detect::on_grid(&plane, &Affine::IDENTITY, grid);
    assert_eq!((samples.width, samples.height), grid);
    // The corner at x = 4 lies between the pixels 3 and 4 (their centres at 3.5 and 4.5).
    assert!((samples.at(1, 1) - 3.5).abs() < 1e-6);
    // Beyond the first and the last pixels, their own.
    assert!(samples.at(0, 2).abs() < 1e-6);
    assert!((samples.at(4, 0) - 15.0).abs() < 1e-6);
}
