//! `YuNet` of `OpenCV` Zoo (`face_detection_yunet_2023mar.onnx`): the faces of People (D30),
//! found on the picture letterboxed into the detector's square, and on a grid of tiles of a
//! large picture as well, so that its small faces are found too.
//!
//! The detector takes `input` `[1, 3, 640, 640]`: blue, green and red of 0..255, black about
//! the picture (spec §8.2, assumed). For each of its strides s of 8, 16 and 32 and each cell of
//! its grid of 640 / s a side (row by row), it gives a class score `cls_s` and an objectness
//! `obj_s` (`[1, cells, 1]`), a box `bbox_s` (`[1, cells, 4]`) and five points `kps_s`
//! (`[1, cells, 10]`), in the order `cls_8, cls_16, cls_32, obj_8, …, kps_32`. They are decoded
//! as `OpenCV`'s `FaceDetectorYN` decodes them (`objdetect/src/face_detect.cpp`, read, not
//! copied): the score is √(cls × obj), each clamped to 0..1; the box of the cell of column c and
//! row r is centred at `(c + b0, r + b1) × s` and is `(exp b2, exp b3) × s` large; its points
//! are at `(c + k, r + k') × s`, in the order right eye, left eye, tip of the nose, right and
//! left corner of the mouth (the face's right and left: the right eye is on the viewer's left).
//! Faces that overlap are suppressed as `NMSBoxes` suppresses them: the best kept, those that
//! overlap one kept by more than [`IOU`] (intersection over union) left out.

use columbina_pixels::Plane;

use super::{floats_named, planar, share, shares, BGR};
use crate::error::InferError;
use crate::models::blazeface::tiles;
use crate::models::letterbox::{cut, letterboxed, Letterbox};
use crate::models::{nms, Run};

/// The side of the detector's square.
pub const SIZE: u32 = 640;

/// The least score of a face that People keeps (spec §8.4).
pub const LEAST: f32 = 0.6;

/// The overlap above which two faces are one (`OpenCV`'s default of `YuNet`).
pub const IOU: f32 = 0.3;

/// A picture whose long side is longer than this is searched on tiles as well as whole.
pub const TILED_ABOVE: u32 = 1280;

/// The tiles of a large picture: a grid of 2 × 2, neighbours overlapping by a quarter.
pub const GRID: u32 = 2;
pub const OVERLAP: f32 = 0.25;

/// The strides of the detector's heads, in the order of its outputs.
pub const STRIDES: [u32; 3] = [8, 16, 32];

/// What the outputs are of, in what a failed run says.
const WHAT: &str = "the heads of YuNet";

/// A face that `YuNet` found: its box (x, y, width, height) and its five points (right eye,
/// left eye, tip of the nose, right and left corner of the mouth, as `YuNet` orders them), in
/// shares of the picture; and its score, 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub rect: [f32; 4],
    pub points: [[f32; 2]; 5],
    pub score: f32,
}

impl Face {
    /// Its five points in the pixels of the picture it was found on, `width` × `height`: as
    /// `sface::embedding` takes them.
    #[must_use]
    pub fn points_in(self, width: u32, height: u32) -> [[f32; 2]; 5] {
        let (wide, tall) = (width as f32, height as f32);
        self.points.map(|[x, y]| [x * wide, y * tall])
    }
}

/// The faces of `picture` that score at least `least` ([`LEAST`] for People), the best first:
/// found on the picture letterboxed into the detector's square and, where its long side is
/// longer than [`TILED_ABOVE`], on each tile of a grid of [`GRID`] × [`GRID`] too (neighbours
/// overlapping by [`OVERLAP`]), each letterboxed so; then the faces of all suppressed at
/// [`IOU`] together ([`suppressed`]). None of a picture of no pixels.
///
/// # Errors
/// What a run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where its
/// outputs are not of the detector's sizes.
pub fn detect(
    picture: &Plane<[f32; 3]>,
    least: f32,
    run: Run<'_>,
) -> Result<Vec<Face>, InferError> {
    let (width, height) = (picture.width, picture.height);
    if width == 0 || height == 0 {
        return Ok(Vec::new());
    }
    let mut faces = faces_of(picture, least, run)?;
    if width.max(height) > TILED_ABOVE {
        for rect in tiles(width, height, GRID, OVERLAP) {
            let offset = [rect[0] as f32, rect[1] as f32];
            let tile = cut(picture, rect);
            let found = faces_of(&tile, least, run)?;
            faces.extend(found.into_iter().map(|face| shifted(face, offset)));
        }
    }
    Ok(suppressed(faces, IOU)
        .into_iter()
        .map(|face| in_shares(face, width, height))
        .collect())
}

