//! The processing of the models, tried with fake runs: no runtime, no model file. Each fake
//! checks the tensors that it is given and answers as its model would, from what it is given.
//!
//! The bounds of this file, each a guess until it is first run:
//!
//! | what | bound |
//! |---|---|
//! | the centre of a face found on tiles, against the square drawn | 1.5 px |
//! | the side of a face found on tiles, against the square drawn | 3 px |
//! | the box and the point of two boxes made one, against their weighed mean | 1e-6 px |
//! | a corner of a picture through its letterbox and back | 1e-3 px |
//! | the rows of two eyes in a crop turned by their roll, and their distance | 1e-3 px |
//! | a point through a crop's affine and back | 1e-3 px |
//! | a crop of a gradient, against the gradient | 1e-5 |
//! | a crop of a white picture past its edge, against white | 1e-6 |
//! | the middle of a mesh mapped back from the middle of its crops | 1e-2 px |
//! | the slope of the corners of the eyes of a mesh, against the eyes' | 1e-3 |
//! | the side of the crop of a person, and the point at the top of it | 1e-3 px |
//! | the angle of the crop of a person, against 0 and a quarter turn | 1e-6 |
//! | a point of a pose mapped back from the middle of its crop | 5e-2 px |
//! | the mask of a person inside and outside the square of its logits | 0.99, 0.01 |
//! | a share of softmax, the sum of the shares, and the parts resized | 1e-5 |
//! | the share of a part in the crop of a small person and about them | 0.99 |
//! | the inputs of `MODNet` and `BiRefNet`, against their normalised values | 1e-5 |
//! | a mask of logistic logits resized, against the logistic | 1e-4 |
//! | a matte resized, against the matte | 1e-5 |
//! | the sky above its horizon, below it, and at its feathered edge | 0.99, 0.01, 0.01..0.99 |

use std::cell::{Cell, RefCell};
use std::f32::consts::FRAC_PI_2;

use columbina_pixels::Plane;

use super::affine::{self, Crop};
use super::anchors::{self, Anchor, Decoding};
use super::letterbox::{self, Letterbox};
use super::{
    at, birefnet, blazeface, efficientsam, esrgan, face_mesh, migan, modnet, nms, pose, selfie,
    sigmoid, Detection, FaceBox,
};
use crate::error::InferError;
use crate::tensor::{Input, Output, OutputData};

/// What a run gives.
type Ran = Result<Vec<Output>, InferError>;

/// A picture of `width` × `height` whose pixel (x, y) is `colour(x, y)`.
fn picture(width: u32, height: u32, colour: impl Fn(u32, u32) -> [f32; 3]) -> Plane<[f32; 3]> {
    let data = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| colour(x, y))
        .collect();
    Plane {
        width,
        height,
        data,
    }
}

/// An output of floats.
fn output(data: Vec<f32>) -> Output {
    Output {
        name: String::new(),
        shape: vec![data.len() as i64],
        data: OutputData::F32(data),
    }
}

/// The shape and the values of a tensor of floats.
fn floats_of(input: &Input) -> (&[usize], &[f32]) {
    let Input::F32 { shape, data } = input else {
        panic!("a tensor of floats was given");
    };
    (shape.as_slice(), data.as_slice())
}

/// A hole of `width` × `height` with the rectangles `rects` (x, y, width, height) in it.
fn blots(width: u32, height: u32, rects: &[(u32, u32, u32, u32)]) -> Plane<u8> {
    let mut hole = Plane {
        width,
        height,
        data: vec![0; width as usize * height as usize],
    };
    for &(x0, y0, wide, tall) in rects {
        for y in y0..y0 + tall {
            for x in x0..x0 + wide {
                hole.data[at(width, x, y)] = 255;
            }
        }
    }
    hole
}

/// The place of the anchor whose centre is nearest (x, y) of the face detector's square.
fn nearest_anchor(priors: &[Anchor], x: f32, y: f32) -> usize {
    let distance = |anchor: &Anchor| (anchor.x * 192.0 - x).hypot(anchor.y * 192.0 - y);
    priors
        .iter()
        .enumerate()
        .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
        .map_or(0, |(index, _)| index)
}

/// A fake `BlazeFace`: one face where its square is bright, whose centre is the centroid of the
/// brightness and whose side is the root of its sum (the side of a white square), given as the
/// box of the anchor nearest that centre; none where the square is black.
fn bright_faces() -> impl Fn(Vec<Input>) -> Ran {
    |inputs: Vec<Input>| {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 192, 192, 3]);
        let priors = anchors::anchors(&anchors::FACE);
        let mut regressors = vec![0.0; priors.len() * 16];
        let mut scores = vec![-100.0; priors.len()];
        let (mut sum, mut across, mut down) = (0.0_f32, 0.0_f32, 0.0_f32);
        for (index, pixel) in data.as_chunks::<3>().0.iter().enumerate() {
            // −1 is black, 1 white.
            let weight = f32::midpoint(pixel[0], 1.0);
            sum += weight;
            across += weight * ((index % 192) as f32 + 0.5);
            down += weight * ((index / 192) as f32 + 0.5);
        }
        if sum > 1.0 {
            let (x, y) = (across / sum, down / sum);
            let nearest = nearest_anchor(&priors, x, y);
            let (centre_x, centre_y) = (priors[nearest].x * 192.0, priors[nearest].y * 192.0);
            let side = sum.sqrt();
            regressors[nearest * 16..nearest * 16 + 4].copy_from_slice(&[
                x - centre_x,
                y - centre_y,
                side,
                side,
            ]);
            scores[nearest] = 10.0;
        }
        Ok(vec![output(regressors), output(scores)])
    }
}

