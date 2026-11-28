//! The processing of the region models, tried with fake runs: no runtime, no model file. Each
//! fake checks the tensors that it is given and answers as its model would of them, or as the
//! test sets it to.
//!
//! The bounds of this file, each a guess until it is first run:
//!
//! | what | bound |
//! |---|---|
//! | a face decoded of one lit cell, its score, box and points against theirs, in shares | 1e-5 |
//! | a point of that face in the picture's pixels | 1e-3 px |
//! | the centre of a small face found on a tile, against the square drawn | 1.5 px |
//! | the side of a small face found on a tile, against the square drawn | 2 px |
//! | a face's five points through their alignment, against the reference (the brief's) | 1 px |
//! | a face aligned, against the gradient that it was cut of | 1e-2 px |
//! | the red, green and blue given to `SFace`, against 255 times the picture's | 1e-3 |
//! | the length of an embedding, and its values | 1e-6 |
//! | the score of `VitTrack`, and its box against the box decoded by hand, in shares | 1e-6, 1e-5 |
//! | the template of `VitTrack`, against its normalised values, beyond and within the picture | 1e-5, 1e-4 |
//! | a picture given to D-FINE, and a box of D-FINE mapped back, in shares | 1e-5 |
//! | a point followed by `TAPIR`, and its uncertainty | 1e-6 |
//! | a frame given to the predictor, against its normalised value | 1e-5 |
//! | the shares of a mask given to the memory encoder, against the logistic | 1e-5 |
//! | the sine encoding of a distance, against its formula | 1e-6 |

use std::cell::{Cell, RefCell};

use columbina_pixels::Plane;

use super::{dfine, sface, tapir, video_seg, vittrack, yunet};
use crate::error::InferError;
use crate::models::{at, sigmoid};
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

/// An output of floats named `name`.
fn named(name: &str, data: Vec<f32>) -> Output {
    Output {
        name: name.to_owned(),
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

/// A cell of the heads of the fake `YuNet` that holds a face.
struct Lit {
    stride: u32,
    column: usize,
    row: usize,
    class: f32,
    object: f32,
    rect: [f32; 4],
    points: [f32; 10],
}

/// The heads of the fake `YuNet`, named and in the order of the detector's: no face in any
/// cell but those `lit`.
fn heads(lit: &[Lit]) -> Vec<Output> {
    let cells = |stride: u32| ((640 / stride) * (640 / stride)) as usize;
    let zeros = |each: usize| -> Vec<Vec<f32>> {
        yunet::STRIDES
            .iter()
            .map(|&stride| vec![0.0; each * cells(stride)])
            .collect()
    };
    let (mut classes, mut objects, mut boxes, mut points) =
        (zeros(1), zeros(1), zeros(4), zeros(10));
    for cell in lit {
        let index = yunet::STRIDES
            .iter()
            .position(|&stride| stride == cell.stride)
            .unwrap();
        let place = cell.row * (640 / cell.stride) as usize + cell.column;
        classes[index][place] = cell.class;
        objects[index][place] = cell.object;
        boxes[index][4 * place..4 * place + 4].copy_from_slice(&cell.rect);
        points[index][10 * place..10 * place + 10].copy_from_slice(&cell.points);
    }
    let mut outputs = Vec::new();
    for (kind, values) in [
        ("cls", classes),
        ("obj", objects),
        ("bbox", boxes),
        ("kps", points),
    ] {
        for (stride, data) in yunet::STRIDES.iter().zip(values) {
            outputs.push(named(&format!("{kind}_{stride}"), data));
        }
    }
    outputs
}

/// A fake `YuNet` that counts its runs: one face where its square is bright (its blue weighed
/// 0..1), centred at the centroid of the brightness, the root of its sum a side (the side of a
/// white square), in the cell of stride 8 that holds its centre; none where the brightness sums
/// to less than 100 (a square of 10 a side).
fn bright_faces(runs: &Cell<usize>) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| -> Ran {
        runs.set(runs.get() + 1);
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 640, 640]);
        let (mut sum, mut across, mut down) = (0.0_f64, 0.0_f64, 0.0_f64);
        for (index, &blue) in data[..640 * 640].iter().enumerate() {
            let weight = f64::from(blue) / 255.0;
            sum += weight;
            across += weight * ((index % 640) as f64 + 0.5);
            down += weight * ((index / 640) as f64 + 0.5);
        }
        if sum < 100.0 {
            return Ok(heads(&[]));
        }
        let (x, y) = ((across / sum) as f32 / 8.0, (down / sum) as f32 / 8.0);
        let (column, row) = (x.floor(), y.floor());
        let offset = [x - column, y - row];
        let size = (sum.sqrt() as f32 / 8.0).ln();
        Ok(heads(&[Lit {
            stride: 8,
            column: column as usize,
            row: row as usize,
            class: 0.9,
            object: 0.9,
            rect: [offset[0], offset[1], size, size],
            points: std::array::from_fn(|index| offset[index % 2]),
        }]))
    }
}

