//! The frames of an export read back with their chroma kept: 4:2:2 and 4:4:4 in 10 bits, and
//! 4:4:4 with alpha, beside the 4:2:0 that an export always read. Their luma is that of 4:2:0
//! to the bit; their chroma is that of each row (4:2:2) or of each pixel (4:4:4); and with alpha
//! the picture is nothing where no layer lies, its colours apart from its alpha. Without an
//! adapter the tests are skipped, unless `COLUMBINA_REQUIRE_GPU` is 1.

use std::sync::Arc;

use columbina_compose::{
    gpu_for_tests, ColorOp, Composite, Compositor, Crop, Gpu, LayerColor, Sampling, Scene,
    SceneLayer, Source, Stage, Target, Transform, YuvMatrix,
};
use columbina_media::{Alpha, NativePicture, Picture, PictureFormat};
use columbina_model::project::Rgba;

/// An orange and a blue, far from each other in luma and in both Cb and Cr.
const ORANGE: [u8; 4] = [200, 110, 40, 255];
const BLUE: [u8; 4] = [30, 60, 220, 255];

/// The size of the scenes: 64 × 36.
const WIDTH: u32 = 64;
const HEIGHT: u32 = 36;

/// A layer of one colour, cut by `crop`, at `opacity`.
fn coloured(colour: [u8; 4], crop: Crop, opacity: f32) -> SceneLayer {
    SceneLayer {
        source: Source::color(Rgba(colour)),
        transform: Transform::NONE,
        opacity,
        color: LayerColor::default(),
        crop,
        composite: Composite::Normal,
    }
}

fn scene(layers: Vec<SceneLayer>) -> Scene {
    Scene {
        width: WIDTH,
        height: HEIGHT,
        layers,
        ..Scene::default()
    }
}

/// R', G' and B' from 0 to 1 of a colour of 8 bits.
fn rgb_of(colour: [u8; 4]) -> [f64; 3] {
    [0, 1, 2].map(|channel| f64::from(colour[channel]) / 255.0)
}

/// The codes of 10 bits of Y', Cb and Cr of R'G'B' from 0 to 1, of limited range, by the matrix
/// of `kr` and `kb`, not rounded.
fn codes_by(rgb: [f64; 3], (kr, kb): (f64, f64)) -> [f64; 3] {
    let [r, g, b] = rgb;
    let y = kr * r + (1.0 - kr - kb) * g + kb * b;
    [
        64.0 + 876.0 * y,
        512.0 + 896.0 * (b - y) / (2.0 * (1.0 - kb)),
        512.0 + 896.0 * (r - y) / (2.0 * (1.0 - kr)),
    ]
}

/// [`codes_by`] BT.709.
fn codes_of(rgb: [f64; 3]) -> [f64; 3] {
    codes_by(rgb, YuvMatrix::Bt709.coefficients())
}

/// The frame of `scene` read back as an export of `sampling` in 10 bits reads it.
fn kept(
    gpu: &Arc<Gpu>,
    compositor: &mut Compositor,
    scene: &Scene,
    sampling: Sampling,
) -> NativePicture {
    let target = Target::export_sampled(gpu, scene.width, scene.height, 10, sampling).unwrap();
    assert_eq!(target.sampling(), Some(sampling));
    compositor.render(scene, &target).unwrap();
    let mut picture = NativePicture::default();
    target.read_native(&mut picture).unwrap();
    picture
}

/// The frame of `scene` as an export of 4:2:0 in 10 bits reads it.
fn halved(gpu: &Arc<Gpu>, compositor: &mut Compositor, scene: &Scene) -> Picture {
    let target = Target::export(gpu, scene.width, scene.height, 10).unwrap();
    compositor.render(scene, &target).unwrap();
    let mut picture = Picture::default();
    target.read_picture(&mut picture).unwrap();
    picture
}

/// The codes of Cb and Cr of the sample of chroma of 4:2:0 that the pixel lies in.
fn halved_chroma(picture: &Picture, x: u32, y: u32) -> [u16; 2] {
    let at = (y as usize / 2) * picture.chroma_stride + (x as usize / 2) * 4;
    let word = |at: usize| u16::from_le_bytes([picture.chroma[at], picture.chroma[at + 1]]) >> 6;
    [word(at), word(at + 2)]
}

/// The alpha of a pixel, from 0 to 65535.
fn alpha_at(picture: &NativePicture, x: u32, y: u32) -> u16 {
    let at = y as usize * picture.luma_stride + 2 * x as usize;
    u16::from_le_bytes([picture.alpha_plane[at], picture.alpha_plane[at + 1]])
}