/// A fake face mesh: every point in the middle of its crop but the outer corners of the eyes,
/// 32 pixels to either side of it on its row; and the face flag `flag`.
fn level_mesh(flag: f32) -> impl Fn(Vec<Input>) -> Ran {
    move |inputs: Vec<Input>| {
        let (shape, _) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 256, 256, 3]);
        let mut landmarks: Vec<f32> = (0..478).flat_map(|_| [128.0, 128.0, 0.0]).collect();
        landmarks[33 * 3] = 96.0;
        landmarks[263 * 3] = 160.0;
        Ok(vec![output(landmarks), output(vec![flag])])
    }
}

/// A fake Real-ESRGAN of `factor`: each pixel made `factor` × `factor` of itself; and x2plus
/// takes only even sides.
fn nearest(factor: u32) -> impl Fn(Vec<Input>) -> Ran {
    move |inputs: Vec<Input>| {
        let (shape, data) = floats_of(&inputs[0]);
        let (height, width) = (shape[2], shape[3]);
        if factor == 2 {
            assert!(
                height.is_multiple_of(2) && width.is_multiple_of(2),
                "x2plus is given {width} × {height}"
            );
        }
        let scale = factor as usize;
        let (tall, wide) = (height * scale, width * scale);
        let mut made = vec![0.0; 3 * tall * wide];
        for channel in 0..3 {
            for y in 0..tall {
                for x in 0..wide {
                    made[(channel * tall + y) * wide + x] =
                        data[(channel * height + y / scale) * width + x / scale];
                }
            }
        }
        Ok(vec![Output {
            name: "output".to_owned(),
            shape: vec![1, 3, tall as i64, wide as i64],
            data: OutputData::F32(made),
        }])
    }
}

/// A fake MI-GAN: a picture of one colour of the size that it is given, whose sizes (width,
/// height) it keeps in `sizes`; it checks that the mask is of the image's size and holds 0 and
/// 255 alone.
fn one_colour(sizes: &RefCell<Vec<[usize; 2]>>) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| {
        let Input::U8 { shape, .. } = &inputs[0] else {
            panic!("the image is of bytes");
        };
        let Input::U8 {
            shape: mask_shape,
            data: mask,
        } = &inputs[1]
        else {
            panic!("the mask is of bytes");
        };
        assert_eq!(shape[..2], [1, 3]);
        assert_eq!(mask_shape[..], [1, 1, shape[2], shape[3]]);
        assert!(mask.iter().all(|&value| value == 0 || value == 255));
        let pixels = shape[2] * shape[3];
        sizes.borrow_mut().push([shape[3], shape[2]]);
        Ok(vec![Output {
            name: "result".to_owned(),
            shape: vec![1, 3, shape[2] as i64, shape[3] as i64],
            data: OutputData::U8([vec![10; pixels], vec![200; pixels], vec![30; pixels]].concat()),
        }])
    }
}

#[test]
fn the_anchors_of_the_two_detectors_are_as_many_as_their_outputs_and_in_the_middle_of_cells() {
    let face = anchors::anchors(&anchors::FACE);
    assert_eq!(face.len(), 2304);
    let anchor = |x: f32, y: f32| Anchor {
        x,
        y,
        width: 1.0,
        height: 1.0,
    };
    assert_eq!(face[0], anchor(0.5 / 48.0, 0.5 / 48.0));
    assert_eq!(face[1], anchor(1.5 / 48.0, 0.5 / 48.0));
    assert_eq!(face[2303], anchor(47.5 / 48.0, 47.5 / 48.0));
    let pose = anchors::anchors(&anchors::POSE);
    assert_eq!(pose.len(), 2254);
    // Two anchors a cell on the layer of stride 8 (28 × 28), then two on that of 16 (14 × 14),
    // then six on the three of 32 (7 × 7).
    assert_eq!(pose[0], anchor(0.5 / 28.0, 0.5 / 28.0));
    assert_eq!(pose[1], pose[0]);
    assert_eq!(pose[2], anchor(1.5 / 28.0, 0.5 / 28.0));
    assert_eq!(pose[1568], anchor(0.5 / 14.0, 0.5 / 14.0));
    assert_eq!(pose[1960], anchor(0.5 / 7.0, 0.5 / 7.0));
    assert_eq!(pose[1965], anchor(0.5 / 7.0, 0.5 / 7.0));
    assert_eq!(pose[1966], anchor(1.5 / 7.0, 0.5 / 7.0));
    assert_eq!(pose[2253], anchor(6.5 / 7.0, 6.5 / 7.0));
}

#[test]
fn a_regressor_and_a_score_of_one_anchor_decode_into_its_box_and_its_points() {
    let priors = anchors::anchors(&anchors::FACE);
    let mut regressors = vec![0.0; priors.len() * 16];
    let mut scores = vec![-100.0; priors.len()];
    // The anchor of column 10 and row 22, whose centre is (10.5 · 4, 22.5 · 4) = (42, 90).
    let index = 22 * 48 + 10;
    let row = &mut regressors[index * 16..(index + 1) * 16];
    row[..4].copy_from_slice(&[3.0, -2.0, 30.0, 40.0]);
    for k in 0..6 {
        row[4 + 2 * k] = k as f32;
        row[5 + 2 * k] = -(k as f32);
    }
    scores[index] = 2.0;
    // Below the threshold: left out.
    scores[0] = -1.0;
    let decoding = Decoding {
        size: 192.0,
        threshold: 0.5,
    };
    let found = anchors::decoded::<6>(&regressors, &scores, &priors, decoding);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].rect, [30.0, 68.0, 30.0, 40.0]);
    assert_eq!(found[0].score, sigmoid(2.0));
    assert_eq!(found[0].points[0], [42.0, 90.0]);
    assert_eq!(found[0].points[5], [47.0, 85.0]);
}

