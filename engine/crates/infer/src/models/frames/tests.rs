//! The processing of the frames' models, tried with fake runs: no runtime, no model file. Each
//! fake checks the tensors that it is given and answers as its model would, from what it is
//! given.
//!
//! The bounds of this file, each a guess until it is first run:
//!
//! | what | bound |
//! |---|---|
//! | a pixel of an in-between of RIFE, against the mix of its two pictures | [`MIXED`] 1e-6 |
//! | a pixel of realesr-general of two strengths, against the mix of their results | [`MIXED`] 1e-6 |
//! | a pixel laid back from tiles (realesr-general, `SCUNet`), against the picture | [`LAID`] 1e-6 |
//! | the steepest step across the seams of `SCUNet` between tiles 0.1 apart | [`FEATHERED`] 0.0022 |
//! | a depth resized there and back, and an input of DA2-S, against their values | [`RESIZED`] 1e-5 |
//! | a depth aligned to the frame before, against its own made by the scale and shift | [`ALIGNED`] 1e-5 |
//! | a depth of VDA-S fitted to the frames shared, against its own by the scale and shift | [`FITTED`] 1e-4 |
//! | a normal of the depth of a plane, against the plane's | [`PLANAR`] 1e-5 |
//! | a normal of `MoGe`-2 in the axes of a surface map, against the one turned by hand | [`TURNED`] 1e-6 |

use std::cell::{Cell, RefCell};
use std::iter::repeat_n;

use columbina_pixels::Plane;

use super::depth::{self, VdaGraphs};
use super::esrgan_general::{self, Tiling, TILING};
use super::rife::{self, Range, Scale};
use super::{named, normals, reflected, scunet, starts, transnet, Span};
use crate::error::InferError;
use crate::models::letterbox::resized;
use crate::models::{at, sigmoid, Run};
use crate::session::Cancel;
use crate::tensor::{Input, Output, OutputData};

/// A pixel made of two by a mix, against the mix worked out here (a guess).
const MIXED: f32 = 1e-6;
/// A pixel laid back from the tiles of a model that changes nothing, against the picture's (a
/// guess).
const LAID: f32 = 1e-6;
/// The steepest step between two pixels side by side across the seams of tiles whose results
/// are 0.1 apart: 0.1 over an overlap of 48, and a little (a guess).
const FEATHERED: f32 = 0.0022;
/// A depth resized there and back, and a normalised input, against their values (a guess).
const RESIZED: f32 = 1e-5;
/// A depth aligned by least squares, against its own made by the scale and shift (a guess).
const ALIGNED: f32 = 1e-5;
/// A depth of a window fitted to the frames shared, against its own made by the scale and
/// shift (a guess).
const FITTED: f32 = 1e-4;
/// A normal of the depth of a plane, against the plane's (a guess).
const PLANAR: f32 = 1e-5;
/// A normal of `MoGe`-2 turned into the axes of a surface map, against the one turned here (a
/// guess).
const TURNED: f32 = 1e-6;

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

/// An output of floats named `name`, of `shape`.
fn output(name: &str, shape: Vec<i64>, data: Vec<f32>) -> Output {
    Output {
        name: name.to_owned(),
        shape,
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

/// Whether each value of `made` is within `bound` of the one of `wanted`.
fn near(made: [f32; 3], wanted: [f32; 3], bound: f32) -> bool {
    made.iter()
        .zip(wanted)
        .all(|(value, wanted)| (value - wanted).abs() <= bound)
}

/// A fake head of RIFE: it checks that its picture is padded with zeros past `size` (width,
/// height), and makes the feature of each pixel its red, and its red plus 1, 2 and 3; it
/// counts its runs.
fn head(size: (usize, usize), runs: &Cell<u32>) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| {
        runs.set(runs.get() + 1);
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape[..2], [1, 3]);
        let (tall, wide) = (shape[2], shape[3]);
        let pixels = tall * wide;
        for (index, value) in data.iter().enumerate() {
            let (x, y) = (index % wide, (index % pixels) / wide);
            if x >= size.0 || y >= size.1 {
                assert_eq!(*value, 0.0, "at {index}");
            }
        }
        let feature = (0..4)
            .flat_map(|channel| data[..pixels].iter().map(move |red| red + channel as f32))
            .collect();
        Ok(vec![output(
            "feature",
            vec![1, 4, tall as i64, wide as i64],
            feature,
        )])
    }
}

/// A fake flow of RIFE: it checks the shapes of what it is given and that each feature is the
/// one that [`head`] makes of its picture, and gives the mix of the two pictures by `time`
/// within `size` (width, height) of them, and 7 past it; it counts its runs.
fn flow(size: (usize, usize), runs: &Cell<u32>) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| {
        runs.set(runs.get() + 1);
        assert_eq!(inputs.len(), 5);
        let (shape, first) = floats_of(&inputs[0]);
        let (_, second) = floats_of(&inputs[1]);
        let (feature_shape, feature0) = floats_of(&inputs[2]);
        let (_, feature1) = floats_of(&inputs[3]);
        let (time_shape, time) = floats_of(&inputs[4]);
        let (tall, wide) = (shape[2], shape[3]);
        let pixels = tall * wide;
        assert_eq!(feature_shape, [1, 4, tall, wide]);
        assert_eq!(time_shape, [1, 1, 1, 1]);
        for (index, (red0, red1)) in first.iter().zip(second).take(pixels).enumerate() {
            assert_eq!(feature0[3 * pixels + index], red0 + 3.0);
            assert_eq!(feature1[3 * pixels + index], red1 + 3.0);
        }
        let t = time[0];
        let image = (0..3 * pixels)
            .map(|index| {
                let (x, y) = (index % wide, (index % pixels) / wide);
                if x < size.0 && y < size.1 {
                    (1.0 - t) * first[index] + t * second[index]
                } else {
                    7.0
                }
            })
            .collect();
        Ok(vec![output(
            "image",
            vec![1, 3, tall as i64, wide as i64],
            image,
        )])
    }
}