#[test]
fn one_lit_cell_of_yunet_gives_one_face_at_its_place_with_its_five_points() {
    // Red, green and blue of 1, 0.5 and 0: the detector is given blue first, of 0..255.
    let orange = picture(640, 640, |_, _| [1.0, 0.5, 0.0]);
    let run = |inputs: Vec<Input>| -> Ran {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 640, 640]);
        let pixels = 640 * 640;
        assert_eq!(
            (data[0], data[pixels], data[2 * pixels]),
            (0.0, 127.5, 255.0)
        );
        Ok(heads(&[Lit {
            stride: 16,
            column: 10,
            row: 12,
            class: 0.81,
            object: 1.0,
            rect: [0.5, 0.25, 4.0_f32.ln(), 2.0_f32.ln()],
            points: [0.0, 0.5, 0.25, 0.5, 0.5, 0.5, 0.75, 0.5, 1.0, 0.5],
        }]))
    };
    let faces = yunet::detect(&orange, yunet::LEAST, &run).unwrap();
    assert_eq!(faces.len(), 1);
    let face = faces[0];
    assert!((face.score - 0.9).abs() < 1e-5, "{}", face.score);
    // The cell of column 10 and row 12 of stride 16: centred at (10.5, 12.25) × 16 = (168,
    // 196), 4 × 16 wide and 2 × 16 high.
    let want = [136.0 / 640.0, 180.0 / 640.0, 64.0 / 640.0, 32.0 / 640.0];
    for (got, want) in face.rect.iter().zip(want) {
        assert!((got - want).abs() < 1e-5, "{:?}", face.rect);
    }
    // Point k at (10 + k / 4, 12 + 1 / 2) × 16.
    for (k, point) in face.points.iter().enumerate() {
        let want = [(160.0 + 4.0 * k as f32) / 640.0, 200.0 / 640.0];
        assert!(
            (point[0] - want[0]).abs() < 1e-5 && (point[1] - want[1]).abs() < 1e-5,
            "{point:?} against {want:?}"
        );
    }
    // In the picture's pixels, as SFace takes them: the tip of the nose at (10.5, 12.5) × 16.
    let [x, y] = face.points_in(640, 640)[2];
    assert!(
        (x - 168.0).abs() < 1e-3 && (y - 200.0).abs() < 1e-3,
        "{x}, {y}"
    );
    // A picture of no pixels has no faces and runs nothing.
    let none = Plane {
        width: 0,
        height: 0,
        data: Vec::new(),
    };
    let never = |_: Vec<Input>| -> Ran { panic!("nothing is run of a picture of no pixels") };
    assert_eq!(
        yunet::detect(&none, yunet::LEAST, &never).unwrap(),
        [] as [yunet::Face; 0]
    );
}

#[test]
fn faces_of_yunet_that_overlap_are_suppressed_to_the_best_and_those_apart_are_kept() {
    let grey = picture(640, 640, |_, _| [0.5; 3]);
    let lit = |column: usize, row: usize, class: f32| Lit {
        stride: 8,
        column,
        row,
        class,
        object: 1.0,
        rect: [0.5, 0.5, 3.0_f32.ln(), 2.0_f32.ln()],
        points: [0.5; 10],
    };
    // Two cells side by side, whose boxes of 24 × 16 overlap by a half; one far from them; and
    // one whose score (0.5) is below the least.
    let run = |_: Vec<Input>| -> Ran {
        Ok(heads(&[
            lit(20, 30, 0.64),
            lit(21, 30, 0.81),
            lit(60, 10, 0.49),
            lit(5, 5, 0.25),
        ]))
    };
    let faces = yunet::detect(&grey, yunet::LEAST, &run).unwrap();
    assert_eq!(faces.len(), 2);
    assert!((faces[0].score - 0.9).abs() < 1e-5);
    assert!((faces[0].rect[0] * 640.0 - (21.5 * 8.0 - 12.0)).abs() < 1e-3);
    assert!((faces[1].score - 0.7).abs() < 1e-5);
    assert!((faces[1].rect[0] * 640.0 - (60.5 * 8.0 - 12.0)).abs() < 1e-3);
    // Suppressed alone: the best first, a face that overlaps it kept where the overlap is not
    // above the threshold.
    let face = |x: f32, score: f32| yunet::Face {
        rect: [x, 0.0, 10.0, 10.0],
        points: [[0.0; 2]; 5],
        score,
    };
    // Boxes of 10 × 10 five apart overlap by a third: kept at 0.4, suppressed at 0.3.
    let kept = yunet::suppressed(vec![face(5.0, 0.5), face(0.0, 0.8)], 0.4);
    assert_eq!(kept, [face(0.0, 0.8), face(5.0, 0.5)]);
    let kept = yunet::suppressed(vec![face(5.0, 0.5), face(0.0, 0.8)], 0.3);
    assert_eq!(kept, [face(0.0, 0.8)]);
}

#[test]
fn a_large_picture_is_searched_on_four_tiles_too_and_a_small_face_found_on_one_is_mapped_back() {
    // A white square of 28 pixels at (2000, 300) of 2560 × 1440: 7 pixels a side in the square
    // of the whole picture, too small to be found there; 12 in the square of its tile.
    let square = |x: u32, y: u32| {
        if (2000..2028).contains(&x) && (300..328).contains(&y) {
            [1.0; 3]
        } else {
            [0.0; 3]
        }
    };
    let large = picture(2560, 1440, square);
    let runs = Cell::new(0);
    let faces = yunet::detect(&large, yunet::LEAST, &bright_faces(&runs)).unwrap();
    assert_eq!(runs.get(), 5);
    assert_eq!(faces.len(), 1);
    let [x, y, width, height] = faces[0].rect;
    let centre = [(x + width / 2.0) * 2560.0, (y + height / 2.0) * 1440.0];
    assert!(
        (centre[0] - 2014.0).abs() < 1.5 && (centre[1] - 314.0).abs() < 1.5,
        "{centre:?}"
    );
    assert!(
        (width * 2560.0 - 28.0).abs() < 2.0 && (height * 1440.0 - 28.0).abs() < 2.0,
        "{width}, {height}"
    );
    // A picture of 1280 on its long side is searched whole only.
    let runs = Cell::new(0);
    let faces = yunet::detect(
        &picture(1280, 720, square),
        yunet::LEAST,
        &bright_faces(&runs),
    )
    .unwrap();
    assert_eq!(runs.get(), 1);
    assert_eq!(faces, [] as [yunet::Face; 0]);
}

/// A similarity from the pixels of an aligned face to those of a picture: 2.5 times larger,
/// turned by 0.3 radians, its corner at (400, 300).
fn face_to_picture(point: [f32; 2]) -> [f32; 2] {
    let (sin, cos) = 0.3_f32.sin_cos();
    [
        2.5 * (cos * point[0] - sin * point[1]) + 400.0,
        2.5 * (sin * point[0] + cos * point[1]) + 300.0,
    ]
}

#[test]
fn the_five_points_of_a_face_turned_and_scaled_are_aligned_onto_the_reference_within_a_pixel() {
    let points = sface::REFERENCE.map(|[x, y]| face_to_picture([x + 0.5, y + 0.5]));
    let map = sface::alignment(&points).unwrap();
    for (point, [x, y]) in points.iter().zip(sface::REFERENCE) {
        let [u, v] = map.apply(*point);
        let residual = (u - x - 0.5).hypot(v - y - 0.5);
        assert!(residual < 1.0, "{residual} at {point:?}");
    }
    // Five points that are one point tell no alignment.
    assert_eq!(sface::alignment(&[[3.0, 4.0]; 5]), None);
}