#[test]
fn weighted_suppression_makes_one_box_of_those_that_overlap_and_keeps_every_box_apart() {
    let square = |x: f32, score: f32| Detection {
        rect: [x, 0.0, 10.0, 10.0],
        score,
        points: [[x, 5.0]],
    };
    // One pixel apart: one box, the mean of the two weighed by 0.6 and 0.9, with the score 0.9.
    let merged = nms::weighted(&[square(0.0, 0.6), square(1.0, 0.9)], nms::IOU);
    assert_eq!(merged.len(), 1);
    assert!((merged[0].rect[0] - 0.9 / 1.5).abs() < 1e-6);
    assert!((merged[0].points[0][0] - 0.9 / 1.5).abs() < 1e-6);
    assert_eq!(merged[0].score, 0.9);
    // Sixty boxes apart from each other are sixty, the best first: there is no limit.
    let apart: Vec<Detection<1>> = (0..60)
        .map(|i| square(i as f32 * 20.0, 0.5 + i as f32 / 200.0))
        .collect();
    let kept = nms::weighted(&apart, nms::IOU);
    assert_eq!(kept.len(), 60);
    assert_eq!(kept[0], apart[59]);
    // Boxes that do not meet do not overlap at all.
    assert_eq!(
        nms::iou([0.0, 0.0, 10.0, 10.0], [20.0, 0.0, 10.0, 10.0]),
        0.0
    );
}

#[test]
fn a_letterbox_maps_the_corners_of_a_picture_into_its_square_and_back() {
    for (width, height) in [(640, 480), (300, 1000), (192, 192), (7, 3)] {
        let letterbox = Letterbox::of(width, height, 192);
        let (right, bottom) = (width as f32, height as f32);
        for corner in [[0.0, 0.0], [right, 0.0], [0.0, bottom], [right, bottom]] {
            let square = letterbox.square_of(corner);
            assert!(
                square.iter().all(|value| (-1e-3..=192.001).contains(value)),
                "{corner:?} of {width} × {height} is {square:?}"
            );
            let back = letterbox.picture_of(square);
            assert!((back[0] - corner[0]).abs() < 1e-3 && (back[1] - corner[1]).abs() < 1e-3);
        }
    }
    let letterbox = Letterbox::of(640, 480, 192);
    assert_eq!(letterbox.inner, [192, 144]);
    assert_eq!(letterbox.pad, [0, 24]);
    // A white picture twice as wide as high lies in the middle rows of its square, black about it.
    let (square, letterbox) = letterbox::letterboxed(&picture(4, 2, |_, _| [1.0; 3]), 8);
    assert_eq!((letterbox.inner, letterbox.pad), ([8, 4], [0, 2]));
    for (index, pixel) in square.data.iter().enumerate() {
        let row = index / 8;
        let expected = if (2..6).contains(&row) {
            [1.0; 3]
        } else {
            [0.0; 3]
        };
        assert_eq!(*pixel, expected, "row {row}");
    }
}

#[test]
fn a_plane_shrinks_by_the_mean_of_what_each_pixel_covers_and_grows_between_its_pixels() {
    let line = Plane {
        width: 4,
        height: 1,
        data: vec![0.0_f32, 2.0, 4.0, 6.0],
    };
    assert_eq!(letterbox::resized(&line, 2, 1).data, [1.0, 5.0]);
    let pair = Plane {
        width: 2,
        height: 1,
        data: vec![0.0_f32, 4.0],
    };
    assert_eq!(letterbox::resized(&pair, 4, 1).data, [0.0, 1.0, 3.0, 4.0]);
    assert_eq!(letterbox::resized(&pair, 2, 1), pair);
    // A size of 0 is a plane of no pixels.
    let none = letterbox::resized(&line, 0, 3);
    assert_eq!((none.width, none.height, none.data.len()), (0, 3, 0));
}

#[test]
fn area_resampling_takes_the_mean_of_what_each_pixel_covers_whether_it_shrinks_or_grows() {
    let line = Plane {
        width: 4,
        height: 1,
        data: vec![0.0_f32, 2.0, 4.0, 6.0],
    };
    assert_eq!(letterbox::area(&line, 2, 1).data, [1.0, 5.0]);
    let pair = Plane {
        width: 2,
        height: 1,
        data: vec![0.0_f32, 4.0],
    };
    // Grown twice: each new pixel lies inside one old pixel.
    assert_eq!(letterbox::area(&pair, 4, 1).data, [0.0, 0.0, 4.0, 4.0]);
    // Grown by half: the middle pixel covers as much of the one as of the other.
    assert_eq!(letterbox::area(&pair, 3, 1).data, [0.0, 2.0, 4.0]);
}

#[test]
fn a_crop_turned_by_the_roll_of_two_eyes_holds_them_level() {
    let (left, right) = ([100.0, 120.0], [180.0, 160.0]);
    let crop = Crop {
        centre: [140.0, 140.0],
        side: 200.0,
        angle: affine::roll(left, right, 0.0),
    };
    let map = crop.to_picture(256);
    let back = map.inverse().unwrap();
    let (a, b) = (back.apply(left), back.apply(right));
    assert!((a[1] - b[1]).abs() < 1e-3, "{a:?} and {b:?}");
    assert!(a[0] < b[0]);
    // Their distance in the crop is theirs in the picture times 256 / 200.
    let apart = (b[0] - a[0]) * 200.0 / 256.0;
    assert!((apart - 80.0_f32.hypot(40.0)).abs() < 1e-3);
    // The middle of the crop is its centre, and a point goes through the map and back.
    let middle = map.apply([128.0, 128.0]);
    assert!((middle[0] - 140.0).abs() < 1e-3 && (middle[1] - 140.0).abs() < 1e-3);
    let there = back.apply(map.apply([17.0, 230.0]));
    assert!((there[0] - 17.0).abs() < 1e-3 && (there[1] - 230.0).abs() < 1e-3);
    // Eyes already level are not turned.
    assert_eq!(affine::roll([0.0, 5.0], [9.0, 5.0], 0.0), 0.0);
}