#[test]
fn rife_pads_its_pictures_to_the_multiple_of_its_scale_and_cuts_the_in_between_back() {
    let a = picture(300, 170, |x, y| [x as f32 / 600.0, y as f32 / 400.0, 0.2]);
    let b = picture(300, 170, |x, _| [0.5, 0.25, x as f32 / 300.0]);
    for (scale, padded) in [
        (Scale::Full, (384, 256)),
        (Scale::Half, (512, 256)),
        (Scale::Quarter, (512, 512)),
    ] {
        assert_eq!(scale.padded(300, 170), padded);
        let (heads, flows) = (Cell::new(0), Cell::new(0));
        let run_head = head((300, 170), &heads);
        let run_flow = flow((300, 170), &flows);
        let fa = rife::feature(&a, scale, &run_head).unwrap();
        let fb = rife::feature(&b, scale, &run_head).unwrap();
        assert_eq!((fa.1, fb.1), (padded, padded));
        let made = rife::between(&a, &b, &fa, &fb, 0.25, scale, &run_flow).unwrap();
        assert_eq!((made.width, made.height), (300, 170));
        for (index, pixel) in made.data.iter().enumerate() {
            let wanted: [f32; 3] = std::array::from_fn(|channel| {
                0.75 * a.data[index][channel] + 0.25 * b.data[index][channel]
            });
            assert!(near(*pixel, wanted, MIXED), "{scale:?} at {index}");
        }
        assert_eq!((heads.get(), flows.get()), (2, 1));
    }
    assert_eq!(
        [Scale::Full, Scale::Half, Scale::Quarter].map(Scale::file),
        [
            "rife425_flow_s100.onnx",
            "rife425_flow_s050.onnx",
            "rife425_flow_s025.onnx"
        ]
    );
    // The names that the settings of the series of in-betweens write (§10.2).
    assert_eq!(
        [Scale::Full, Scale::Half, Scale::Quarter].map(Scale::name),
        ["full", "half", "quarter"]
    );
}

#[test]
fn rife_is_at_full_scale_to_1080_lines_and_a_step_smaller_for_faster_or_a_large_range() {
    let cases = [
        (1080, true, Range::Medium, Scale::Full),
        (1081, true, Range::Medium, Scale::Half),
        (2160, true, Range::Medium, Scale::Half),
        (720, false, Range::Medium, Scale::Half),
        (2160, false, Range::Medium, Scale::Quarter),
        (1080, true, Range::Large, Scale::Half),
        (2160, true, Range::Large, Scale::Quarter),
        // Never smaller than a quarter, nor larger than the full scale.
        (2160, false, Range::Large, Scale::Quarter),
        (1080, true, Range::Small, Scale::Full),
        (2160, true, Range::Small, Scale::Full),
        (2160, false, Range::Small, Scale::Half),
        (480, false, Range::Small, Scale::Full),
    ];
    for (height, better, range, wanted) in cases {
        assert_eq!(
            rife::scale_for(height, better, range),
            wanted,
            "{height} lines, by better {better}, {range:?}"
        );
    }
}

#[test]
fn a_picture_between_two_pairs_runs_the_head_of_rife_once() {
    let pictures = [0.1, 0.5, 0.9].map(|red| picture(64, 40, move |_, _| [red, 0.5, 0.5]));
    let (heads, flows) = (Cell::new(0), Cell::new(0));
    let run_head = head((64, 40), &heads);
    let run_flow = flow((64, 40), &flows);
    let features: Vec<rife::Feature> = pictures
        .iter()
        .map(|picture| rife::feature(picture, Scale::Full, &run_head).unwrap())
        .collect();
    let pairs = [(0, 1), (1, 2)];
    let made: Vec<Plane<[f32; 3]>> = pairs
        .iter()
        .map(|&(a, b)| {
            rife::between(
                &pictures[a],
                &pictures[b],
                &features[a],
                &features[b],
                0.5,
                Scale::Full,
                &run_flow,
            )
            .unwrap()
        })
        .collect();
    assert_eq!((heads.get(), flows.get()), (3, 2));
    assert!(made[0]
        .data
        .iter()
        .all(|&pixel| near(pixel, [0.3, 0.5, 0.5], MIXED)));
    assert!(made[1]
        .data
        .iter()
        .all(|&pixel| near(pixel, [0.7, 0.5, 0.5], MIXED)));
}

#[test]
fn rife_refuses_a_feature_of_another_size_pictures_of_two_sizes_and_times_outside_the_pair() {
    let a = picture(300, 170, |_, _| [0.5; 3]);
    let b = picture(300, 170, |_, _| [0.25; 3]);
    let small = picture(100, 100, |_, _| [0.5; 3]);
    let (heads, flows) = (Cell::new(0), Cell::new(0));
    let run_head = head((300, 170), &heads);
    let run_flow = flow((300, 170), &flows);
    let full = rife::feature(&a, Scale::Full, &run_head).unwrap();
    // At half, pictures of 300 × 170 are padded to 512 × 256, not to the full scale's 384 × 256.
    let refused = rife::between(&a, &b, &full, &full, 0.5, Scale::Half, &run_flow);
    assert!(matches!(refused, Err(InferError::Run(_))));
    let refused = rife::between(&a, &small, &full, &full, 0.5, Scale::Full, &run_flow);
    assert!(matches!(refused, Err(InferError::Run(_))));
    for t in [0.0, 1.0, -0.5, 1.5, f32::NAN] {
        let refused = rife::between(&a, &b, &full, &full, t, Scale::Full, &run_flow);
        assert!(matches!(refused, Err(InferError::Run(_))), "at {t}");
    }
    assert_eq!(flows.get(), 0);
}

/// A fake realesr-general: each pixel of its tile made 4 × 4 of itself, `level` added to each
/// value and `rise` times its column within the 4 × 4 (0 to 3); it counts its runs.
fn nearest4(level: f32, rise: f32, runs: &Cell<u32>) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| {
        runs.set(runs.get() + 1);
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape[..2], [1, 3]);
        let (height, width) = (shape[2], shape[3]);
        let (tall, wide) = (4 * height, 4 * width);
        let mut made = vec![0.0; 3 * tall * wide];
        for channel in 0..3 {
            for y in 0..tall {
                for x in 0..wide {
                    made[(channel * tall + y) * wide + x] = data
                        [(channel * height + y / 4) * width + x / 4]
                        + level
                        + rise * (x % 4) as f32;
                }
            }
        }
        Ok(vec![output(
            "output",
            vec![1, 3, tall as i64, wide as i64],
            made,
        )])
    }
}