/// `faces` suppressed as `OpenCV`'s `NMSBoxes` suppresses them: the best first, each kept that
/// overlaps none kept before it by more than `threshold` (intersection over union of their
/// boxes); of faces of one score, the first given first.
#[must_use]
pub fn suppressed(mut faces: Vec<Face>, threshold: f32) -> Vec<Face> {
    faces.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Face> = Vec::new();
    for face in faces {
        if kept
            .iter()
            .all(|other| nms::iou(other.rect, face.rect) <= threshold)
        {
            kept.push(face);
        }
    }
    kept
}

/// The four outputs of one stride: a class score and an objectness of each cell, its box and
/// its points.
struct Head<'a> {
    classes: &'a [f32],
    objects: &'a [f32],
    boxes: &'a [f32],
    points: &'a [f32],
}

/// The faces of `picture` before they are suppressed, in its pixels: the picture letterboxed
/// into the detector's square, the cells of each stride that score at least `least` decoded.
fn faces_of(picture: &Plane<[f32; 3]>, least: f32, run: Run<'_>) -> Result<Vec<Face>, InferError> {
    if picture.width == 0 || picture.height == 0 {
        return Ok(Vec::new());
    }
    let (square, letterbox) = letterboxed(picture, SIZE);
    let outputs = run(vec![planar(&square, BGR, [0.0; 3], [255.0; 3])])?;
    let mut faces = Vec::new();
    for (index, stride) in STRIDES.into_iter().enumerate() {
        let side = (SIZE / stride) as usize;
        let cells = side * side;
        let head = Head {
            classes: floats_named(&outputs, &format!("cls_{stride}"), index, cells, WHAT)?,
            objects: floats_named(&outputs, &format!("obj_{stride}"), 3 + index, cells, WHAT)?,
            boxes: floats_named(
                &outputs,
                &format!("bbox_{stride}"),
                6 + index,
                cells * 4,
                WHAT,
            )?,
            points: floats_named(
                &outputs,
                &format!("kps_{stride}"),
                9 + index,
                cells * 10,
                WHAT,
            )?,
        };
        faces.extend(
            decoded(&head, stride, least)
                .into_iter()
                .map(|face| back(face, letterbox)),
        );
    }
    Ok(faces)
}

/// The faces of one stride's heads that score at least `least`, in the pixels of the square.
fn decoded(head: &Head<'_>, stride: u32, least: f32) -> Vec<Face> {
    let side = (SIZE / stride) as usize;
    let scale = stride as f32;
    let boxes = head.boxes.as_chunks::<4>().0;
    let marks = head.points.as_chunks::<10>().0;
    let mut faces = Vec::new();
    for cell in 0..side * side {
        let class = head.classes[cell].clamp(0.0, 1.0);
        let object = head.objects[cell].clamp(0.0, 1.0);
        let score = (class * object).sqrt();
        if score.is_nan() || score < least {
            continue;
        }
        let (column, row) = ((cell % side) as f32, (cell / side) as f32);
        let [dx, dy, dw, dh] = boxes[cell];
        let (wide, tall) = (dw.exp() * scale, dh.exp() * scale);
        let centre = [(column + dx) * scale, (row + dy) * scale];
        let mut points = [[0.0; 2]; 5];
        for (point, mark) in points.iter_mut().zip(marks[cell].as_chunks::<2>().0) {
            *point = [(mark[0] + column) * scale, (mark[1] + row) * scale];
        }
        faces.push(Face {
            rect: [centre[0] - wide / 2.0, centre[1] - tall / 2.0, wide, tall],
            points,
            score,
        });
    }
    faces
}

/// A face in the pixels of the square made one in the pixels of the picture letterboxed into it.
fn back(face: Face, letterbox: Letterbox) -> Face {
    Face {
        rect: letterbox.rect_of(face.rect),
        points: face.points.map(|point| letterbox.picture_of(point)),
        score: face.score,
    }
}

/// A face in the pixels of a tile made one in the pixels of the picture, the tile's top left
/// corner at `offset`.
fn shifted(face: Face, offset: [f32; 2]) -> Face {
    Face {
        rect: [
            face.rect[0] + offset[0],
            face.rect[1] + offset[1],
            face.rect[2],
            face.rect[3],
        ],
        points: face.points.map(|[x, y]| [x + offset[0], y + offset[1]]),
        score: face.score,
    }
}

/// A face in the pixels of a picture of `width` × `height` made one in shares of it.
fn in_shares(face: Face, width: u32, height: u32) -> Face {
    Face {
        rect: shares(face.rect, width, height),
        points: face.points.map(|point| share(point, width, height)),
        score: face.score,
    }
}