#[test]
fn a_crop_that_is_not_turned_samples_the_picture_at_its_own_pixels() {
    let gradient = picture(100, 100, |x, y| [x as f32 / 100.0, y as f32 / 100.0, 0.5]);
    let crop = Crop {
        centre: [50.0, 50.0],
        side: 64.0,
        angle: 0.0,
    };
    let sampled = affine::cropped(&gradient, crop, 64, letterbox::Border::Zero);
    for (index, pixel) in sampled.data.iter().enumerate() {
        let (u, v) = ((index % 64) as f32, (index / 64) as f32);
        assert!(
            (pixel[0] - (18.0 + u) / 100.0).abs() < 1e-5,
            "{pixel:?} at {u}, {v}"
        );
        assert!(
            (pixel[1] - (18.0 + v) / 100.0).abs() < 1e-5,
            "{pixel:?} at {u}, {v}"
        );
    }
}

#[test]
fn a_crop_past_the_picture_holds_its_edge_or_nothing_as_its_border_says() {
    let white = picture(10, 10, |_, _| [1.0; 3]);
    // About the middle of the left edge: the crop's left half lies off the picture.
    let crop = Crop {
        centre: [0.0, 5.0],
        side: 10.0,
        angle: 0.0,
    };
    let edge = affine::cropped(&white, crop, 10, letterbox::Border::Edge);
    assert!(edge
        .data
        .iter()
        .all(|pixel| pixel.iter().all(|value| (value - 1.0).abs() < 1e-6)));
    let zero = affine::cropped(&white, crop, 10, letterbox::Border::Zero);
    assert_eq!(zero.data[at(10, 0, 5)], [0.0; 3]);
    assert!((zero.data[at(10, 9, 5)][0] - 1.0).abs() < 1e-6);
}

#[test]
fn a_face_found_on_tiles_is_mapped_into_the_pixels_of_the_picture() {
    // A white square of 40 pixels about (500, 300) of a black picture of 1000 × 600: inside
    // every tile that holds any of it, at grids of 1, 2 and 4.
    let picture = picture(1000, 600, |x, y| {
        if (480..520).contains(&x) && (280..320).contains(&y) {
            [1.0; 3]
        } else {
            [0.0; 3]
        }
    });
    let run = bright_faces();
    for grid in [1, 2, 4] {
        let faces = blazeface::detect_tiled(&picture, &run, grid, 0.25).unwrap();
        assert_eq!(faces.len(), 1, "at a grid of {grid}");
        let [x, y, width, height] = faces[0].rect;
        assert!(
            (x + width / 2.0 - 500.0).abs() < 1.5 && (y + height / 2.0 - 300.0).abs() < 1.5,
            "at a grid of {grid}: {:?}",
            faces[0].rect
        );
        assert!(
            (width - 40.0).abs() < 3.0 && (height - 40.0).abs() < 3.0,
            "at a grid of {grid}: {:?}",
            faces[0].rect
        );
    }
    // The whole picture finds it as the grid of 1 does.
    let whole = blazeface::detect(&picture, &run).unwrap();
    assert_eq!(
        whole,
        blazeface::detect_tiled(&picture, &run, 1, 0.25).unwrap()
    );
    // Found on several grids, it is still one face.
    let mut all = whole.clone();
    all.extend(blazeface::detect_tiled(&picture, &run, 2, 0.25).unwrap());
    assert_eq!(blazeface::merged(&all).len(), 1);
    // The tiles of a grid of 4 overlap, and the last ones end at the picture's edges.
    let tiles = blazeface::tiles(1000, 600, 4, 0.25);
    assert_eq!(tiles.len(), 16);
    assert_eq!(tiles[0], [0, 0, 308, 185]);
    assert_eq!(tiles[1], [230, 0, 309, 185]);
    assert_eq!(tiles[15][0] + tiles[15][2], 1000);
    assert_eq!(tiles[15][1] + tiles[15][3], 600);
}

#[test]
fn a_cancelled_run_cancels_every_model_that_runs_through_it() {
    let cancelled = |_: Vec<Input>| -> Ran { Err(InferError::Cancelled) };
    let picture = picture(64, 48, |_, _| [0.5; 3]);
    assert!(matches!(
        blazeface::detect(&picture, &cancelled),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        blazeface::detect_tiled(&picture, &cancelled, 2, 0.25),
        Err(InferError::Cancelled)
    ));
    let face = FaceBox {
        rect: [10.0, 10.0, 20.0, 20.0],
        score: 0.9,
        points: [
            [15.0, 15.0],
            [25.0, 15.0],
            [20.0, 20.0],
            [20.0, 25.0],
            [12.0, 16.0],
            [28.0, 16.0],
        ],
    };
    assert!(matches!(
        face_mesh::landmarks(&picture, &face, &cancelled),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        pose::people(&picture, &cancelled, &cancelled),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        selfie::parts(&picture, &cancelled),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        modnet::person(&picture, &cancelled),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        birefnet::subject(&picture, &cancelled),
        Err(InferError::Cancelled)
    ));
    let points = [([5.0, 5.0], efficientsam::POINT)];
    assert!(matches!(
        efficientsam::segment(&picture, &points, &cancelled, &cancelled),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        efficientsam::sky(&picture, None, &cancelled, &cancelled),
        Err(InferError::Cancelled)
    ));
    let bytes = Plane {
        width: 64,
        height: 48,
        data: vec![[128_u8; 3]; 64 * 48],
    };
    let hole = blots(64, 48, &[(10, 10, 3, 3)]);
    assert!(matches!(
        migan::fill(&bytes, &hole, &cancelled),
        Err(InferError::Cancelled)
    ));
    let upscaled = esrgan::upscale(
        &picture,
        2,
        &cancelled,
        &mut |_: u32, _: &Plane<[f32; 3]>| -> Result<(), InferError> { Ok(()) },
        &mut |_: f64| {},
    );
    assert!(matches!(upscaled, Err(InferError::Cancelled)));
}