#[test]
fn a_face_aligned_is_its_picture_sampled_through_the_alignment() {
    let points = sface::REFERENCE.map(|[x, y]| face_to_picture([x + 0.5, y + 0.5]));
    // Each pixel's red and green are its column and its row over 1000, so that a sample tells
    // where it was taken.
    let gradient = picture(1000, 800, |x, y| {
        [x as f32 / 1000.0, y as f32 / 1000.0, 0.0]
    });
    let face = sface::aligned(&gradient, &points);
    assert_eq!((face.width, face.height), (112, 112));
    for (u, v) in [(0, 0), (56, 70), (111, 111), (38, 51)] {
        let [x, y] = face_to_picture([u as f32 + 0.5, v as f32 + 0.5]);
        let [red, green, _] = face.data[at(112, u, v)];
        // The value of a pixel is that at its centre, half a pixel from its corner.
        assert!(
            (red * 1000.0 + 0.5 - x).abs() < 1e-2 && (green * 1000.0 + 0.5 - y).abs() < 1e-2,
            "{u}, {v}: {red}, {green} against {x}, {y}"
        );
    }
}

#[test]
fn an_embedding_of_sface_is_of_its_face_in_red_green_and_blue_of_0_to_255_and_normalised() {
    let orange = picture(200, 200, |_, _| [1.0, 0.5, 0.0]);
    let points = sface::REFERENCE.map(|[x, y]| [x + 40.0, y + 40.0]);
    let run = |inputs: Vec<Input>| -> Ran {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 112, 112]);
        let (pixels, middle) = (112 * 112, 56 * 112 + 56);
        for (channel, want) in [255.0, 127.5, 0.0].into_iter().enumerate() {
            let got = data[channel * pixels + middle];
            assert!((got - want).abs() < 1e-3, "channel {channel}: {got}");
        }
        let mut embedding = vec![0.0; 128];
        embedding[0] = 3.0;
        embedding[5] = 4.0;
        Ok(vec![named("fc1", embedding)])
    };
    let embedding = sface::embedding(&orange, &points, &run).unwrap();
    assert_eq!(embedding.len(), sface::LENGTH);
    let length = embedding
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt();
    assert!((length - 1.0).abs() < 1e-6, "{length}");
    assert!((embedding[0] - 0.6).abs() < 1e-6 && (embedding[5] - 0.8).abs() < 1e-6);
    // A face aligned already is embedded as it is; one of another size is refused, unrun.
    let face = sface::aligned(&orange, &points);
    assert_eq!(sface::embedding_of(&face, &run).unwrap(), embedding);
    let small = picture(56, 56, |_, _| [0.5; 3]);
    let never = |_: Vec<Input>| -> Ran { panic!("a face that is not aligned is not run") };
    assert!(matches!(
        sface::embedding_of(&small, &never),
        Err(InferError::Run(_))
    ));
    // An embedding of zeros stays as it is.
    assert_eq!(sface::normalised(&[0.0; 3]), [0.0; 3]);
}

#[test]
fn objects_of_dfine_are_mapped_back_out_of_the_square_into_shares_and_cut_to_the_picture() {
    // 1280 × 720 letterboxed into 640: a scale of a half, 140 rows of black above and below.
    let grey = picture(1280, 720, |_, _| [0.5; 3]);
    let run = |inputs: Vec<Input>| -> Ran {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 640, 640]);
        assert_eq!(data[0], 0.0);
        assert!((data[320 * 640] - 0.5).abs() < 1e-5);
        let Input::I64 { shape, data } = &inputs[1] else {
            panic!("the sizes are integers");
        };
        assert_eq!(shape.as_slice(), [1, 2]);
        assert_eq!(data.as_slice(), [640, 640]);
        let mut labels = vec![0_i64; 300];
        let mut boxes = vec![0.0; 1200];
        let mut scores = vec![0.0; 300];
        // A person; a box whose score is below the least; a car that reaches beyond the
        // picture.
        boxes[..4].copy_from_slice(&[100.0, 240.0, 300.0, 440.0]);
        scores[0] = 0.9;
        boxes[4..8].copy_from_slice(&[0.0, 0.0, 50.0, 50.0]);
        scores[1] = 0.2;
        labels[2] = 2;
        boxes[8..12].copy_from_slice(&[600.0, 100.0, 700.0, 600.0]);
        scores[2] = 0.5;
        Ok(vec![
            Output {
                name: "labels".to_owned(),
                shape: vec![1, 300],
                data: OutputData::I64(labels),
            },
            named("boxes", boxes),
            named("scores", scores),
        ])
    };
    let objects = dfine::detect(&grey, dfine::LEAST, &run).unwrap();
    assert_eq!(objects.len(), 2);
    let near = |got: [f32; 4], want: [f32; 4]| {
        got.iter()
            .zip(want)
            .all(|(got, want)| (got - want).abs() < 1e-5)
    };
    assert_eq!((objects[0].class, objects[0].score), (dfine::PERSON, 0.9));
    let person = [200.0 / 1280.0, 200.0 / 720.0, 400.0 / 1280.0, 400.0 / 720.0];
    assert!(near(objects[0].rect, person), "{:?}", objects[0].rect);
    assert_eq!((objects[1].class, objects[1].score), (2, 0.5));
    let car = [1200.0 / 1280.0, 0.0, 80.0 / 1280.0, 1.0];
    assert!(near(objects[1].rect, car), "{:?}", objects[1].rect);
}

