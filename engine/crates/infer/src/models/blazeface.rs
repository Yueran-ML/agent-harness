//! `BlazeFace` of full range (`blaze_face_full_range.onnx`, from `MediaPipe`'s, §12.6.1): the
//! faces of a picture, found on the whole of it letterboxed into the detector's square, or on
//! tiles of it (§13.2.2), so that small faces of a large picture are found too.
//!
//! The detector takes `[1, 192, 192, 3]` of −1..1 (assumed); it gives the regressors
//! `[1, 2304, 16]` and the scores `[1, 2304, 1]` (found by their sizes).

use columbina_pixels::Plane;

use super::anchors::{self, Decoding};
use super::letterbox::{cut, letterboxed};
use super::{floats, nhwc, nms, FaceBox, Run};
use crate::error::InferError;

/// The side of the detector's square.
pub const SIZE: u32 = 192;

/// The least score of a face (§12.6.1).
pub const THRESHOLD: f32 = 0.5;

/// The values that the detector is given black and white as (assumed).
const RANGE: [f32; 2] = [-1.0, 1.0];

/// The coordinates of a box: x, y, width, height, then x and y of six points.
const COORDS: usize = 16;

/// The faces of `picture`, in its pixels: the picture letterboxed into the detector's square,
/// the boxes that score at least [`THRESHOLD`], those that overlap made one ([`nms::weighted`]
/// at [`nms::IOU`]), the best first.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its outputs are not of the detector's sizes.
pub fn detect(picture: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Vec<FaceBox>, InferError> {
    Ok(nms::weighted(&found(picture, run)?, nms::IOU))
}

/// The faces of `picture`, in its pixels, found on each of `grid` × `grid` tiles of it
/// ([`tiles`]: §13.2.2 asks for 2, 4 and 8, overlapping by 25 %), each tile letterboxed into
/// the detector's square: their boxes mapped into the picture and made one across the tiles
/// where they overlap. A grid of 1 (or 0) is the whole picture, as [`detect`].
///
/// # Errors
/// As [`detect`], of the first tile whose run fails.
pub fn detect_tiled(
    picture: &Plane<[f32; 3]>,
    run: Run<'_>,
    grid: u32,
    overlap: f32,
) -> Result<Vec<FaceBox>, InferError> {
    let mut all = Vec::new();
    for rect in tiles(picture.width, picture.height, grid, overlap) {
        let tile = cut(picture, rect);
        let (dx, dy) = (rect[0] as f32, rect[1] as f32);
        all.extend(
            found(&tile, run)?
                .into_iter()
                .map(|face| shifted(face, dx, dy)),
        );
    }
    Ok(nms::weighted(&all, nms::IOU))
}

/// Faces found apart (on the whole picture and on grids of its tiles, each mapped into the
/// pixels of one picture) made one list, those that overlap made one as [`detect`] makes them.
#[must_use]
pub fn merged(faces: &[FaceBox]) -> Vec<FaceBox> {
    nms::weighted(faces, nms::IOU)
}

/// The tiles of a picture of `width` × `height` cut `grid` × `grid` (at least 1): x, y, width
/// and height of each in whole pixels, row by row. Neighbours overlap by `overlap` of a tile's
/// side (0..0.9), and the last of a row or a column ends at the picture's edge.
#[must_use]
pub fn tiles(width: u32, height: u32, grid: u32, overlap: f32) -> Vec<[u32; 4]> {
    let grid = grid.max(1);
    let columns = spans(width, grid, overlap);
    let rows = spans(height, grid, overlap);
    rows.iter()
        .flat_map(|&(y, tall)| columns.iter().map(move |&(x, wide)| [x, y, wide, tall]))
        .collect()
}

/// `count` spans along a side of `length` that overlap by `overlap` of a span: where each
/// begins and how long it is, in whole pixels (each at least 1).
fn spans(length: u32, count: u32, overlap: f32) -> Vec<(u32, u32)> {
    let overlap = overlap.clamp(0.0, 0.9);
    let span = length as f32 / (count as f32 - (count - 1) as f32 * overlap);
    let step = span * (1.0 - overlap);
    (0..count)
        .map(|index| {
            let from = index as f32 * step;
            let start = (from.floor() as u32).min(length.saturating_sub(1));
            let end = if index + 1 == count {
                length
            } else {
                ((from + span).ceil() as u32).min(length)
            };
            (start, end.saturating_sub(start).max(1))
        })
        .collect()
}

/// The faces of `picture` before they are made one, in its pixels.
fn found(picture: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Vec<FaceBox>, InferError> {
    if picture.width == 0 || picture.height == 0 {
        return Ok(Vec::new());
    }
    let (square, letterbox) = letterboxed(picture, SIZE);
    let outputs = run(vec![nhwc(&square, RANGE)])?;
    let priors = anchors::anchors(&anchors::FACE);
    let count = priors.len();
    let regressors = floats(&outputs, count * COORDS, "the regressors of BlazeFace")?;
    let scores = floats(&outputs, count, "the scores of BlazeFace")?;
    let decoding = Decoding {
        size: SIZE as f32,
        threshold: THRESHOLD,
    };
    Ok(anchors::decoded::<6>(regressors, scores, &priors, decoding)
        .into_iter()
        .map(|face| letterbox.detection(face))
        .collect())
}

/// `face` moved by (dx, dy): from a tile's pixels to the picture's.
fn shifted(face: FaceBox, dx: f32, dy: f32) -> FaceBox {
    FaceBox {
        rect: [
            face.rect[0] + dx,
            face.rect[1] + dy,
            face.rect[2],
            face.rect[3],
        ],
        score: face.score,
        points: face.points.map(|[x, y]| [x + dx, y + dy]),
    }
}