#[test]
fn the_mesh_of_a_tilted_face_is_mapped_back_from_crops_that_level_its_eyes() {
    let picture = picture(400, 300, |_, _| [0.5; 3]);
    // Eyes at (180, 140) and (220, 160): tilted by atan(20 / 40), the box about (200, 160).
    let face = FaceBox {
        rect: [160.0, 120.0, 80.0, 80.0],
        score: 0.9,
        points: [
            [180.0, 140.0],
            [220.0, 160.0],
            [200.0, 160.0],
            [200.0, 180.0],
            [165.0, 150.0],
            [235.0, 170.0],
        ],
    };
    let mesh = face_mesh::landmarks(&picture, &face, &level_mesh(3.0))
        .unwrap()
        .unwrap();
    assert_eq!(mesh.points.len(), face_mesh::POINTS);
    assert_eq!(mesh.presence, sigmoid(3.0));
    // The middle of both crops is the middle of the face's box.
    let [x, y, _] = mesh.points[1];
    assert!(
        (x - 200.0).abs() < 1e-2 && (y - 160.0).abs() < 1e-2,
        "{x}, {y}"
    );
    // The corners of the eyes lie on the line of the eyes, one to either side.
    let [left, right] = [mesh.points[33], mesh.points[263]];
    let slope = (right[1] - left[1]) / (right[0] - left[0]);
    assert!((slope - 0.5).abs() < 1e-3, "{slope}");
    assert!(left[0] < x && x < right[0]);
    // A crop that holds no face gives no mesh.
    let none = face_mesh::landmarks(&picture, &face, &level_mesh(-3.0)).unwrap();
    assert_eq!(none, None);
}

#[test]
fn the_crop_of_a_person_is_about_the_hips_and_turned_so_that_the_body_stands_in_it() {
    let upright = Detection {
        rect: [0.0; 4],
        score: 0.9,
        points: [[100.0, 200.0], [100.0, 120.0], [0.0; 2], [0.0; 2]],
    };
    let crop = pose::region(&upright);
    assert_eq!(crop.centre, [100.0, 200.0]);
    assert!((crop.side - 2.0 * 80.0 * pose::SCALE).abs() < 1e-3);
    assert!(crop.angle.abs() < 1e-6);
    // Lying with the head to the right: turned a quarter, so that up in the crop is to the
    // right in the picture.
    let lying = Detection {
        points: [[100.0, 200.0], [180.0, 200.0], [0.0; 2], [0.0; 2]],
        ..upright
    };
    let crop = pose::region(&lying);
    assert!((crop.angle - FRAC_PI_2).abs() < 1e-6);
    let [x, y] = crop.to_picture(256).apply([128.0, 0.0]);
    assert!(
        (x - 200.0).abs() < 1e-3 && (y - 200.0).abs() < 1e-3,
        "{x}, {y}"
    );
}

#[test]
fn a_person_found_is_given_the_points_and_the_mask_of_the_crop_about_them() {
    // 300 × 400 letterboxed into 224: a scale of 0.56, 28 columns of black to either side.
    let picture = picture(300, 400, |_, _| [0.5; 3]);
    let detector = |inputs: Vec<Input>| -> Ran {
        let (shape, _) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 224, 224, 3]);
        let priors = anchors::anchors(&anchors::POSE);
        let mut regressors = vec![0.0; priors.len() * 12];
        let mut scores = vec![-100.0; priors.len()];
        // The first anchor: the box about the square's middle, the hips at (112, 140) of the
        // square, the circle about the body through (112, 60).
        let (x, y) = (priors[0].x * 224.0, priors[0].y * 224.0);
        regressors[..8].copy_from_slice(&[
            112.0 - x,
            112.0 - y,
            50.0,
            50.0,
            112.0 - x,
            140.0 - y,
            112.0 - x,
            60.0 - y,
        ]);
        scores[0] = 10.0;
        Ok(vec![output(regressors), output(scores)])
    };
    let landmarks = |inputs: Vec<Input>| -> Ran {
        let (shape, _) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 256, 256, 3]);
        // Point k at (128, 16 + 7k) of the crop, point 16 in its middle.
        let points: Vec<f32> = (0..39)
            .flat_map(|k| [128.0, 16.0 + 7.0 * k as f32, 0.0, 10.0, 10.0])
            .collect();
        let segmentation: Vec<f32> = (0..256 * 256)
            .map(|index| {
                let (x, y) = (index % 256, index / 256);
                if (64..192).contains(&x) && (64..192).contains(&y) {
                    10.0
                } else {
                    -10.0
                }
            })
            .collect();
        Ok(vec![
            output(points),
            output(vec![0.9]),
            output(segmentation),
        ])
    };
    let people = pose::people(&picture, &detector, &landmarks).unwrap();
    assert_eq!(people.len(), 1);
    let person = &people[0];
    assert_eq!(person.score, sigmoid(10.0));
    assert_eq!(person.keypoints.len(), pose::BODY);
    // The middle of the crop is the hips: (112 − 28, 140) / 0.56 = (150, 250).
    let [x, y, visibility, presence] = person.keypoints[16];
    assert!(
        (x - 150.0).abs() < 5e-2 && (y - 250.0).abs() < 5e-2,
        "{x}, {y}"
    );
    assert_eq!((visibility, presence), (sigmoid(10.0), sigmoid(10.0)));
    let [left, top, width, height] = person.rect;
    assert!(left >= 0.0 && top >= 0.0 && left + width <= 300.0 && top + height <= 400.0);
    let mask = person.mask.as_ref().unwrap();
    assert_eq!((mask.width, mask.height), (300, 400));
    assert!(mask.data[at(300, 150, 250)] > 0.99);
    assert!(mask.data[at(300, 150, 120)] < 0.01);
    assert!(mask.data[at(300, 0, 0)] < 0.01);
}