#[track_caller]
fn assert_codes(picture: &NativePicture, (x, y): (u32, u32), wanted: [f64; 3], most: f64) {
    let codes = picture.ycc(x, y);
    for part in 0..3 {
        assert!(
            (f64::from(codes[part]) - wanted[part]).abs() <= most,
            "{:?} at ({x}, {y}): {codes:?}, not {wanted:?}",
            picture.format
        );
    }
}

/// Orange above and blue from row 17 down: the two rows of a pair of 4:2:0 are of two colours.
fn two_rows() -> Scene {
    let below = Crop {
        top: 17.0 / f64::from(HEIGHT),
        ..Crop::NONE
    };
    scene(vec![
        coloured(ORANGE, Crop::NONE, 1.0),
        coloured(BLUE, below, 1.0),
    ])
}

#[test]
fn an_export_that_keeps_its_chroma_has_the_luma_of_4_2_0_and_the_chroma_of_each_row() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let scene = two_rows();
    let (orange, blue) = (codes_of(rgb_of(ORANGE)), codes_of(rgb_of(BLUE)));
    let halved = halved(&gpu, &mut compositor, &scene);
    for sampling in [Sampling::Yuv422, Sampling::Yuv444, Sampling::Yuva444] {
        let picture = kept(&gpu, &mut compositor, &scene, sampling);
        let (across, down) = sampling.chroma_shift();
        assert_eq!(
            (picture.width, picture.height, picture.bits),
            (WIDTH, HEIGHT, 10)
        );
        assert_eq!(
            picture.format,
            if across == 1 {
                PictureFormat::P216
            } else {
                PictureFormat::P416
            }
        );
        assert_eq!(picture.format.chroma_shift(), (across, down));
        assert_eq!(picture.chroma_size(), (WIDTH >> across, HEIGHT));
        assert_eq!(picture.matrix, YuvMatrix::Bt709);
        assert_eq!(picture.range, columbina_compose::ColorRange::Limited);
        assert_eq!(picture.chroma_location, u8::from(across == 1));
        // Its planes are as long as their rows say.
        assert_eq!(picture.luma.len(), picture.luma_stride * HEIGHT as usize);
        assert_eq!(
            picture.chroma.len(),
            picture.chroma_stride * HEIGHT as usize
        );
        assert!(picture.chroma_stride >= (WIDTH as usize >> across) * 4);
        // The luma is that of the export of 4:2:0, to the bit.
        assert_eq!(picture.luma_stride, halved.luma_stride);
        assert!(picture.luma == halved.luma, "the luma of {sampling:?}");
        // Each row has the chroma of its own colour, the rows of the pair 16 and 17 too.
        for y in 0..HEIGHT {
            let wanted = if y < 17 { orange } else { blue };
            for x in [0, 1, 20, 21, WIDTH - 1] {
                assert_codes(&picture, (x, y), wanted, 1.0);
            }
        }
        if sampling.has_alpha() {
            // Opaque everywhere, where layers lie everywhere: to the bit within the canvas, and
            // at its edge to the step of the half floats of the canvas below 1 (65503 of
            // 65535), which is opaque in the 10 bits that a file keeps.
            assert_eq!(picture.alpha, Alpha::Straight);
            assert_eq!(picture.alpha_plane.len(), picture.luma.len());
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    let edge = x == 0 || y == 0 || x == WIDTH - 1 || y == HEIGHT - 1;
                    let least = if edge { 65503 } else { 65535 };
                    assert!(
                        alpha_at(&picture, x, y) >= least,
                        "at ({x}, {y}): {}",
                        alpha_at(&picture, x, y)
                    );
                }
            }
        } else {
            assert_eq!(picture.alpha, Alpha::Opaque);
            assert_eq!(picture.alpha_plane, Vec::<u8>::new());
        }
    }
    // 4:2:0 has one sample of chroma for the two rows: neither colour, but their mean.
    let [cb, cr] = halved_chroma(&halved, 20, 16).map(f64::from);
    let mean = [1, 2].map(|part| f64::midpoint(orange[part], blue[part]));
    assert!(
        (cb - mean[0]).abs() <= 1.0 && (cr - mean[1]).abs() <= 1.0,
        "{cb}, {cr}, not {mean:?}"
    );
    assert!((orange[1] - mean[0]).abs() > 100.0 && (orange[2] - mean[1]).abs() > 100.0);
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn chroma_of_4_2_2_lies_on_the_first_column_of_its_pair_as_that_of_4_2_0_does() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    // Orange, and blue from column 17 on.
    let right = Crop {
        left: 17.0 / f64::from(WIDTH),
        ..Crop::NONE
    };
    let scene = scene(vec![
        coloured(ORANGE, Crop::NONE, 1.0),
        coloured(BLUE, right, 1.0),
    ]);
    let (orange, blue) = (codes_of(rgb_of(ORANGE)), codes_of(rgb_of(BLUE)));
    let picture = kept(&gpu, &mut compositor, &scene, Sampling::Yuv422);
    let halved = halved(&gpu, &mut compositor, &scene);
    // The sample of columns 16 and 17 lies on column 16: of columns 15, 16 and 17, weighed 1,
    // 2, 1, three parts of orange and one of blue.
    let mixed = [1, 2].map(|part| (3.0 * orange[part] + blue[part]) / 4.0);
    for y in [0, 9, 18, HEIGHT - 1] {
        let codes = picture.ycc(16, y);
        assert!(
            (f64::from(codes[1]) - mixed[0]).abs() <= 1.0
                && (f64::from(codes[2]) - mixed[1]).abs() <= 1.0,
            "row {y}: {codes:?}, not {mixed:?}"
        );
        // The luma of each column is its own, and the samples about it are of one colour.
        assert_codes(&picture, (16, y), [orange[0], mixed[0], mixed[1]], 1.0);
        assert_codes(&picture, (17, y), [blue[0], mixed[0], mixed[1]], 1.0);
        assert_codes(&picture, (14, y), orange, 1.0);
        assert_codes(&picture, (18, y), blue, 1.0);
        // As 4:2:0 sites it, whose rows here are alike.
        assert_eq!(halved_chroma(&halved, 16, y), [codes[1], codes[2]]);
    }
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