/// The result of realesr-general of `picture` put together from its bands, which are checked
/// to come in order, each as wide as the result, every row once, the last share of the
/// progress whole.
fn upscaled(
    picture: &Plane<[f32; 3]>,
    factor: u32,
    dn: f32,
    runs: &[Run<'_>; 5],
    tiling: Tiling,
) -> Plane<[f32; 3]> {
    let (width, height) = (picture.width * factor, picture.height * factor);
    let mut next = 0;
    let mut data = Vec::new();
    let mut shares = Vec::new();
    let size = esrgan_general::upscale_with(
        picture,
        factor,
        dn,
        runs,
        tiling,
        &mut |first: u32, band: &Plane<[f32; 3]>| -> Result<(), InferError> {
            assert_eq!(first, next);
            assert_eq!(band.width, width);
            next += band.height;
            data.extend_from_slice(&band.data);
            Ok(())
        },
        &mut |share: f64| shares.push(share),
    )
    .unwrap();
    assert_eq!(size, (width, height));
    assert_eq!(next, height);
    assert_eq!(shares.last(), Some(&1.0));
    Plane {
        width,
        height,
        data,
    }
}

/// A small tiling that cuts a picture of tens of pixels into several tiles each way.
const SMALL_TILES: Tiling = Tiling {
    tile: 16,
    overlap: 4,
    whole: [0, 0],
};

/// Whether each pixel of `made` is the pixel of `picture` that it lies over, `factor` times as
/// large, within `bound`.
fn is_nearest(made: &Plane<[f32; 3]>, picture: &Plane<[f32; 3]>, factor: u32, bound: f32) -> bool {
    (0..).zip(&made.data).all(|(index, &pixel): (u32, _)| {
        let (x, y) = ((index % made.width) / factor, (index / made.width) / factor);
        near(pixel, picture.data[at(picture.width, x, y)], bound)
    })
}

#[test]
fn realesr_general_mixes_the_results_of_the_two_strengths_about_its_noise_reduction() {
    let close = |mixed: &[(usize, f32)], wanted: &[(usize, f32)]| {
        mixed.len() == wanted.len()
            && mixed
                .iter()
                .zip(wanted)
                .all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() <= MIXED)
    };
    assert!(close(&esrgan_general::mix(0.6), &[(2, 0.6), (3, 0.4)]));
    assert!(close(&esrgan_general::mix(0.1), &[(0, 0.6), (1, 0.4)]));
    assert!(close(&esrgan_general::mix(0.5), &[(2, 1.0)]));
    assert!(close(&esrgan_general::mix(1.0), &[(4, 1.0)]));
    assert!(close(&esrgan_general::mix(0.0), &[(0, 1.0)]));
    assert!(close(&esrgan_general::mix(-1.0), &[(0, 1.0)]));
    assert!(close(&esrgan_general::mix(3.0), &[(4, 1.0)]));
    assert!(close(&esrgan_general::mix(f32::NAN), &[(0, 1.0)]));
    let small = picture(40, 30, |x, y| [x as f32 / 100.0, y as f32 / 100.0, 0.25]);
    let counts: [Cell<u32>; 5] = std::array::from_fn(|_| Cell::new(0));
    let levels = [0.0, 0.1, 0.2, 0.3, 0.4];
    let fakes: Vec<_> = (0..5)
        .map(|step| nearest4(levels[step], 0.0, &counts[step]))
        .collect();
    let runs: [Run<'_>; 5] = [&fakes[0], &fakes[1], &fakes[2], &fakes[3], &fakes[4]];
    let made = upscaled(&small, 4, 0.6, &runs, TILING);
    let mixed = picture(40, 30, |x, y| {
        small.data[at(40, x, y)].map(|value| 0.6 * (value + 0.2) + 0.4 * (value + 0.3))
    });
    assert!(is_nearest(&made, &mixed, 4, MIXED));
    assert_eq!(
        counts.iter().map(Cell::get).collect::<Vec<_>>(),
        [0, 0, 1, 1, 0]
    );
    // On a step, its file alone runs.
    let made = upscaled(&small, 4, 1.0, &runs, TILING);
    let strongest = picture(40, 30, |x, y| {
        small.data[at(40, x, y)].map(|value| value + 0.4)
    });
    assert!(is_nearest(&made, &strongest, 4, MIXED));
    assert_eq!(
        counts.iter().map(Cell::get).collect::<Vec<_>>(),
        [0, 0, 1, 1, 1]
    );
    assert_eq!(
        (0..6).map(esrgan_general::dn_file).collect::<Vec<_>>(),
        [
            "realesr_general_x4v3_dn000.onnx",
            "realesr_general_x4v3_dn025.onnx",
            "realesr_general_x4v3_dn050.onnx",
            "realesr_general_x4v3_dn075.onnx",
            "realesr_general_x4v3_dn100.onnx",
            "realesr_general_x4v3_dn100.onnx",
        ]
    );
}

#[test]
fn realesr_general_feathers_its_tiles_into_one_another_without_a_seam() {
    let small = picture(50, 37, |x, y| {
        [
            x as f32 / 64.0,
            y as f32 / 64.0,
            ((x * 7 + y * 3) % 10) as f32 / 20.0,
        ]
    });
    let count = Cell::new(0);
    let fake = nearest4(0.0, 0.0, &count);
    let unused = |_: Vec<Input>| -> Ran { panic!("only the file of the strength 0 runs") };
    let runs: [Run<'_>; 5] = [&fake, &unused, &unused, &unused, &unused];
    let made = upscaled(&small, 4, 0.0, &runs, SMALL_TILES);
    assert_eq!(
        count.get() as usize,
        starts(50, 16, 4).len() * starts(37, 16, 4).len()
    );
    assert!(is_nearest(&made, &small, 4, LAID));
}

#[test]
fn realesr_general_makes_pictures_twice_and_three_times_as_large_by_area_of_four_times() {
    let small = picture(50, 37, |x, y| [x as f32 / 64.0, y as f32 / 64.0, 0.5]);
    let count = Cell::new(0);
    let fake = nearest4(0.0, 0.0, &count);
    let runs: [Run<'_>; 5] = [&fake, &fake, &fake, &fake, &fake];
    for factor in [2, 3] {
        for tiling in [TILING, SMALL_TILES] {
            let made = upscaled(&small, factor, 0.0, &runs, tiling);
            assert!(
                is_nearest(&made, &small, factor, LAID),
                "× {factor}, {tiling:?}"
            );
        }
    }
    // Each pixel twice as large is the mean of the two columns four times as large that it
    // covers: of the 4 × 4 of a pixel that rise by 0.01 a column, the first two or the last two.
    let rising = nearest4(0.0, 0.01, &count);
    let runs: [Run<'_>; 5] = [&rising, &rising, &rising, &rising, &rising];
    let made = upscaled(&small, 2, 0.0, &runs, TILING);
    for (index, pixel) in (0_u32..).zip(&made.data) {
        let (x, y) = (index % made.width, index / made.width);
        let rise = if x.is_multiple_of(2) { 0.005 } else { 0.025 };
        let wanted = small.data[at(50, x / 2, y / 2)].map(|value| value + rise);
        assert!(near(*pixel, wanted, LAID), "at ({x}, {y})");
    }
}

#[test]
fn realesr_general_runs_a_picture_of_720p_whole_and_a_larger_one_in_tiles_of_512() {
    assert!(TILING.is_whole(1280, 720));
    assert!(TILING.is_whole(720, 1280));
    assert!(!TILING.is_whole(1281, 720));
    assert!(!TILING.is_whole(1280, 721));
    assert_eq!(
        TILING.span(1280, true),
        Span {
            starts: vec![0],
            tile: 1280,
            feather: 16,
        }
    );
    assert_eq!(TILING.span(1281, false).starts, [0, 496, 769]);
    assert_eq!(TILING.span(1920, false).starts, [0, 496, 992, 1408]);
    assert_eq!(TILING.span(1080, false).starts, [0, 496, 568]);
    assert_eq!(TILING.span(300, false).tile, 300);
}

#[test]
fn realesr_general_refuses_factors_but_two_three_and_four() {
    let small = picture(8, 8, |_, _| [0.5; 3]);
    let count = Cell::new(0);
    let fake = nearest4(0.0, 0.0, &count);
    let runs: [Run<'_>; 5] = [&fake, &fake, &fake, &fake, &fake];
    for factor in [0, 1, 5, 8] {
        let refused = esrgan_general::upscale(
            &small,
            factor,
            0.5,
            &runs,
            &mut |_: u32, _: &Plane<[f32; 3]>| -> Result<(), InferError> { Ok(()) },
            &mut |_: f64| {},
        );
        assert!(matches!(refused, Err(InferError::Run(_))), "× {factor}");
    }
    assert_eq!(count.get(), 0);
}

#[test]
fn tiles_overlap_their_neighbours_by_at_least_the_overlap_and_the_last_ends_with_the_side() {
    for (length, tile, overlap) in [
        (1281, 512, 16),
        (1013, 512, 16),
        (1009, 512, 16),
        (513, 512, 48),
        (1048, 512, 48),
        (50, 16, 4),
        (512, 512, 16),
        (100, 512, 16),
    ] {
        let starts = starts(length, tile, overlap);
        assert_eq!(starts[0], 0);
        if length <= tile {
            assert_eq!(starts, [0]);
            continue;
        }
        assert_eq!(starts.last().copied(), Some(length - tile));
        for pair in starts.windows(2) {
            assert!(
                pair[0] < pair[1] && pair[0] + tile >= pair[1] + overlap,
                "{length}, {tile}, {overlap}: {pair:?}"
            );
        }
    }
}

#[test]
fn the_weight_of_a_tile_rises_from_an_end_that_meets_another_and_every_sample_is_weighed() {
    let span = Span::over(0, 50, 16, 4);
    assert_eq!(span.starts, [0, 12, 24, 34]);
    let first = span.weights(0, 1);
    // No tile lies before the first: it is whole from its start.
    assert_eq!(
        [first[0], first[11], first[12], first[15]],
        [1.0, 1.0, 3.5 / 4.0, 0.5 / 4.0]
    );
    let second = span.weights(1, 1);
    assert_eq!(
        [second[0], second[3], second[4]],
        [0.5 / 4.0, 3.5 / 4.0, 1.0]
    );
    // Made four times as large, a tile's weight rises over four times the samples.
    let large = span.weights(1, 4);
    assert_eq!(large.len(), 64);
    assert_eq!(
        [large[0], large[15], large[16]],
        [0.5 / 16.0, 15.5 / 16.0, 1.0]
    );
    assert!(span.sums(50, 1).iter().all(|&sum| sum > 0.0));
    assert!(span.sums(50, 4).iter().all(|&sum| sum > 0.0));
    // Between two tiles alone, the weights sum to one.
    let sums = span.sums(50, 1);
    assert!(sums[12..16].iter().all(|&sum| (sum - 1.0).abs() <= LAID));
}

/// A fake `SCUNet` that gives back the tile that it is given, checking its size; it counts its
/// runs.
fn same(runs: &Cell<u32>) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| {
        runs.set(runs.get() + 1);
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 512, 512]);
        Ok(vec![output("output", vec![1, 3, 512, 512], data.to_vec())])
    }
}

#[test]
fn scunet_lays_its_tiles_back_into_the_picture_that_it_was_given() {
    for (width, height) in [(600, 400), (1100, 1000), (40, 30)] {
        let given = picture(width, height, |x, y| {
            [
                (x % 97) as f32 / 97.0,
                (y % 89) as f32 / 89.0,
                ((x + y) % 7) as f32 / 7.0,
            ]
        });
        let runs = Cell::new(0);
        let mut shares = Vec::new();
        let made = scunet::denoise(&given, &same(&runs), &Cancel::new(), &mut |share| {
            shares.push(share);
        })
        .unwrap();
        assert_eq!((made.width, made.height), (width, height));
        let tiles = scunet::span(width).starts.len() * scunet::span(height).starts.len();
        assert_eq!(runs.get() as usize, tiles);
        assert_eq!(shares.last(), Some(&1.0));
        for (index, (pixel, was)) in made.data.iter().zip(&given.data).enumerate() {
            assert!(near(*pixel, *was, LAID), "{width} × {height} at {index}");
        }
    }
    assert_eq!(scunet::span(400).starts, [-24]);
    assert_eq!(scunet::span(600).starts, [-24, 112]);
    assert_eq!(scunet::span(1000).starts, [-24, 440, 512]);
}

#[test]
fn a_tile_of_scunet_past_the_edges_of_the_picture_reads_their_mirror() {
    assert_eq!(
        [-1, -3, 0, 3, 4, 6, 7].map(|index| reflected(index, 4)),
        [1, 3, 0, 3, 2, 0, 1]
    );
    assert_eq!([-5, 0, 9].map(|index| reflected(index, 1)), [0, 0, 0]);
    assert_eq!([-1, 2, 9].map(|index| reflected(index, 2)), [1, 0, 1]);
    let given = picture(100, 60, |x, y| [x as f32 / 100.0, y as f32 / 60.0, 0.5]);
    let Input::F32 { shape, data } = scunet::tile_of(&given, -24, -24) else {
        panic!("a tile is of floats");
    };
    assert_eq!(shape, [1, 3, 512, 512]);
    let pixels = 512 * 512;
    let red_green = |x: usize, y: usize| (data[y * 512 + x], data[pixels + y * 512 + x]);
    // (0, 0) of the tile is (−24, −24) of the picture, read at (24, 24); (130, 90) is
    // (106, 66), read at (92, 52); (50, 50) is (26, 26) itself.
    assert_eq!(red_green(0, 0), (24.0 / 100.0, 24.0 / 60.0));
    assert_eq!(red_green(130, 90), (92.0 / 100.0, 52.0 / 60.0));
    assert_eq!(red_green(50, 50), (26.0 / 100.0, 26.0 / 60.0));
}

#[test]
fn the_seams_of_scunet_are_feathered_over_its_overlap() {
    let given = picture(1000, 400, |_, _| [0.5; 3]);
    let runs = Cell::new(0_u32);
    // Each tile is made one value, 0.1 more than the tile before it.
    let level = |_: Vec<Input>| -> Ran {
        let tile = runs.get();
        runs.set(tile + 1);
        let value = 0.1 * tile as f32;
        Ok(vec![output(
            "output",
            vec![1, 3, 512, 512],
            vec![value; 3 * 512 * 512],
        )])
    };
    let made = scunet::denoise(&given, &level, &Cancel::new(), &mut |_| {}).unwrap();
    assert_eq!(runs.get(), 3);
    let row = &made.data[200 * 1000..201 * 1000];
    let steepest = row
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).abs())
        .fold(0.0_f32, f32::max);
    assert!(steepest <= FEATHERED, "{steepest}");
    assert_eq!(row[0][0], 0.0);
    assert!((row[999][0] - 0.2).abs() <= LAID);
    assert!(row
        .iter()
        .all(|pixel| (-LAID..=0.2 + LAID).contains(&pixel[0])));
}