#[test]
fn softmax_makes_shares_that_sum_to_one_in_the_order_of_the_scores() {
    for scores in [
        [0.0; 6],
        [1.0, 2.0, 3.0, -1.0, 0.5, 100.0],
        [-1000.0, -999.0, -1000.0, -1000.0, -1000.0, -1000.0],
    ] {
        let shares = selfie::softmax(scores);
        let sum: f32 = shares.iter().sum();
        assert!((sum - 1.0).abs() < 1e-5, "{shares:?}");
        assert!(shares.iter().all(|share| (0.0..=1.0).contains(share)));
    }
    let shares = selfie::softmax([1.0, 2.0, 3.0, 0.0, 0.0, 0.0]);
    assert!(shares[2] > shares[1] && shares[1] > shares[0]);
    assert!((shares[3] - shares[4]).abs() < 1e-5);
}

#[test]
fn the_parts_of_a_picture_are_shares_that_sum_to_one_in_its_pixels() {
    let picture = picture(90, 60, |_, _| [0.5; 3]);
    let run = |inputs: Vec<Input>| -> Ran {
        let (shape, _) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 256, 256, 3]);
        Ok(vec![output(
            (0..256 * 256)
                .flat_map(|_| [0.0, 1.0, 2.0, 3.0, 4.0, 5.0])
                .collect(),
        )])
    };
    let parts = selfie::parts(&picture, &run).unwrap();
    let expected = selfie::softmax([0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
    for (part, share) in parts.iter().zip(expected) {
        assert_eq!((part.width, part.height), (90, 60));
        assert!(part.data.iter().all(|value| (value - share).abs() < 1e-5));
    }
    for index in [0, 1234, 90 * 60 - 1] {
        let sum: f32 = parts.iter().map(|part| part.data[index]).sum();
        assert!((sum - 1.0).abs() < 1e-5);
    }
    let sized = selfie::parts_sized(&picture, &run, 23, 17).unwrap();
    assert_eq!((sized[0].width, sized[0].height), (23, 17));
}

#[test]
fn a_small_person_is_looked_at_again_in_a_crop_of_their_own() {
    let picture = picture(600, 400, |_, _| [0.5; 3]);
    let calls = Cell::new(0);
    // The whole picture is background, the crop of a person hair.
    let run = |_: Vec<Input>| -> Ran {
        calls.set(calls.get() + 1);
        let scores = if calls.get() == 1 {
            [9.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        } else {
            [0.0, 9.0, 0.0, 0.0, 0.0, 0.0]
        };
        Ok(vec![output((0..256 * 256).flat_map(|_| scores).collect())])
    };
    // A small person, and one as high as the picture who is not looked at again.
    let people = [[100.0, 100.0, 40.0, 80.0], [0.0, 0.0, 300.0, 400.0]];
    let parts = selfie::parts_with_people(&picture, &people, &run).unwrap();
    assert_eq!(calls.get(), 2);
    assert!(parts[selfie::HAIR].data[at(600, 120, 140)] > 0.99);
    assert!(parts[selfie::BACKGROUND].data[at(600, 300, 300)] > 0.99);
}

#[test]
fn modnet_is_given_sides_that_are_multiples_of_32_with_the_short_one_near_512() {
    for (width, height) in [
        (4000, 3000),
        (300, 200),
        (600, 400),
        (512, 512),
        (2000, 100),
        (100, 2000),
        (33, 33),
        (1, 1),
    ] {
        let (wide, tall) = modnet::size(width, height);
        assert!(
            wide.is_multiple_of(32) && tall.is_multiple_of(32) && wide >= 32 && tall >= 32,
            "{width} × {height} is given as {wide} × {tall}"
        );
    }
    assert_eq!(modnet::size(4000, 3000), (672, 512));
    assert_eq!(modnet::size(3000, 4000), (512, 672));
    assert_eq!(modnet::size(300, 200), (768, 512));
    assert_eq!(modnet::size(600, 400), (576, 384));
    assert_eq!(modnet::size(2000, 100), (1984, 96));
}

#[test]
fn the_matte_of_modnet_is_resized_back_to_the_picture() {
    let picture = picture(300, 200, |_, _| [1.0; 3]);
    let run = |inputs: Vec<Input>| -> Ran {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 512, 768]);
        // (255 − 127.5) / 127.5.
        assert!(data.iter().all(|value| (value - 1.0).abs() < 1e-5));
        Ok(vec![output(vec![1.5; 512 * 768])])
    };
    let matte = modnet::person(&picture, &run).unwrap();
    assert_eq!((matte.width, matte.height), (300, 200));
    assert!(matte.data.iter().all(|value| (value - 1.0).abs() < 1e-5));
}

#[test]
fn the_subject_is_the_logistic_of_the_logits_resized_to_the_picture() {
    let picture = picture(64, 32, |_, _| [0.485, 0.456, 0.406]);
    let run = |inputs: Vec<Input>| -> Ran {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 1024, 1024]);
        // The means of ImageNet are 0 once normalised.
        assert!(data.iter().all(|value| value.abs() < 1e-5));
        Ok(vec![output(
            (0..1024 * 1024)
                .map(|index| if index % 1024 < 512 { 8.0 } else { -8.0 })
                .collect(),
        )])
    };
    let mask = birefnet::subject(&picture, &run).unwrap();
    assert_eq!((mask.width, mask.height), (64, 32));
    assert!((mask.data[at(64, 5, 5)] - sigmoid(8.0)).abs() < 1e-4);
    assert!((mask.data[at(64, 60, 5)] - sigmoid(-8.0)).abs() < 1e-4);
}