#[test]
fn vittrack_decodes_the_box_of_the_best_cell_of_its_windowed_scores_into_the_picture() {
    let grey = picture(640, 480, |_, _| [0.5; 3]);
    // At (160, 120), 80 × 60 pixels.
    let previous = [0.25, 0.25, 0.125, 0.125];
    let template = vittrack::template(&grey, previous);
    let run = |inputs: Vec<Input>| -> Ran {
        assert_eq!(floats_of(&inputs[0]).0, [1, 3, 128, 128]);
        assert_eq!(floats_of(&inputs[1]).0, [1, 3, 256, 256]);
        let best = 7 * 16 + 9;
        let mut scores = vec![0.0; 256];
        // The best score as it is, in a corner, which the window weighs below the cell of
        // row 7 and column 9.
        scores[0] = 1.0;
        scores[best] = 0.9;
        let mut sizes = vec![0.0; 512];
        sizes[best] = 0.25;
        sizes[256 + best] = 0.125;
        let mut offsets = vec![0.0; 512];
        offsets[best] = 0.5;
        offsets[256 + best] = 0.25;
        Ok(vec![
            named("score_map", scores),
            named("size_map", sizes),
            named("offset_map", offsets),
        ])
    };
    let (rect, score) = vittrack::track(&grey, &template, previous, &run).unwrap();
    let window = vittrack::window(16);
    assert!(
        (score - 0.9 * window[7] * window[9]).abs() < 1e-6,
        "{score}"
    );
    // The search is the square of 4 × √(80 · 60) = 277.1, made 278 whole, about the box's
    // centre (200, 150); the cell's box is centred at (9.5, 7.25) / 16 of it, a quarter of it
    // wide and an eighth high.
    let side = 278.0_f32;
    let origin = [200.0 - side / 2.0, 150.0 - side / 2.0];
    let want = [
        (origin[0] + (9.5 / 16.0 - 0.125) * side) / 640.0,
        (origin[1] + (7.25 / 16.0 - 0.0625) * side) / 480.0,
        0.25 * side / 640.0,
        0.125 * side / 480.0,
    ];
    for (got, want) in rect.iter().zip(want) {
        assert!((got - want).abs() < 1e-5, "{rect:?} against {want}");
    }
}

#[test]
fn the_template_of_vittrack_is_twice_its_box_in_blue_green_and_red_normalised_black_beyond() {
    let colour = picture(640, 480, |_, _| [0.9, 0.5, 0.1]);
    // A box of 32 × 24 pixels at the top left corner: its template, 56 a side about its
    // centre, reaches beyond the picture.
    let corner = [0.0, 0.0, 0.05, 0.05];
    let template = vittrack::template(&colour, corner);
    let given = RefCell::new(Vec::new());
    let run = |inputs: Vec<Input>| -> Ran {
        given
            .borrow_mut()
            .extend_from_slice(floats_of(&inputs[0]).1);
        Ok(vec![
            named("score_map", vec![0.5; 256]),
            named("size_map", vec![0.1; 512]),
            named("offset_map", vec![0.5; 512]),
        ])
    };
    vittrack::track(&colour, &template, corner, &run).unwrap();
    let given = given.into_inner();
    let pixels = 128 * 128;
    // Beyond the picture black, within it the picture's colour, blue first; each channel less
    // the mean of ImageNet's channel of its place and over its deviation.
    let black = [-0.485 / 0.229, -0.456 / 0.224, -0.406 / 0.225];
    let within = [
        (0.1 - 0.485) / 0.229,
        (0.5 - 0.456) / 0.224,
        (0.9 - 0.406) / 0.225,
    ];
    for channel in 0..3 {
        let first = given[channel * pixels];
        let last = given[channel * pixels + pixels - 1];
        assert!((first - black[channel]).abs() < 1e-5, "{channel}: {first}");
        assert!((last - within[channel]).abs() < 1e-4, "{channel}: {last}");
    }
}

#[test]
fn tapir_carries_its_state_from_step_to_step_and_gives_the_points_in_shares() {
    let frame = picture(320, 240, |_, _| [0.5; 3]);
    let query = |inputs: Vec<Input>| -> Ran {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 256, 256, 3]);
        // Grey of 0.5 is 0 of −1..1.
        assert!(data.iter().all(|&value| value.abs() < 1e-6));
        let (shape, points) = floats_of(&inputs[1]);
        assert_eq!(shape, [1, 2, 2]);
        assert_eq!(points, [64.0, 128.0, 192.0, 32.0]);
        // The features of point k are k.
        let features = (0..2 * 256).map(|index| (index / 256) as f32).collect();
        Ok(vec![named("features", features)])
    };
    let steps = Cell::new(0);
    let step = |inputs: Vec<Input>| -> Ran {
        let k = steps.get();
        steps.set(k + 1);
        assert_eq!(floats_of(&inputs[0]).0, [1, 256, 256, 3]);
        let (shape, features) = floats_of(&inputs[1]);
        assert_eq!(shape, [1, 2, 256]);
        assert_eq!((features[0], features[256]), (0.0, 1.0));
        // The state is that of the step before: zeros at the first, then the count of the
        // steps run.
        let (shape, state) = floats_of(&inputs[2]);
        assert_eq!(shape, [1, 2, 512]);
        assert!(state.iter().all(|&value| value == k as f32), "at step {k}");
        let moved = k as f32;
        Ok(vec![
            named("tracks", vec![64.0 + moved, 128.0, 192.0, 32.0 + moved]),
            named("occlusion", vec![-5.0, 5.0]),
            named("uncertainty", vec![-5.0, -5.0]),
            named("state", vec![moved + 1.0; 2 * 512]),
        ])
    };
    let mut points = tapir::query(&frame, &[[0.25, 0.5], [0.75, 0.125]], &query).unwrap();
    assert_eq!(points.len(), 2);
    for k in 0..3 {
        let tracked = tapir::step(&frame, &mut points, &step).unwrap();
        assert_eq!(tracked.len(), 2);
        let moved = k as f32;
        assert!((tracked[0].at[0] - (64.0 + moved) / 256.0).abs() < 1e-6);
        assert!((tracked[1].at[1] - (32.0 + moved) / 256.0).abs() < 1e-6);
        assert!(!tracked[0].occluded);
        assert!(tracked[1].occluded);
        assert!((tracked[0].uncertainty - sigmoid(-5.0)).abs() < 1e-6);
    }
    assert_eq!(steps.get(), 3);
}