#[test]
fn a_cancelled_denoising_or_detection_of_cuts_runs_nothing() {
    let cancel = Cancel::new();
    cancel.cancel();
    let runs = Cell::new(0);
    let counted = |_: Vec<Input>| -> Ran {
        runs.set(runs.get() + 1);
        Ok(Vec::new())
    };
    let given = picture(64, 64, |_, _| [0.5; 3]);
    let denoised = scunet::denoise(&given, &counted, &cancel, &mut |_| {});
    assert!(matches!(denoised, Err(InferError::Cancelled)));
    let frames = vec![[0_u8; transnet::FRAME]; 10];
    let cuts = transnet::probabilities(&frames, &counted, &cancel);
    assert!(matches!(cuts, Err(InferError::Cancelled)));
    assert_eq!(runs.get(), 0);
}

#[test]
fn a_cancelled_run_cancels_every_model_of_the_frames_that_runs_through_it() {
    let cancelled = |_: Vec<Input>| -> Ran { Err(InferError::Cancelled) };
    let given = picture(64, 48, |_, _| [0.5; 3]);
    assert!(matches!(
        rife::feature(&given, Scale::Full, &cancelled),
        Err(InferError::Cancelled)
    ));
    let feature = rife::Feature(vec![0.0; 4 * 128 * 128], (128, 128));
    assert!(matches!(
        rife::between(
            &given,
            &given,
            &feature,
            &feature,
            0.5,
            Scale::Full,
            &cancelled
        ),
        Err(InferError::Cancelled)
    ));
    let refusing: Run<'_> = &cancelled;
    let runs = [refusing; 5];
    let upscaled = esrgan_general::upscale(
        &given,
        4,
        0.3,
        &runs,
        &mut |_: u32, _: &Plane<[f32; 3]>| -> Result<(), InferError> { Ok(()) },
        &mut |_: f64| {},
    );
    assert!(matches!(upscaled, Err(InferError::Cancelled)));
    let denoised = scunet::denoise(&given, &cancelled, &Cancel::new(), &mut |_| {});
    assert!(matches!(denoised, Err(InferError::Cancelled)));
    let frames = vec![[0_u8; transnet::FRAME]; 10];
    assert!(matches!(
        transnet::probabilities(&frames, &cancelled, &Cancel::new()),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        depth::da2(&given, &cancelled),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        depth::vda_with(
            GRAPHS,
            std::slice::from_ref(&given),
            &[],
            &cancelled,
            &cancelled
        ),
        Err(InferError::Cancelled)
    ));
    assert!(matches!(
        normals::moge(&given, &cancelled),
        Err(InferError::Cancelled)
    ));
}