#[test]
fn the_object_at_a_point_is_the_mask_of_the_best_predicted_overlap() {
    let picture = picture(80, 40, |_, _| [0.5; 3]);
    let encoder = |inputs: Vec<Input>| -> Ran {
        let (shape, _) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 40, 80]);
        Ok(vec![output(vec![0.0; 256 * 64 * 64])])
    };
    let decoder = |inputs: Vec<Input>| -> Ran {
        assert_eq!(inputs.len(), 4);
        let (shape, _) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 256, 64, 64]);
        let (shape, points) = floats_of(&inputs[1]);
        assert_eq!(shape, [1, 1, 1, 2]);
        assert_eq!(points, [20.0, 10.0]);
        let (_, labels) = floats_of(&inputs[2]);
        assert_eq!(labels, [efficientsam::POINT]);
        let Input::I64 { data: size, .. } = &inputs[3] else {
            panic!("the size is of integers");
        };
        assert_eq!(size, &[40, 80]);
        // The second of the three masks, the best, holds the left half.
        let masks: Vec<f32> = (0..3)
            .flat_map(|mask| {
                (0..40 * 80).map(move |index| {
                    if mask == 1 && index % 80 < 40 {
                        5.0
                    } else {
                        -5.0
                    }
                })
            })
            .collect();
        Ok(vec![output(masks), output(vec![0.2, 0.9, 0.5])])
    };
    let points = [([20.0, 10.0], efficientsam::POINT)];
    let mask = efficientsam::segment(&picture, &points, &encoder, &decoder).unwrap();
    for (index, value) in mask.data.iter().enumerate() {
        let expected = if index % 80 < 40 { 1.0 } else { 0.0 };
        assert_eq!(*value, expected, "at {index}");
    }
    // No points: no run and no object.
    let calls = Cell::new(0);
    let counted = |_: Vec<Input>| -> Ran {
        calls.set(calls.get() + 1);
        Err(InferError::Cancelled)
    };
    let none = efficientsam::segment(&picture, &[], &counted, &counted).unwrap();
    assert!(none.data.iter().all(|&value| value == 0.0));
    assert_eq!(calls.get(), 0);
}

#[test]
fn the_sky_grows_over_what_the_model_missed_above_its_horizon_and_not_below_it() {
    // A blue sky over rows 0..50 with a bird of a blue near it at (40..44, 20..24), green
    // ground below, and a pool of the sky's own blue just under the sky.
    let (sky_blue, bird, green) = ([0.4, 0.6, 0.9], [0.42, 0.6, 0.88], [0.2, 0.5, 0.2]);
    let picture = picture(100, 100, |x, y| {
        if (40..44).contains(&x) && (20..24).contains(&y) {
            bird
        } else if y < 60 {
            sky_blue
        } else {
            green
        }
    });
    let encoder = |_: Vec<Input>| -> Ran { Ok(vec![output(vec![0.0; 256 * 64 * 64])]) };
    // The model's sky: rows 0..50 but the bird.
    let decoder = |_: Vec<Input>| -> Ran {
        let sky: Vec<f32> = (0..100 * 100)
            .map(|index| {
                let (x, y) = (index % 100, index / 100);
                let in_bird = (40..44).contains(&x) && (20..24).contains(&y);
                if y < 50 && !in_bird {
                    5.0
                } else {
                    -5.0
                }
            })
            .collect();
        let masks = [sky, vec![-5.0; 10_000], vec![-5.0; 10_000]].concat();
        Ok(vec![output(masks), output(vec![0.9, 0.1, 0.1])])
    };
    let sky = efficientsam::sky(&picture, Some([50.0, 10.0]), &encoder, &decoder).unwrap();
    assert!(sky.data[at(100, 41, 21)] > 0.99, "the bird");
    assert!(sky.data[at(100, 50, 10)] > 0.99, "the sky");
    assert!(
        sky.data[at(100, 50, 55)] < 0.01,
        "the pool below the horizon"
    );
    let edge = sky.data[at(100, 50, 49)];
    assert!((0.01..0.99).contains(&edge), "the feathered edge is {edge}");
    // With no point, the three points are looked for in the top 15 % of the picture.
    let points = efficientsam::candidates(&picture);
    assert_eq!(points.len(), 3);
    assert!(points
        .iter()
        .all(|&([_, y], label)| y < 15.0 && label == efficientsam::POINT));
    assert_eq!(points[1].0, [33.5, 0.5]);
}

#[test]
fn mi_gan_takes_parts_of_a_hole_near_each_other_together_and_far_ones_apart() {
    let (width, height) = (2000, 1200);
    // Two blots 100 pixels apart, and a third 620 pixels from them.
    let hole = blots(
        width,
        height,
        &[(760, 100, 40, 40), (900, 100, 40, 40), (100, 100, 40, 40)],
    );
    let parts = migan::components(&hole);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].bounds, [100, 100, 140, 140]);
    assert_eq!(parts[1].bounds, [760, 100, 940, 140]);
    assert_eq!(parts[1].pixels.len(), 2 * 40 * 40);
    for part in &parts {
        let [x, y, wide, tall] = migan::crop_of(part.bounds, width, height);
        assert!(wide >= 512 && tall >= 512, "{:?}", [x, y, wide, tall]);
        assert!(x + wide <= width && y + tall <= height);
        assert!(x <= part.bounds[0].saturating_sub(128) && y <= part.bounds[1].saturating_sub(128));
        assert!(x + wide >= (part.bounds[2] + 128).min(width));
        assert!(y + tall >= (part.bounds[3] + 128).min(height));
    }
    // A picture smaller than 512 is its own crop; a crop at an edge is pushed inside.
    assert_eq!(migan::crop_of([10, 10, 20, 20], 300, 200), [0, 0, 300, 200]);
    assert_eq!(
        migan::crop_of([1900, 1100, 1950, 1150], width, height),
        [1488, 688, 512, 512]
    );
    // Crops longer than 2048 are shrunk by powers of two.
    assert_eq!(migan::shrink_of(2048, 100), 1);
    assert_eq!(migan::shrink_of(2049, 100), 2);
    assert_eq!(migan::shrink_of(5000, 3000), 4);
}