#[test]
fn tapir_of_no_points_runs_nothing() {
    let frame = picture(32, 32, |_, _| [0.5; 3]);
    let never = |_: Vec<Input>| -> Ran { panic!("nothing is run of no points") };
    let mut points = tapir::query(&frame, &[], &never).unwrap();
    assert_eq!(points.len(), 0);
    assert_eq!(
        tapir::step(&frame, &mut points, &never).unwrap(),
        [] as [tapir::Tracked; 0]
    );
}

/// The text of `EdgeTAM`'s `constants.json`, as `jax-image-tools` publishes it (in part).
const EDGETAM: &str = r#"{
    "model": "edgetam", "image_size": 1024, "hidden_dim": 256, "mem_dim": 64,
    "num_maskmem": 7, "max_object_pointers_in_encoder": 16, "max_cond_frame_num": -1,
    "tokens_per_pointer": 4, "spatial_tokens_per_memory_block": 512,
    "sigmoid_scale_for_mem_enc": 20.0, "sigmoid_bias_for_mem_enc": -10.0,
    "enable_temporal_pos_encoding_for_object_pointers": false,
    "memory_axes_dynamic": ["spatial_memory", "pointer_memory"], "opset": 17
}"#;

/// The geometry of `EdgeTAM`'s export.
fn edgetam() -> video_seg::Geometry {
    video_seg::Geometry {
        memories: 7,
        pointers: 16,
        tokens_per_pointer: 4,
        tokens_per_memory: 512,
        temporal_pointers: false,
        sigmoid_scale: 20.0,
        sigmoid_bias: -10.0,
    }
}

/// What the fake graphs of the predictor were given, run by run.
#[derive(Default)]
struct Given {
    /// Of each run of the memory attention: the tokens of its memory, the tokens of its
    /// pointers, and the positions of its pointers.
    attended: RefCell<Vec<(usize, usize, Vec<f32>)>>,
    /// Of each run of the decoder: its points (in pixels of 1024) and their labels.
    prompts: RefCell<Vec<(Vec<f32>, Vec<f32>)>>,
    /// Of each run of the memory encoder: the least and the most value of its mask.
    masks: RefCell<Vec<(f32, f32)>>,
    /// The logit of the object being in the frame that the decoder answers.
    score: Cell<f32>,
}

impl Given {
    /// What is given to fakes whose object is in every frame.
    fn seen() -> Given {
        Given {
            score: Cell::new(2.0),
            ..Given::default()
        }
    }
}

/// The fake vision encoder: its features of high resolution zeros, its embeddings counting
/// (each sample its place), its positions a half; it checks that a grey frame is given as
/// `ImageNet`'s normalisation makes it.
fn vision() -> impl Fn(Vec<Input>) -> Ran {
    |inputs: Vec<Input>| -> Ran {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 1024, 1024]);
        assert!(
            (data[0] - (0.5 - 0.485) / 0.229).abs() < 1e-5,
            "{}",
            data[0]
        );
        Ok(vec![
            named("high_res_0", vec![0.0; 32 * 256 * 256]),
            named("high_res_1", vec![0.0; 64 * 128 * 128]),
            named(
                "image_embeddings",
                (0..256 * 64 * 64).map(|index| index as f32).collect(),
            ),
            named("image_pe", vec![0.5; 256 * 64 * 64]),
        ])
    }
}

/// The fake memory attention: it checks that the frame's embeddings are given token first and
/// that the memory and the pointers come with as many positions, and keeps the tokens of the
/// memory and of the pointers and the positions of the pointers.
fn attention(given: &Given) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| -> Ran {
        assert_eq!(inputs.len(), 6);
        let (shape, current) = floats_of(&inputs[0]);
        assert_eq!(shape, [4096, 1, 256]);
        // Channel 7 of token 5 is the embedding of channel 7 at token 5.
        assert_eq!(current[5 * 256 + 7], (7 * 4096 + 5) as f32);
        let (memory, _) = floats_of(&inputs[2]);
        let (memory_pe, positions_of_memory) = floats_of(&inputs[3]);
        assert_eq!(memory[1..], [1, 64]);
        assert_eq!(memory_pe, memory);
        assert!(positions_of_memory.iter().all(|&value| value == 2.0));
        let (pointers, _) = floats_of(&inputs[4]);
        let (pointers_pe, positions) = floats_of(&inputs[5]);
        assert_eq!(pointers_pe, pointers);
        given
            .attended
            .borrow_mut()
            .push((memory[0], pointers[0], positions.to_vec()));
        Ok(vec![named("conditioned", vec![0.25; 256 * 64 * 64])])
    }
}

/// The fake mask decoder: of its three masks the third is predicted best; at 256² mask k is
/// k − 1 everywhere, at 1024² each is 4 on the left half and −4 on the right; the object's
/// pointer is the count of its runs, and its logit of being in the frame `given.score`.
fn decoder(given: &Given) -> impl Fn(Vec<Input>) -> Ran + '_ {
    let half: Vec<f32> = (0..1024 * 1024)
        .map(|index| if index % 1024 < 512 { 4.0 } else { -4.0 })
        .collect();
    let high = [half.clone(), half.clone(), half].concat();
    move |inputs: Vec<Input>| -> Ran {
        assert_eq!(inputs.len(), 5);
        assert_eq!(floats_of(&inputs[0]).0, [1, 256, 64, 64]);
        assert_eq!(floats_of(&inputs[1]).0, [1, 32, 256, 256]);
        assert_eq!(floats_of(&inputs[2]).0, [1, 64, 128, 128]);
        let (shape, points) = floats_of(&inputs[3]);
        let (_, labels) = floats_of(&inputs[4]);
        assert_eq!(shape, [1, 1, labels.len(), 2]);
        given
            .prompts
            .borrow_mut()
            .push((points.to_vec(), labels.to_vec()));
        let runs = given.prompts.borrow().len();
        let low: Vec<f32> = (0..3)
            .flat_map(|k| vec![k as f32 - 1.0; 256 * 256])
            .collect();
        Ok(vec![
            named("pred_masks", low),
            named("high_res_masks", high.clone()),
            named("iou_scores", vec![0.2, 0.3, 0.9]),
            named("object_pointer", vec![runs as f32; 256]),
            named("object_score_logits", vec![given.score.get()]),
        ])
    }
}