/// Frames whose first two bytes tell their place (its low byte, then its high byte).
fn numbered(count: usize) -> Vec<[u8; transnet::FRAME]> {
    (0..count)
        .map(|place| {
            let mut frame = [0_u8; transnet::FRAME];
            frame[0] = (place % 256) as u8;
            frame[1] = (place / 256) as u8;
            frame
        })
        .collect()
}

/// The place that the frame at `at` of a window of numbered frames tells.
fn place_of(window: &[u8], at: usize) -> usize {
    usize::from(window[at * transnet::FRAME]) + 256 * usize::from(window[at * transnet::FRAME + 1])
}

/// The logit of a cut that the fake gives the frame of `place`.
fn logit_of(place: usize) -> f32 {
    (place as f32 - 60.0) / 7.0
}

/// A fake `TransNetV2`: it keeps the places of the frames of each window that it is given, and
/// gives each frame the logit of its place as `single`; and a `many` of 50 each, before
/// `single` where the outputs are named (`by_name`), after it where they are not.
fn cuts(windows: &RefCell<Vec<Vec<usize>>>, by_name: bool) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| {
        let Input::U8 { shape, data } = &inputs[0] else {
            panic!("the frames are bytes");
        };
        assert_eq!(shape[..], [1, 100, 27, 48, 3]);
        let places: Vec<usize> = (0..100).map(|at| place_of(data, at)).collect();
        let logits = places.iter().copied().map(logit_of).collect();
        windows.borrow_mut().push(places);
        let (single_name, many_name) = if by_name {
            ("single", "many")
        } else {
            ("", "")
        };
        let single = output(single_name, vec![1, 100, 1], logits);
        let many = output(many_name, vec![1, 100, 1], vec![50.0; 100]);
        Ok(if by_name {
            vec![many, single]
        } else {
            vec![single, many]
        })
    }
}