/// A stage of one operation of `body`.
fn stage(body: &str) -> Stage {
    Stage {
        ops: vec![ColorOp {
            body: body.into(),
            ..ColorOp::default()
        }],
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "each part of the frame in turn")]
fn an_export_with_alpha_is_nothing_where_no_layer_lies_and_keeps_its_colours_apart() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    // Orange at half its opacity over the top half, nothing under it; blue, opaque, over the
    // bottom quarter; nothing between them.
    let top = Crop {
        bottom: 0.5,
        ..Crop::NONE
    };
    let bottom = Crop {
        top: 0.75,
        ..Crop::NONE
    };
    let mut scene = scene(vec![
        coloured(ORANGE, top, 0.5),
        coloured(BLUE, bottom, 1.0),
    ]);
    let (orange, blue) = (rgb_of(ORANGE), rgb_of(BLUE));
    let black = [64.0, 512.0, 512.0];
    let half = |alpha: u16| (32700..=32840).contains(&alpha);
    // Within the canvas: at its very edge a layer is a step of a half float short of whole.
    let places =
        |rows: std::ops::Range<u32>| rows.flat_map(|y| [1, 13, 40, WIDTH - 2].map(move |x| (x, y)));
    let with = kept(&gpu, &mut compositor, &scene, Sampling::Yuva444);
    assert_eq!(with.alpha, Alpha::Straight);
    for (x, y) in places(1..17) {
        // Half there, and orange as it is: its colour is not multiplied by its alpha.
        assert!(half(alpha_at(&with, x, y)), "{}", alpha_at(&with, x, y));
        assert_codes(&with, (x, y), codes_of(orange), 1.5);
    }
    for (x, y) in places(19..26) {
        assert_eq!(alpha_at(&with, x, y), 0, "at ({x}, {y})");
        assert_codes(&with, (x, y), black, 0.0);
    }
    for (x, y) in places(28..HEIGHT - 1) {
        assert_eq!(alpha_at(&with, x, y), 65535, "at ({x}, {y})");
        assert_codes(&with, (x, y), codes_of(blue), 1.0);
    }
    // Without alpha the same frame is laid over black, as every export was: the orange at half
    // its light, black where nothing lies.
    let without = kept(&gpu, &mut compositor, &scene, Sampling::Yuv444);
    assert_eq!(without.alpha, Alpha::Opaque);
    assert_eq!(without.alpha_plane, Vec::<u8>::new());
    for (x, y) in places(1..17) {
        assert_codes(&without, (x, y), codes_of(orange.map(|c| c * 0.5)), 1.5);
    }
    for (x, y) in places(19..26) {
        assert_codes(&without, (x, y), black, 0.0);
    }
    for (x, y) in places(28..HEIGHT - 1) {
        assert_codes(&without, (x, y), codes_of(blue), 1.0);
    }
    // The luma of the opaque part is the same either way.
    let row = 30 * with.luma_stride;
    assert_eq!(
        with.luma[row..row + 2 * WIDTH as usize],
        without.luma[row..row + 2 * WIDTH as usize]
    );
    // A stage over the canvas (the timeline grade) changes the colours themselves, not colours
    // multiplied by their alpha, and leaves the alpha: the orange at half its opacity is
    // inverted whole. And so does the output transform after it.
    scene.grade = stage("rgb = vec3<f32>(1.0) - rgb;");
    let inverted = |rgb: [f64; 3]| rgb.map(|c| 1.0 - c);
    let graded = kept(&gpu, &mut compositor, &scene, Sampling::Yuva444);
    for (x, y) in places(1..17) {
        assert!(half(alpha_at(&graded, x, y)));
        assert_codes(&graded, (x, y), codes_of(inverted(orange)), 1.5);
    }
    for (x, y) in places(19..26) {
        assert_eq!(alpha_at(&graded, x, y), 0);
    }
    for (x, y) in places(28..HEIGHT - 1) {
        assert_eq!(alpha_at(&graded, x, y), 65535);
        assert_codes(&graded, (x, y), codes_of(inverted(blue)), 1.0);
    }
    scene.output = stage("rgb = rgb * 0.5;");
    let put_out = kept(&gpu, &mut compositor, &scene, Sampling::Yuva444);
    for (x, y) in places(1..17) {
        assert!(half(alpha_at(&put_out, x, y)));
        let wanted = codes_of(inverted(orange).map(|c| c * 0.5));
        assert_codes(&put_out, (x, y), wanted, 1.5);
    }
    for (x, y) in places(28..HEIGHT - 1) {
        assert_eq!(alpha_at(&put_out, x, y), 65535);
        let wanted = codes_of(inverted(blue).map(|c| c * 0.5));
        assert_codes(&put_out, (x, y), wanted, 1.0);
    }
    // The same stages over a canvas without alpha, where the orange was laid over black first.
    let opaque = kept(&gpu, &mut compositor, &scene, Sampling::Yuv444);
    for (x, y) in places(1..17) {
        let wanted = codes_of(inverted(orange.map(|c| c * 0.5)).map(|c| c * 0.5));
        assert_codes(&opaque, (x, y), wanted, 1.5);
    }
    // An empty scene: nothing at all, with alpha; black without.
    let empty = self::scene(Vec::new());
    let nothing = kept(&gpu, &mut compositor, &empty, Sampling::Yuva444);
    assert!(nothing.alpha_plane.iter().all(|byte| *byte == 0));
    assert_codes(&nothing, (5, 5), black, 0.0);
    let dark = kept(&gpu, &mut compositor, &empty, Sampling::Yuv422);
    assert_codes(&dark, (5, 5), black, 0.0);
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn an_export_that_keeps_its_chroma_is_made_by_the_matrix_of_its_output_and_is_of_10_bits() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let scene = scene(vec![coloured(ORANGE, Crop::NONE, 1.0)]);
    for (matrix, sampling) in [
        (YuvMatrix::Bt2020, Sampling::Yuv422),
        (YuvMatrix::Bt2020, Sampling::Yuva444),
        (YuvMatrix::Bt601, Sampling::Yuv444),
    ] {
        let target = Target::export_sampled(&gpu, WIDTH, HEIGHT, 10, sampling).unwrap();
        target.set_matrix(matrix);
        compositor.render(&scene, &target).unwrap();
        let mut picture = NativePicture::default();
        target.read_native(&mut picture).unwrap();
        assert_eq!(picture.matrix, matrix);
        let wanted = codes_by(rgb_of(ORANGE), matrix.coefficients());
        assert_codes(&picture, (30, 20), wanted, 1.0);
    }
    // In 8 bits only 4:2:0 is read back; and each is read back as what it is.
    for sampling in [Sampling::Yuv422, Sampling::Yuv444, Sampling::Yuva444] {
        let refused = Target::export_sampled(&gpu, WIDTH, HEIGHT, 8, sampling).unwrap_err();
        assert_eq!(refused.reason(), "target", "{refused}");
    }
    let kept = Target::export_sampled(&gpu, WIDTH, HEIGHT, 10, Sampling::Yuv422).unwrap();
    compositor.render(&scene, &kept).unwrap();
    let refused = kept.read_picture(&mut Picture::default()).unwrap_err();
    assert_eq!(refused.reason(), "target", "{refused}");
    // An export of 4:2:0 read back as a native picture is the picture that it always was.
    for (bits, format) in [(8, PictureFormat::Nv12), (10, PictureFormat::P010)] {
        let target = Target::export(&gpu, WIDTH, HEIGHT, bits).unwrap();
        assert_eq!(target.sampling(), Some(Sampling::Yuv420));
        compositor.render(&scene, &target).unwrap();
        let mut picture = Picture::default();
        target.read_picture(&mut picture).unwrap();
        let mut native = NativePicture::default();
        target.read_native(&mut native).unwrap();
        assert_eq!((native.format, native.bits), (format, bits));
        assert!(native.luma == picture.luma && native.chroma == picture.chroma);
        assert_eq!(native.clone().into_picture().unwrap(), picture);
    }
    assert_eq!(Target::preview(&gpu, 8, 8).unwrap().sampling(), None);
    assert_eq!(gpu.uncaught_errors(), (0, None));
}
