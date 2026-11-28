//! The keys of nodes drawn for Object Removal: the size of the analysis, a picture drawn
//! stabilized put back where it lies in the source, and the key of a window drawn over the
//! upright picture of the source whatever the clip's transform. Without ffmpeg or a card the test
//! that draws is skipped, unless `COLUMBINA_REQUIRE_FFMPEG` and `COLUMBINA_REQUIRE_GPU` are 1.
//!
//! None of these has run yet: they were written without a build (2026-11-28).
//!
//! Bounds (guesses until run):
//!
//! | what | bound |
//! |---|---|
//! | the mean distance of the key drawn from the matte that the processor makes | 0.02 |
//! | the distance of the centre of the key drawn from the matte's, in pixels | 2 |

use std::sync::Arc;

use columbina_compose::grade::{evaluate_picture_showing, GradeOptions, Look, NoLuts, Show};
use columbina_model::grade::{
    Grade, Link, Node, NodeKind, Port, Window, WindowShape, OUTPUT, SOURCE,
};

use super::*;
use crate::grading::LutPlaces;
use crate::rpc;
use crate::test_media::{self, Sample};

/// How far the key drawn may be from the processor's matte, on the mean (see the table above).
const KEY_CLOSE: f32 = 0.02;

/// How far the centre of the key drawn may be from the matte's, in pixels.
const CENTRE_CLOSE: f32 = 2.0;

/// A grade of one corrector `n1`, with a circular window moved right and down from the middle
/// and made smaller, and its gain raised.
fn windowed() -> Grade {
    let mut node = Node::corrector("n1");
    if let NodeKind::Corrector(corrector) = &mut node.kind {
        let mut window = Window::new("w1", WindowShape::circular());
        window.transform.pan = 70.0.into();
        window.transform.tilt = 35.0.into();
        window.transform.size = 30.0.into();
        corrector.windows.push(window);
        corrector.primaries.gain.r = 1.5.into();
    }
    let link = |from: &str, to: &str| Link {
        from: from.into(),
        to: to.into(),
        kind: Port::Rgb,
        input: 0,
    };
    let mut grade = Grade {
        nodes: vec![node],
        links: vec![link(SOURCE, "n1"), link("n1", OUTPUT)],
    };
    grade.sort_links();
    assert!(grade.is_complete());
    grade
}

/// The centre of the key `key` of a picture `width` pixels wide: where its weight lies, in
/// pixels.
#[allow(
    clippy::cast_precision_loss,
    reason = "places of pixels of a small picture"
)]
fn centre(key: &[f32], width: usize) -> [f32; 2] {
    let mut sum = [0.0_f32; 2];
    let mut weight = 0.0_f32;
    for (at, value) in key.iter().enumerate() {
        sum[0] += value * (at % width) as f32;
        sum[1] += value * (at / width) as f32;
        weight += value;
    }
    assert!(weight > 0.0, "the key is empty");
    [sum[0] / weight, sum[1] / weight]
}

#[test]
fn the_analysis_is_of_the_upright_source_made_at_most_1280_long() {
    assert_eq!(fitted((1920, 1080), KEY_SIDE), (1280, 720));
    assert_eq!(fitted((3840, 2160), KEY_SIDE), (1280, 720));
    assert_eq!(fitted((4096, 2160), KEY_SIDE), (1280, 675));
    // Never larger: a small picture is as it is.
    assert_eq!(fitted((360, 640), KEY_SIDE), (360, 640));
    assert_eq!(fitted((1080, 1920), KEY_SIDE), (720, 1280));
    assert_eq!(fitted((0, 0), KEY_SIDE), (1, 1));
    let video = |width, height, rotation| VideoFacts {
        still: false,
        width,
        height,
        rate: columbina_model::Rate { num: 25, den: 1 },
        codec: "h264".into(),
        bits: 8,
        rotation,
        mirror: false,
        color: None,
    };
    assert_eq!(analysis_size(&video(1920, 1080, 0)), (1280, 720));
    assert_eq!(analysis_size(&video(1920, 1080, 90)), (720, 1280));
    assert_eq!(analysis_size(&video(640, 360, -90)), (360, 640));
}