#[test]
fn transnet_runs_windows_of_100_every_50_and_keeps_their_middles_the_ends_padded_with_copies() {
    for count in [1, 49, 50, 51, 120] {
        let frames = numbered(count);
        let windows = RefCell::new(Vec::new());
        let probabilities =
            transnet::probabilities(&frames, &cuts(&windows, true), &Cancel::new()).unwrap();
        let wanted: Vec<f32> = (0..count).map(|place| sigmoid(logit_of(place))).collect();
        assert_eq!(probabilities, wanted, "{count} frames");
        let seen = windows.borrow();
        assert_eq!(seen.len(), count.div_ceil(50));
        let padded: Vec<usize> = repeat_n(0, 25)
            .chain(0..count)
            .chain(repeat_n(count - 1, transnet::padding_after(count)))
            .collect();
        assert_eq!(padded.len(), 50 * seen.len() + 50);
        for (index, window) in seen.iter().enumerate() {
            assert_eq!(
                window[..],
                padded[50 * index..50 * index + 100],
                "{count} frames"
            );
        }
    }
    assert_eq!(
        [1, 49, 50, 51, 99, 100, 120].map(transnet::padding_after),
        [74, 26, 25, 74, 26, 25, 55]
    );
    let none = transnet::probabilities(&[], &cuts(&RefCell::new(Vec::new()), true), &Cancel::new());
    assert_eq!(none.unwrap(), [] as [f32; 0]);
}

#[test]
fn transnet_takes_single_by_its_name_and_else_by_its_place() {
    let frames = numbered(30);
    for by_name in [true, false] {
        let windows = RefCell::new(Vec::new());
        let probabilities =
            transnet::probabilities(&frames, &cuts(&windows, by_name), &Cancel::new()).unwrap();
        assert_eq!(probabilities.len(), 30);
        assert_eq!(probabilities[7], sigmoid(logit_of(7)), "by name {by_name}");
    }
}

#[test]
fn an_output_is_found_by_its_name_and_else_by_its_place_among_those_of_its_size() {
    let outputs = [
        output("a", vec![3], vec![1.0; 3]),
        output("b", vec![2], vec![2.0; 2]),
        output("c", vec![3], vec![3.0; 3]),
    ];
    assert_eq!(named(&outputs, "c", 0, 3, "c").unwrap(), [3.0; 3]);
    assert_eq!(named(&outputs, "x", 1, 3, "x").unwrap(), [3.0; 3]);
    assert_eq!(named(&outputs, "x", 0, 3, "x").unwrap(), [1.0; 3]);
    // A name of another size does not count.
    assert_eq!(named(&outputs, "b", 0, 3, "b").unwrap(), [1.0; 3]);
    assert!(matches!(
        named(&outputs, "x", 2, 3, "x"),
        Err(InferError::Run(_))
    ));
}

#[test]
fn depth_anything_v2_is_given_a_short_side_of_518_in_multiples_of_14() {
    assert_eq!(depth::da2_size(192, 108), (924, 518));
    assert_eq!(depth::da2_size(108, 192), (518, 924));
    assert_eq!(depth::da2_size(1920, 1080), (924, 518));
    assert_eq!(depth::da2_size(4096, 2160), (980, 518));
    assert_eq!(depth::da2_size(518, 518), (518, 518));
    assert_eq!(depth::da2_size(100, 1000), (518, 5180));
    // The graphs of VDA-S: 37 × 65 tokens of a picture of 910 × 518.
    assert_eq!(depth::VDA.tokens, (518 / 14) * (910 / 14));
    assert_eq!(
        (depth::VDA.size, depth::VDA.window, depth::VDA_OVERLAP),
        ((910, 518), 32, 10)
    );
}