/// The fake memory encoder of blocks of `tokens`: it keeps the least and the most value of the
/// mask that it is given; its tokens are ones, their positions twos.
fn memory(given: &Given, tokens: usize) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| -> Ran {
        assert_eq!(floats_of(&inputs[0]).0, [1, 256, 64, 64]);
        let (shape, mask) = floats_of(&inputs[1]);
        assert_eq!(shape, [1, 1, 1024, 1024]);
        let least = mask.iter().copied().fold(f32::INFINITY, f32::min);
        let most = mask.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        given.masks.borrow_mut().push((least, most));
        Ok(vec![
            named("memory", vec![1.0; 64 * tokens]),
            named("memory_pe", vec![2.0; 64 * tokens]),
        ])
    }
}

/// A grey frame of 16 × 9.
fn frame() -> Plane<[f32; 3]> {
    picture(16, 9, |_, _| [0.5; 3])
}

#[test]
fn the_geometry_of_the_bank_is_read_of_the_constants_of_edgetam_and_of_sam_2_1() {
    assert_eq!(video_seg::Geometry::parse(EDGETAM).unwrap(), edgetam());
    let sam = EDGETAM.replace("512", "4096").replace(
        "\"enable_temporal_pos_encoding_for_object_pointers\": false",
        "\"enable_temporal_pos_encoding_for_object_pointers\": true",
    );
    let wanted = video_seg::Geometry {
        tokens_per_memory: 4096,
        temporal_pointers: true,
        ..edgetam()
    };
    assert_eq!(video_seg::Geometry::parse(&sam).unwrap(), wanted);
    // A key missing, and pointers that do not split into tokens of 64, are refused.
    let missing = EDGETAM.replace("\"num_maskmem\": 7, ", "");
    assert!(matches!(
        video_seg::Geometry::parse(&missing),
        Err(InferError::Corrupt(_))
    ));
    let uneven = EDGETAM.replace("\"tokens_per_pointer\": 4", "\"tokens_per_pointer\": 3");
    assert!(matches!(
        video_seg::Geometry::parse(&uneven),
        Err(InferError::Corrupt(_))
    ));
    // It is read of its file.
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("constants.json");
    std::fs::write(&path, EDGETAM).unwrap();
    assert_eq!(video_seg::Geometry::read(&path).unwrap(), edgetam());
    assert!(matches!(
        video_seg::Geometry::read(&folder.path().join("none.json")),
        Err(InferError::Io(_))
    ));
}

#[test]
fn a_frame_with_clicks_is_segmented_of_its_clicks_alone_and_kept_as_a_conditioning_frame() {
    let given = Given::seen();
    let (vision, attention, decoder, memory) = (
        vision(),
        attention(&given),
        decoder(&given),
        memory(&given, 512),
    );
    let graphs = video_seg::Graphs {
        vision: &vision,
        attention: &attention,
        decoder: &decoder,
        memory: &memory,
    };
    let encoded = video_seg::encode(&frame(), &graphs).unwrap();
    let mut track = video_seg::Track::new("ob-1");
    assert_eq!(track.id(), "ob-1");
    let clicks = [([0.25, 0.5], true), ([0.75, 0.125], false)];
    let (logits, seen) =
        video_seg::step(&encoded, &mut track, 3, &clicks, &graphs, &edgetam()).unwrap();
    assert!(seen);
    // The third mask, predicted best, is 1 everywhere.
    assert_eq!(logits, vec![1.0; 256 * 256]);
    // The clicks in pixels of 1024, labelled 1 where they add and 0 where they take away; no
    // memory is attended.
    assert_eq!(
        *given.prompts.borrow(),
        [(vec![256.0, 512.0, 768.0, 128.0], vec![1.0, 0.0])]
    );
    assert_eq!(given.attended.borrow().len(), 0);
    // The mask of clicks is given to the memory encoder as 0 and 1, scaled by 20 and shifted by
    // −10.
    assert_eq!(*given.masks.borrow(), [(-10.0, 10.0)]);
    assert_eq!(track.conditioning(), [3]);
    assert_eq!(track.recent(), [] as [i64; 0]);
    // The next frame is of the memory, with no click (one point at the corner labelled −1),
    // its mask made shares by the logistic.
    let (_, seen) = video_seg::step(&encoded, &mut track, 4, &[], &graphs, &edgetam()).unwrap();
    assert!(seen);
    assert_eq!(given.prompts.borrow()[1], (vec![0.0, 0.0], vec![-1.0]));
    let (least, most) = given.masks.borrow()[1];
    assert!(
        (least - (sigmoid(-4.0) * 20.0 - 10.0)).abs() < 1e-5,
        "{least}"
    );
    assert!((most - (sigmoid(4.0) * 20.0 - 10.0)).abs() < 1e-5, "{most}");
    assert_eq!(track.recent(), [4]);
}

#[test]
fn over_a_long_run_the_bank_keeps_every_conditioning_frame_six_latest_others_and_16_pointers() {
    let given = Given::seen();
    let (vision, attention, decoder, memory) = (
        vision(),
        attention(&given),
        decoder(&given),
        memory(&given, 512),
    );
    let graphs = video_seg::Graphs {
        vision: &vision,
        attention: &attention,
        decoder: &decoder,
        memory: &memory,
    };
    let encoded = video_seg::encode(&frame(), &graphs).unwrap();
    let geometry = edgetam();
    let mut track = video_seg::Track::new("ob-1");
    // Conditioning frames at 0, 100 and 200; then frames 1 to 40 tracked forward.
    for clicked in [0, 100, 200] {
        let clicks = [([0.5, 0.5], true)];
        video_seg::step(&encoded, &mut track, clicked, &clicks, &graphs, &geometry).unwrap();
    }
    for tracked in 1..=40 {
        let (_, seen) =
            video_seg::step(&encoded, &mut track, tracked, &[], &graphs, &geometry).unwrap();
        assert!(seen, "at {tracked}");
    }
    let attended = given.attended.borrow();
    assert_eq!(attended.len(), 40);
    for (before, (tokens, pointers, _)) in attended.iter().enumerate() {
        // Before frame `before + 1`, `before` frames were tracked: every conditioning frame's
        // memory and the latest six of theirs; the pointer of frame 0, the one conditioning
        // frame behind, and those of the latest fifteen.
        assert_eq!(*tokens, (3 + before.min(6)) * 512, "before {before}");
        assert_eq!(*pointers, (1 + before.min(15)) * 4, "before {before}");
    }
    assert_eq!(track.conditioning(), [0, 100, 200]);
    assert_eq!(track.recent(), (35..=40).collect::<Vec<i64>>());
}