#[test]
fn what_a_stabilizer_moved_is_put_back_where_it_lies_in_the_source() {
    // A picture of 8 × 2, white in its column 5 alone; the stabilizer moved the source a quarter
    // of its width to the right, so that column 5 drawn is column 3 of the source.
    let (width, height) = (8_u32, 2_u32);
    let drawn: Vec<[f32; 4]> = (0..width * height)
        .map(|at| {
            if at % width == 5 {
                [1.0; 4]
            } else {
                [0.0, 0.0, 0.0, 1.0]
            }
        })
        .collect();
    let right = [[1.0, 0.0, 0.25], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let back = unstabilized(&drawn, (width, height), &right);
    for y in 0..height {
        for x in 0..width {
            let got = back[(y * width + x) as usize][0];
            let wanted = if x == 3 { 1.0 } else { 0.0 };
            assert!((got - wanted).abs() < 1e-6, "({x}, {y}): {got}");
        }
    }
    // Where the matrix leads beyond the picture, nothing.
    for y in 0..height {
        for x in 6..width {
            assert_eq!(back[(y * width + x) as usize], [0.0; 4]);
        }
    }
    // A picture of another size than it says is nothing.
    assert_eq!(
        unstabilized(&drawn[1..], (width, height), &right),
        vec![[0.0_f32; 4]; (width * height) as usize]
    );
}

#[test]
#[allow(clippy::cast_precision_loss, reason = "counts of pixels made a mean")]
fn the_key_of_a_window_is_drawn_over_the_upright_source_whatever_the_clip_s_transform() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let Some(made) = test_media::media(Sample::Portrait) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::sample();
    {
        let media = &mut *project.media[0];
        media.path = made.path.to_string_lossy().into_owned();
        media.facts = columbina_media::probe(&made.path).unwrap();
    }
    let grade = windowed();
    {
        // The clip moved, shrunk, turned and half seen on a timeline of another shape: none of
        // it is of the key.
        let clip = &mut project.timelines[0].tracks[0].clips[0];
        clip.grade = grade.clone();
        clip.transform.x = 0.3.into();
        clip.transform.y = (-0.1).into();
        clip.transform.scale = 0.5.into();
        clip.transform.rotation = 20.0.into();
        clip.transform.opacity = 0.5.into();
    }
    let project = Arc::new(project);
    let probe = Probe::new(
        crate::gpu::Graphics::new(),
        LutPlaces::with_library(dir.path(), vec![]),
    );
    let of = KeyOf {
        timeline: "t1",
        clip: "c1",
        node: "n1",
        fusion: false,
        frame: 10,
        picture: true,
    };
    let keyed = probe.draw_key(&project, &of).unwrap();
    // The source is 640 × 360 turned a quarter: upright, 360 × 640, as it is.
    assert_eq!((keyed.width, keyed.height), (360, 640));
    let count = (keyed.width * keyed.height) as usize;
    assert_eq!(keyed.key.len(), count);
    // The matte that the grade makes over the source's own upright picture, on the processor.
    let pixels = vec![[0.25_f32; 3]; count];
    let look = Look {
        node: "n1".into(),
        show: Show::Matte,
    };
    let wanted = evaluate_picture_showing(
        &grade,
        0.0,
        &GradeOptions::default(),
        &NoLuts,
        &|_, colour| colour,
        (keyed.width, keyed.height),
        &pixels,
        640.0 / 1080.0,
        Some(&look),
    );
    let mean = keyed
        .key
        .iter()
        .zip(&wanted)
        .map(|(got, want)| (got - want[0]).abs())
        .sum::<f32>()
        / count as f32;
    assert!(
        mean <= KEY_CLOSE,
        "the key is {mean} from the matte on the mean"
    );
    let drawn = centre(&keyed.key, keyed.width as usize);
    let matte: Vec<f32> = wanted.iter().map(|pixel| pixel[0]).collect();
    let reference = centre(&matte, keyed.width as usize);
    let apart = (drawn[0] - reference[0]).hypot(drawn[1] - reference[1]);
    assert!(apart <= CENTRE_CLOSE, "{drawn:?} and {reference:?}");
    // The window is right of the middle and below it: the centre of the key is there.
    assert!(drawn[0] > 180.0 && drawn[1] > 320.0, "{drawn:?}");
    // The picture that the node is given is the source's, over the same canvas.
    let picture = keyed.picture.unwrap();
    assert_eq!(picture.len(), count);
    let light = picture.iter().map(|pixel| pixel[1]).sum::<f32>() / count as f32;
    assert!(light > 0.01, "the picture is black");
    // A node that is not there, and a frame where the clip is not seen, are refused.
    for wrong in [
        KeyOf { node: "n9", ..of },
        KeyOf { frame: 500, ..of },
        KeyOf { clip: "c2", ..of },
    ] {
        let fault = probe.draw_key(&project, &wrong).unwrap_err();
        assert_eq!(fault.code, rpc::INVALID_PARAMS, "{wrong:?}");
    }
}