#[test]
fn the_depth_of_depth_anything_v2_is_resized_back_to_its_picture() {
    let given = picture(192, 108, |_, _| [0.485, 0.456, 0.406]);
    let runs = Cell::new(0);
    let fake = |inputs: Vec<Input>| -> Ran {
        runs.set(runs.get() + 1);
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 518, 924]);
        // The picture is of the means of `ImageNet`: normalised, it is nothing.
        assert!(data.iter().all(|value| value.abs() <= RESIZED));
        Ok(vec![output(
            "predicted_depth",
            vec![1, 518, 924],
            vec![2.5; 518 * 924],
        )])
    };
    let made = depth::da2(&given, &fake).unwrap();
    assert_eq!((made.width, made.height), (192, 108));
    assert!(made
        .data
        .iter()
        .all(|&value| (value - 2.5).abs() <= RESIZED));
    assert_eq!(runs.get(), 1);
    let wrong = |_: Vec<Input>| -> Ran {
        Ok(vec![output(
            "predicted_depth",
            vec![1, 518, 518],
            vec![1.0; 518 * 518],
        )])
    };
    assert!(matches!(
        depth::da2(&given, &wrong),
        Err(InferError::Run(_))
    ));
}

#[test]
fn a_depth_aligned_to_the_frame_before_takes_its_scale_and_shift_by_least_squares() {
    let (width, height) = (64_u32, 40_u32);
    let own = Plane {
        width,
        height,
        data: (0..width * height)
            .map(|index| 0.1 + (index % width) as f32 / 64.0 + (index / width) as f32 / 128.0)
            .collect(),
    };
    let mut previous = Plane {
        data: own.data.iter().map(|&value| 1.7 * value + 0.3).collect(),
        ..own.clone()
    };
    let mut weights = Plane::new(width, height, 1.0_f32);
    // Where the flow failed, weighed 0: it does not move the fit.
    for y in 20..30 {
        for x in 20..40 {
            previous.data[at(width, x, y)] = 100.0;
            weights.data[at(width, x, y)] = 0.0;
        }
    }
    // The first rows are within the border left out: they do not count either.
    for x in 0..width {
        previous.data[at(width, x, 0)] = -50.0;
    }
    let mut made = own.clone();
    depth::align(&mut made, &previous, &weights);
    for (index, (&value, &was)) in made.data.iter().zip(&own.data).enumerate() {
        assert!((value - (1.7 * was + 0.3)).abs() <= ALIGNED, "at {index}");
    }
    // Planes of other sizes, or nothing weighed, leave it as it is.
    let mut untouched = own.clone();
    let other = Plane::new(32, 20, 1.0_f32);
    depth::align(&mut untouched, &other, &other);
    assert_eq!(untouched, own);
    depth::align(&mut untouched, &previous, &Plane::new(width, height, 0.0));
    assert_eq!(untouched, own);
    // A depth whose values are all alike takes the shift alone.
    let mut flat = Plane::new(width, height, 2.0_f32);
    let five = Plane::new(width, height, 5.0_f32);
    depth::align(&mut flat, &five, &Plane::new(width, height, 1.0));
    assert!(flat
        .data
        .iter()
        .all(|&value| (value - 5.0).abs() <= ALIGNED));
}

/// Small graphs of VDA-S for the tests: pictures of 28 × 14, features of two tokens of three
/// values, windows of four.
const GRAPHS: VdaGraphs = VdaGraphs {
    size: (28, 14),
    tokens: 2,
    channels: 3,
    window: 4,
};

/// A fake encoder of VDA-S of [`GRAPHS`]: every value of each of its four features is the
/// normalised red of the first pixel of its picture, plus the feature's place; it counts its
/// runs.
fn encoder(runs: &Cell<u32>) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| {
        runs.set(runs.get() + 1);
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 3, 14, 28]);
        let red = data[0];
        Ok((0..4)
            .map(|nth| output(&format!("f{nth}"), vec![1, 2, 3], vec![red + nth as f32; 6]))
            .collect())
    }
}

/// The depth that the fake head of VDA-S makes of a picture whose first feature is `red`, at
/// 28 × 14: `1 + red + x / 28` at each pixel, x across.
fn depth_of_red(red: f32) -> Vec<f32> {
    (0..14 * 28)
        .map(|at| 1.0 + red + (at % 28) as f32 / 28.0)
        .collect()
}

/// A fake head of VDA-S of [`GRAPHS`]: it checks that it is given the four features of four
/// pictures, keeps the first of each, and makes each picture's depth by [`depth_of_red`].
fn head_of_vda(reds: &RefCell<Vec<f32>>) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| {
        assert_eq!(inputs.len(), 4);
        let (_, first) = floats_of(&inputs[0]);
        for (nth, input) in inputs.iter().enumerate() {
            let (shape, data) = floats_of(input);
            assert_eq!(shape, [4, 2, 3]);
            for (values, own) in data.as_chunks::<6>().0.iter().zip(first.as_chunks::<6>().0) {
                assert!(values.iter().all(|&value| value == own[0] + nth as f32));
            }
        }
        let firsts: Vec<f32> = first
            .as_chunks::<6>()
            .0
            .iter()
            .map(|values| values[0])
            .collect();
        reds.borrow_mut().extend_from_slice(&firsts);
        let depth = firsts.iter().flat_map(|&red| depth_of_red(red)).collect();
        Ok(vec![output("depth", vec![4, 1, 14, 28], depth)])
    }
}