#[test]
fn an_object_not_in_the_frame_gives_logits_of_minus_ten_and_a_memory_of_an_empty_mask() {
    let given = Given {
        score: Cell::new(-1.0),
        ..Given::default()
    };
    let (vision, attention, decoder, memory) = (
        vision(),
        attention(&given),
        decoder(&given),
        memory(&given, 512),
    );
    let graphs = video_seg::Graphs {
        vision: &vision,
        attention: &attention,
        decoder: &decoder,
        memory: &memory,
    };
    let encoded = video_seg::encode(&frame(), &graphs).unwrap();
    let geometry = edgetam();
    let mut track = video_seg::Track::new("ob-1");
    let clicks = [([0.5, 0.5], true)];
    let (logits, seen) =
        video_seg::step(&encoded, &mut track, 0, &clicks, &graphs, &geometry).unwrap();
    assert!(!seen);
    assert_eq!(logits, vec![video_seg::NOT_SEEN; 256 * 256]);
    let (logits, seen) = video_seg::step(&encoded, &mut track, 1, &[], &graphs, &geometry).unwrap();
    assert!(!seen);
    assert_eq!(logits, vec![-10.0; 256 * 256]);
    // Both memories are of an empty mask: the shift alone.
    assert_eq!(*given.masks.borrow(), [(-10.0, -10.0), (-10.0, -10.0)]);
    // The frame where the object is not is kept still, so that it is found again after it.
    assert_eq!(track.recent(), [1]);
}

#[test]
fn a_track_turned_backward_has_the_clicked_frame_and_the_frames_after_it_behind_it() {
    let given = Given::seen();
    let (vision, attention, decoder, memory) = (
        vision(),
        attention(&given),
        decoder(&given),
        memory(&given, 512),
    );
    let graphs = video_seg::Graphs {
        vision: &vision,
        attention: &attention,
        decoder: &decoder,
        memory: &memory,
    };
    let encoded = video_seg::encode(&frame(), &graphs).unwrap();
    let geometry = video_seg::Geometry {
        temporal_pointers: true,
        ..edgetam()
    };
    let mut track = video_seg::Track::new("ob-1");
    let clicks = [([0.5, 0.5], true)];
    video_seg::step(&encoded, &mut track, 20, &clicks, &graphs, &geometry).unwrap();
    for tracked in [21, 22, 23, 24, 25, 19, 18] {
        video_seg::step(&encoded, &mut track, tracked, &[], &graphs, &geometry).unwrap();
    }
    let attended = given.attended.borrow();
    // The positions of pointers at these distances, each given to its four tokens.
    let positions = |distances: &[f32]| -> Vec<f32> {
        distances
            .iter()
            .flat_map(|distance| video_seg::sine(distance / 15.0, 64).repeat(4))
            .collect()
    };
    // Frame 25: the conditioning frame and frames 21 to 24.
    assert_eq!((attended[4].0, attended[4].1), (5 * 512, 5 * 4));
    // Frame 19, the first tracked backward: frames 21 to 25 lie after it, behind it now, all
    // within reach; the pointers of the conditioning frame 20 (one away), then of 25 to 21.
    assert_eq!((attended[5].0, attended[5].1), (6 * 512, 6 * 4));
    assert_eq!(attended[5].2, positions(&[1.0, 6.0, 5.0, 4.0, 3.0, 2.0]));
    // Frame 18: the conditioning frame (two away), then 19 (one away) and 25 to 21.
    assert_eq!((attended[6].0, attended[6].1), (7 * 512, 7 * 4));
    assert_eq!(
        attended[6].2,
        positions(&[2.0, 1.0, 7.0, 6.0, 5.0, 4.0, 3.0])
    );
    // Six others kept, the oldest gone.
    assert_eq!(track.recent(), [22, 23, 24, 25, 19, 18]);
    assert_eq!(track.conditioning(), [20]);
}

#[test]
fn a_track_learns_its_way_at_its_second_frame_and_keeps_the_memory_of_its_first() {
    let given = Given::seen();
    let (vision, attention, decoder, memory) = (
        vision(),
        attention(&given),
        decoder(&given),
        memory(&given, 512),
    );
    let graphs = video_seg::Graphs {
        vision: &vision,
        attention: &attention,
        decoder: &decoder,
        memory: &memory,
    };
    let encoded = video_seg::encode(&frame(), &graphs).unwrap();
    let geometry = edgetam();
    let mut track = video_seg::Track::new("ob-1");
    let clicks = [([0.5, 0.5], true)];
    video_seg::step(&encoded, &mut track, 10, &clicks, &graphs, &geometry).unwrap();
    // Tracked backward from frame 12, which lies after the conditioning frame 10: at 12 the way
    // is not known yet, at 11 it is, and the memory of 12 stays.
    for tracked in [12, 11] {
        video_seg::step(&encoded, &mut track, tracked, &[], &graphs, &geometry).unwrap();
    }
    let attended = given.attended.borrow();
    // Frame 12: the conditioning frame's memory and pointer (before it, taken as behind it).
    assert_eq!((attended[0].0, attended[0].1), (512, 4));
    // Frame 11: the conditioning frame's memory and that of 12; the pointer of the conditioning
    // frame (none lies behind 11 backward, so the nearest is taken) and that of 12.
    assert_eq!((attended[1].0, attended[1].1), (2 * 512, 2 * 4));
    assert_eq!(track.recent(), [12, 11]);
    assert_eq!(track.recent_pointers(), [12, 11]);
}