#[test]
fn mi_gan_lays_what_it_makes_into_the_hole_alone_in_one_run_for_each_part() {
    let (width, height) = (1500, 700);
    let picture = Plane {
        width,
        height,
        data: (0..width * height)
            .map(|index| [(index % 251) as u8, 7, 9])
            .collect(),
    };
    let hole = blots(width, height, &[(100, 100, 40, 40), (1200, 500, 60, 30)]);
    let sizes = RefCell::new(Vec::new());
    let filled = migan::fill(&picture, &hole, &one_colour(&sizes)).unwrap();
    assert_eq!(sizes.borrow().len(), 2);
    for ((made, was), &inside) in filled.data.iter().zip(&picture.data).zip(&hole.data) {
        if inside == 0 {
            assert_eq!(made, was);
        } else {
            assert_eq!(*made, [10, 200, 30]);
        }
    }
    // A part whose crop is longer than 2048 is given shrunk by 2, and grown back.
    let (width, height) = (3000, 400);
    let picture = Plane {
        width,
        height,
        data: vec![[50, 60, 70]; width as usize * height as usize],
    };
    let hole = blots(width, height, &[(100, 100, 2600, 100)]);
    let sizes = RefCell::new(Vec::new());
    let filled = migan::fill(&picture, &hole, &one_colour(&sizes)).unwrap();
    assert_eq!(*sizes.borrow(), [[1414, 200]]);
    assert_eq!(filled.data[at(width, 1000, 150)], [10, 200, 30]);
    assert_eq!(filled.data[at(width, 1000, 350)], [50, 60, 70]);
}

#[test]
fn real_esrgan_tiles_a_picture_with_their_pads_inside_it() {
    let rows = esrgan::tiles(600, 300);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.len() == 3));
    assert_eq!(rows[0][0].read, [0, 0, 266, 266]);
    assert_eq!(
        rows[1][2],
        esrgan::Tile {
            inner: [512, 256, 600, 300],
            read: [502, 246, 600, 300],
        }
    );
    // An odd side is padded by its mirror: the column past the last is the one before it.
    let odd = picture(3, 1, |x, _| [x as f32, 0.0, 0.0]);
    let even = esrgan::even(&odd);
    assert_eq!((even.width, even.height), (4, 2));
    let reds: Vec<f32> = even.data.iter().map(|pixel| pixel[0]).collect();
    assert_eq!(reds, [0.0, 1.0, 2.0, 1.0, 0.0, 1.0, 2.0, 1.0]);
}

#[test]
fn the_tiles_of_real_esrgan_without_their_pads_cover_the_picture_exactly_once() {
    for (width, height) in [(600, 300), (256, 256), (257, 1), (1000, 513), (1, 1)] {
        let mut covered = vec![0_u32; width as usize * height as usize];
        for tile in esrgan::tiles(width, height).iter().flatten() {
            let [x0, y0, x1, y1] = tile.inner;
            let [left, top, right, bottom] = tile.read;
            assert!(
                left <= x0 && top <= y0 && x1 <= right && y1 <= bottom,
                "{tile:?}"
            );
            assert!(right <= width && bottom <= height, "{tile:?}");
            assert!(
                x0 - left <= esrgan::PAD
                    && y0 - top <= esrgan::PAD
                    && right - x1 <= esrgan::PAD
                    && bottom - y1 <= esrgan::PAD,
                "{tile:?}"
            );
            for y in y0..y1 {
                for x in x0..x1 {
                    covered[at(width, x, y)] += 1;
                }
            }
        }
        assert!(
            covered.iter().all(|&count| count == 1),
            "{width} × {height}"
        );
    }
    // At ×2 an odd picture is padded to even sides first, and then every tile is read at even
    // sides, as x2plus takes them; at ×4 it is run at its own size.
    assert_eq!(esrgan::padded_size(513, 301, 2), (514, 302));
    assert_eq!(esrgan::padded_size(513, 301, 4), (513, 301));
    let even = esrgan::even(&picture(513, 301, |_, _| [0.5; 3]));
    assert_eq!((even.width, even.height), (514, 302));
    for tile in esrgan::tiles(even.width, even.height).iter().flatten() {
        let [left, top, right, bottom] = tile.read;
        assert!(
            (right - left).is_multiple_of(2) && (bottom - top).is_multiple_of(2),
            "{tile:?}"
        );
    }
}

#[test]
fn real_esrgan_joins_its_tiles_into_every_row_of_the_result_once_and_in_order() {
    for (width, height, factor) in [(600, 300, 4), (601, 301, 2), (255, 513, 2), (256, 256, 2)] {
        let picture = picture(width, height, |x, y| {
            [x as f32 / 1000.0, y as f32 / 1000.0, 0.5]
        });
        let run = nearest(factor);
        let mut next = 0;
        let mut result: Vec<[f32; 3]> = Vec::new();
        let mut shares: Vec<f64> = Vec::new();
        let size = esrgan::upscale(
            &picture,
            factor,
            &run,
            &mut |first: u32, strip: &Plane<[f32; 3]>| -> Result<(), InferError> {
                assert_eq!(first, next);
                assert_eq!(strip.width, width * factor);
                next += strip.height;
                result.extend_from_slice(&strip.data);
                Ok(())
            },
            &mut |share: f64| shares.push(share),
        )
        .unwrap();
        assert_eq!(size, (width * factor, height * factor));
        assert_eq!(next, height * factor);
        assert_eq!(
            result.len(),
            (width * factor) as usize * (height * factor) as usize
        );
        // Each pixel of the result is the pixel of the picture that the fake made it of.
        let wide = width * factor;
        for (index, pixel) in (0..).zip(&result) {
            let (x, y) = ((index % wide) / factor, (index / wide) / factor);
            assert_eq!(*pixel, picture.data[at(width, x, y)], "at {index}");
        }
        assert_eq!(shares.last(), Some(&1.0));
        assert!(shares.windows(2).all(|pair| pair[0] < pair[1]));
    }
    // Only ×2 and ×4 are made.
    let picture = picture(8, 8, |_, _| [0.5; 3]);
    let refused = esrgan::upscale(
        &picture,
        3,
        &nearest(3),
        &mut |_: u32, _: &Plane<[f32; 3]>| -> Result<(), InferError> { Ok(()) },
        &mut |_: f64| {},
    );
    assert!(refused.is_err());
}