#[test]
fn a_window_of_video_depth_anything_is_fitted_to_the_depths_of_the_frames_it_shares() {
    let pictures: Vec<Plane<[f32; 3]>> = [0.2, 0.4, 0.6]
        .iter()
        .map(|&red| picture(20, 10, move |_, _| [red, 0.5, 0.5]))
        .collect();
    let (encodes, reds) = (Cell::new(0), RefCell::new(Vec::new()));
    let (run_encoder, run_head) = (encoder(&encodes), head_of_vda(&reds));
    // The first window: the depths as the head gives them, resized to the pictures.
    let first = depth::vda_with(GRAPHS, &pictures, &[], &run_encoder, &run_head).unwrap();
    assert_eq!(encodes.get(), 3);
    let firsts = reds.borrow().clone();
    // The head is given the last picture again to fill its window.
    assert_eq!((firsts.len(), firsts[3]), (4, firsts[2]));
    let raw: Vec<Plane<f32>> = firsts[..3]
        .iter()
        .map(|&red| {
            let depth = Plane {
                width: 28,
                height: 14,
                data: depth_of_red(red),
            };
            resized(&depth, 20, 10)
        })
        .collect();
    assert_eq!(first, raw);
    // The next window shares its first two frames with it: given their depths twice as large
    // and 3 more, every depth of the window is made so.
    let overlap: Vec<Plane<f32>> = raw[..2]
        .iter()
        .map(|depth| Plane {
            data: depth.data.iter().map(|&value| 2.0 * value + 3.0).collect(),
            ..depth.clone()
        })
        .collect();
    let second = depth::vda_with(GRAPHS, &pictures, &overlap, &run_encoder, &run_head).unwrap();
    assert_eq!(second.len(), 3);
    for (made, raw) in second.iter().zip(&raw) {
        for (&value, &was) in made.data.iter().zip(&raw.data) {
            assert!(
                (value - (2.0 * was + 3.0)).abs() <= FITTED,
                "{value} of {was}"
            );
        }
    }
    // A window larger than the head's, or sharing more than it holds, is refused; no pictures
    // give no depths.
    let five: Vec<Plane<[f32; 3]>> = (0..5).map(|_| picture(20, 10, |_, _| [0.5; 3])).collect();
    let refused = depth::vda_with(GRAPHS, &five, &[], &run_encoder, &run_head);
    assert!(matches!(refused, Err(InferError::Run(_))));
    let refused = depth::vda_with(GRAPHS, &pictures[..1], &overlap, &run_encoder, &run_head);
    assert!(matches!(refused, Err(InferError::Run(_))));
    let none = depth::vda_with(GRAPHS, &[], &[], &run_encoder, &run_head).unwrap();
    assert_eq!(none, [] as [Plane<f32>; 0]);
    assert_eq!(encodes.get(), 6);
}

#[test]
fn the_normals_of_the_depth_of_a_plane_are_those_of_the_plane_everywhere() {
    let (width, height) = (64_u32, 48_u32);
    // An inverse depth that is linear across the picture is that of a plane; these values are
    // held by floats exactly.
    let (across, down) = (1.0 / 512.0, 1.0 / 256.0);
    let depth = Plane {
        width,
        height,
        data: (0..height)
            .flat_map(|y| (0..width).map(move |x| 1.0 + across * x as f32 + down * y as f32))
            .collect(),
    };
    // The plane's normal back towards the camera, in the axes of a surface map: of the
    // inverse depth `a x + b y + c` seen through a focal length f from the middle (m, n),
    // (−a f, b f, c − a (0.5 − m) − b (0.5 − n)).
    let focal = 32.0 / 30.0_f64.to_radians().tan();
    let (a, b) = (f64::from(across), f64::from(down));
    let plane = [
        -a * focal,
        b * focal,
        1.0 - a * (0.5 - 32.0) - b * (0.5 - 24.0),
    ];
    let length = plane.iter().map(|value| value * value).sum::<f64>().sqrt();
    let wanted = plane.map(|value| (value / length) as f32);
    let made = normals::of_depth(&depth);
    assert_eq!((made.width, made.height), (width, height));
    for (index, normal) in made.data.iter().enumerate() {
        assert!(
            near(*normal, wanted, PLANAR),
            "at {index}: {normal:?} for {wanted:?}"
        );
    }
    // A plane that faces the camera, and a picture one pixel wide, face the viewer.
    let facing = normals::of_depth(&Plane::new(10, 8, 0.5));
    assert!(facing.data.iter().all(|&normal| normal == normals::FACING));
    let thin = normals::of_depth(&Plane::new(1, 8, 0.5));
    assert!(thin.data.iter().all(|&normal| normal == normals::FACING));
    let none = normals::of_depth(&Plane {
        width: 0,
        height: 0,
        data: Vec::new(),
    });
    assert_eq!(none.data, [] as [[f32; 3]; 0]);
}

#[test]
fn the_normals_of_moge_are_turned_from_the_axes_of_its_camera_into_those_of_a_surface_map() {
    let given = picture(8, 6, |x, _| [x as f32 / 8.0, 0.5, 0.25]);
    let pixels = 48;
    for by_name in [true, false] {
        let fake = |inputs: Vec<Input>| -> Ran {
            assert_eq!(inputs.len(), 2);
            let (shape, data) = floats_of(&inputs[0]);
            assert_eq!(shape, [1, 3, 6, 8]);
            assert_eq!(data[7], 7.0 / 8.0);
            let Input::I64 { shape, data } = &inputs[1] else {
                panic!("the tokens are an integer");
            };
            assert_eq!((shape.len(), data.as_slice()), (0, [1800].as_slice()));
            // In `OpenCV`'s axes: the left half faces the camera, the right half is turned to
            // the right and up.
            let normal = (0..pixels)
                .flat_map(|at| {
                    if at % 8 < 4 {
                        [0.0, 0.0, -1.0]
                    } else {
                        [0.6, -0.8, 0.0]
                    }
                })
                .collect();
            let name = |name: &'static str| if by_name { name } else { "" };
            Ok(vec![
                output(name("points"), vec![1, 6, 8, 3], vec![9.0; 3 * pixels]),
                output(name("normal"), vec![1, 6, 8, 3], normal),
                output(name("mask"), vec![1, 6, 8], vec![0.25; pixels]),
                output(name("metric_scale"), vec![1], vec![1.5]),
            ])
        };
        let surface = normals::moge_surface(&given, &fake).unwrap();
        for (index, normal) in surface.normals.data.iter().enumerate() {
            let wanted = if index % 8 < 4 {
                [0.0, 0.0, 1.0]
            } else {
                [0.6, 0.8, 0.0]
            };
            assert!(
                near(*normal, wanted, TURNED),
                "by name {by_name}, at {index}"
            );
        }
        assert_eq!(surface.mask.data, vec![0.25; pixels]);
        assert_eq!(normals::moge(&given, &fake).unwrap(), surface.normals);
    }
    let points_alone = |_: Vec<Input>| -> Ran {
        Ok(vec![output(
            "points",
            vec![1, 6, 8, 3],
            vec![9.0; 3 * pixels],
        )])
    };
    assert!(matches!(
        normals::moge(&given, &points_alone),
        Err(InferError::Run(_))
    ));
}