#[test]
fn a_track_that_turns_keeps_only_the_frames_behind_it_within_reach() {
    let given = Given::seen();
    let (vision, attention, decoder, memory) = (
        vision(),
        attention(&given),
        decoder(&given),
        memory(&given, 512),
    );
    let graphs = video_seg::Graphs {
        vision: &vision,
        attention: &attention,
        decoder: &decoder,
        memory: &memory,
    };
    let encoded = video_seg::encode(&frame(), &graphs).unwrap();
    let geometry = edgetam();
    let clicks = [([0.5, 0.5], true)];
    // Forward from the conditioning frame 20 to 30, then backward from 19: of the memories
    // (25 to 30) only 25 is within 6 frames of 19; every pointer kept (21 to 30) is within 15.
    let mut near = video_seg::Track::new("ob-1");
    video_seg::step(&encoded, &mut near, 20, &clicks, &graphs, &geometry).unwrap();
    for tracked in (21..=30).chain([19]) {
        video_seg::step(&encoded, &mut near, tracked, &[], &graphs, &geometry).unwrap();
    }
    let turned = given.attended.borrow()[10].clone();
    assert_eq!((turned.0, turned.1), (2 * 512, 11 * 4));
    assert_eq!(near.recent(), [25, 19]);
    assert_eq!(
        near.recent_pointers(),
        (21..=30).chain([19]).collect::<Vec<i64>>()
    );
    // Forward to 60, then backward from 19: nothing kept is within reach of it.
    let mut far = video_seg::Track::new("ob-2");
    video_seg::step(&encoded, &mut far, 20, &clicks, &graphs, &geometry).unwrap();
    for tracked in (21..=60).chain([19]) {
        video_seg::step(&encoded, &mut far, tracked, &[], &graphs, &geometry).unwrap();
    }
    let turned = given.attended.borrow().last().unwrap().clone();
    assert_eq!((turned.0, turned.1), (512, 4));
    assert_eq!(far.recent(), [19]);
    assert_eq!(far.recent_pointers(), [19]);
    assert_eq!(far.conditioning(), [20]);
}

#[test]
fn a_box_is_given_to_the_decoder_as_its_two_corners_labelled_2_and_3() {
    let given = Given::seen();
    let (vision, attention, decoder, memory) = (
        vision(),
        attention(&given),
        decoder(&given),
        memory(&given, 512),
    );
    let graphs = video_seg::Graphs {
        vision: &vision,
        attention: &attention,
        decoder: &decoder,
        memory: &memory,
    };
    let encoded = video_seg::encode(&frame(), &graphs).unwrap();
    let mut track = video_seg::Track::new("ob-1");
    let rect = [0.25, 0.5, 0.5, 0.25];
    let (logits, seen) =
        video_seg::step_box(&encoded, &mut track, 7, rect, &graphs, &edgetam()).unwrap();
    assert!(seen);
    assert_eq!(logits, vec![1.0; 256 * 256]);
    assert_eq!(
        *given.prompts.borrow(),
        [(vec![256.0, 512.0, 768.0, 768.0], vec![2.0, 3.0])]
    );
    // A conditioning frame, its mask given to the memory encoder as 0 and 1.
    assert_eq!(*given.masks.borrow(), [(-10.0, 10.0)]);
    assert_eq!(track.conditioning(), [7]);
}

#[test]
fn the_pointers_at_a_frame_are_never_more_than_16_however_many_frames_are_clicked() {
    let given = Given::seen();
    let (vision, attention, decoder, memory) = (
        vision(),
        attention(&given),
        decoder(&given),
        memory(&given, 512),
    );
    let graphs = video_seg::Graphs {
        vision: &vision,
        attention: &attention,
        decoder: &decoder,
        memory: &memory,
    };
    let encoded = video_seg::encode(&frame(), &graphs).unwrap();
    let geometry = edgetam();
    let mut track = video_seg::Track::new("ob-1");
    let clicks = [([0.5, 0.5], true)];
    for clicked in 0..20 {
        video_seg::step(&encoded, &mut track, clicked, &clicks, &graphs, &geometry).unwrap();
    }
    for tracked in 20..30 {
        video_seg::step(&encoded, &mut track, tracked, &[], &graphs, &geometry).unwrap();
    }
    let attended = given.attended.borrow();
    for (before, (tokens, pointers, _)) in attended.iter().enumerate() {
        // Every conditioning frame's memory stays; of the pointers, 16 at most.
        assert_eq!(*tokens, (20 + before.min(6)) * 512, "before {before}");
        assert_eq!(*pointers, 16 * 4, "before {before}");
    }
    assert_eq!(track.conditioning(), (0..20).collect::<Vec<i64>>());
}

#[test]
fn a_track_with_no_conditioning_frame_is_not_seen_and_runs_nothing() {
    let given = Given::seen();
    let (vision, attention, decoder, memory) = (
        vision(),
        attention(&given),
        decoder(&given),
        memory(&given, 512),
    );
    let graphs = video_seg::Graphs {
        vision: &vision,
        attention: &attention,
        decoder: &decoder,
        memory: &memory,
    };
    let encoded = video_seg::encode(&frame(), &graphs).unwrap();
    let mut track = video_seg::Track::new("ob-2");
    let (logits, seen) =
        video_seg::step(&encoded, &mut track, 5, &[], &graphs, &edgetam()).unwrap();
    assert!(!seen);
    assert_eq!(logits, vec![video_seg::NOT_SEEN; 256 * 256]);
    let runs = (
        given.prompts.borrow().len(),
        given.attended.borrow().len(),
        given.masks.borrow().len(),
    );
    assert_eq!(runs, (0, 0, 0));
}

#[test]
fn the_sine_encoding_of_a_distance_is_that_of_sam_2() {
    let zero = video_seg::sine(0.0, 64);
    assert_eq!(zero.len(), 64);
    assert!(zero[..32].iter().all(|&value| value == 0.0));
    assert!(zero[32..].iter().all(|&value| value == 1.0));
    // Of 8: the first two of a frequency of 1, the next two of 1 / 100; sines, then cosines.
    let one = video_seg::sine(1.0, 8);
    let (near, far) = (1.0_f32, 0.01_f32);
    let want = [
        near.sin(),
        near.sin(),
        far.sin(),
        far.sin(),
        near.cos(),
        near.cos(),
        far.cos(),
        far.cos(),
    ];
    for (got, want) in one.iter().zip(want) {
        assert!((got - want).abs() < 1e-6, "{one:?}");
    }
}
