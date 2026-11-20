//! The canvas of an export made the size of the pictures of its file on the card: fitted,
//! filled or stretched, each pixel the mean of what it covers of the canvas, and then made
//! Y'CbCr as the canvas of any export is. Without an adapter the tests are skipped, unless
//! `COLUMBINA_REQUIRE_GPU` is 1.

use std::sync::Arc;

use columbina_compose::{
    gpu_for_tests, Composite, Compositor, Crop, Gpu, LayerColor, Sampling, Scaling, Scene,
    SceneLayer, Source, Target, Transform, YuvMatrix,
};
use columbina_media::{NativePicture, Picture};
use columbina_model::project::Rgba;

const ORANGE: [u8; 4] = [200, 110, 40, 255];
const BLUE: [u8; 4] = [30, 60, 220, 255];
const BLACK: [f64; 3] = [64.0, 512.0, 512.0];

/// A layer of one colour, cut by `crop`.
fn coloured(colour: [u8; 4], crop: Crop) -> SceneLayer {
    SceneLayer {
        source: Source::color(Rgba(colour)),
        transform: Transform::NONE,
        opacity: 1.0,
        color: LayerColor::default(),
        crop,
        composite: Composite::Normal,
    }
}

/// A canvas of 64 × 36: orange over its left half, blue over its right.
fn halves() -> Scene {
    let right = Crop {
        left: 0.5,
        ..Crop::NONE
    };
    Scene {
        width: 64,
        height: 36,
        layers: vec![coloured(ORANGE, Crop::NONE), coloured(BLUE, right)],
        ..Scene::default()
    }
}

/// The codes of 10 bits of Y', Cb and Cr of a colour of 8 bits, by BT.709 of limited range.
fn codes_of(colour: [u8; 4]) -> [f64; 3] {
    let [r, g, b] = [0, 1, 2].map(|channel| f64::from(colour[channel]) / 255.0);
    let (kr, kb) = YuvMatrix::Bt709.coefficients();
    let y = kr * r + (1.0 - kr - kb) * g + kb * b;
    [
        64.0 + 876.0 * y,
        512.0 + 896.0 * (b - y) / (2.0 * (1.0 - kb)),
        512.0 + 896.0 * (r - y) / (2.0 * (1.0 - kr)),
    ]
}

/// The frame of `scene` read back as pictures of `picture` in 4:4:4 of 10 bits, scaled so.
fn scaled(
    gpu: &Arc<Gpu>,
    compositor: &mut Compositor,
    scene: &Scene,
    picture: (u32, u32),
    scaling: Scaling,
    sampling: Sampling,
) -> NativePicture {
    let target = Target::export_scaled(
        gpu,
        scene.width,
        scene.height,
        10,
        sampling,
        picture,
        scaling,
    )
    .unwrap();
    assert_eq!(target.size(), (scene.width, scene.height));
    assert_eq!(target.picture_size(), Some(picture));
    compositor.render(scene, &target).unwrap();
    let mut read = NativePicture::default();
    target.read_native(&mut read).unwrap();
    assert_eq!((read.width, read.height), picture);
    read
}

#[track_caller]
fn assert_codes(picture: &NativePicture, (x, y): (u32, u32), wanted: [f64; 3], most: f64) {
    let codes = picture.ycc(x, y);
    for part in 0..3 {
        assert!(
            (f64::from(codes[part]) - wanted[part]).abs() <= most,
            "at ({x}, {y}): {codes:?}, not {wanted:?}"
        );
    }
}

/// The alpha of a pixel, from 0 to 65535.
fn alpha_at(picture: &NativePicture, x: u32, y: u32) -> u16 {
    let at = y as usize * picture.luma_stride + 2 * x as usize;
    u16::from_le_bytes([picture.alpha_plane[at], picture.alpha_plane[at + 1]])
}

#[test]
fn the_parts_of_a_canvas_and_of_a_picture_are_those_of_each_way_to_scale() {
    let near = |got: [f64; 4], wanted: [f64; 4]| {
        got.iter()
            .zip(&wanted)
            .all(|(got, wanted)| (got - wanted).abs() < 1e-9)
    };
    let hd = (1920, 1080);
    // The same shape: the whole over the whole, however it is scaled.
    for scaling in [Scaling::Fit, Scaling::Fill, Scaling::Stretch] {
        let (from, to) = scaling.parts(hd, (1280, 720));
        assert!(near(from, [0.0, 0.0, 1920.0, 1080.0]), "{scaling:?}");
        assert!(near(to, [0.0, 0.0, 1280.0, 720.0]), "{scaling:?}");
    }
    // A wide canvas into an upright picture: fitted, across its middle, with bars above and
    // below; filled, the middle of the canvas over all of it; stretched, the whole over the
    // whole.
    let upright = (1080, 1920);
    let (from, to) = Scaling::Fit.parts(hd, upright);
    assert!(near(from, [0.0, 0.0, 1920.0, 1080.0]));
    assert!(near(to, [0.0, 656.0, 1080.0, 1264.0]), "{to:?}");
    let (from, to) = Scaling::Fill.parts(hd, upright);
    assert!(near(from, [656.25, 0.0, 1263.75, 1080.0]), "{from:?}");
    assert!(near(to, [0.0, 0.0, 1080.0, 1920.0]));
    let (from, to) = Scaling::Stretch.parts(hd, upright);
    assert!(near(from, [0.0, 0.0, 1920.0, 1080.0]));
    assert!(near(to, [0.0, 0.0, 1080.0, 1920.0]));
    // An upright canvas into a wide picture: bars at its sides.
    let (_, to) = Scaling::Fit.parts(upright, hd);
    assert!(near(to, [656.0, 0.0, 1264.0, 1080.0]), "{to:?}");
    // What fits lies on whole pixels: 64 × 36 into 36 × 36 is 36 × 20, from row 8.
    let (_, to) = Scaling::Fit.parts((64, 36), (36, 36));
    assert!(near(to, [0.0, 8.0, 36.0, 28.0]), "{to:?}");
    assert_eq!(Scaling::default(), Scaling::Fit);
}

#[test]
#[allow(clippy::too_many_lines, reason = "each way to scale in turn")]
fn a_canvas_is_fitted_filled_or_stretched_to_the_pictures_of_its_file() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let scene = halves();
    let (orange, blue) = (codes_of(ORANGE), codes_of(BLUE));
    let plain = Sampling::Yuv444;
    // Half the size, of the same shape: every pixel the mean of the four that it covers, the
    // halves where they were, however it is scaled.
    for scaling in [Scaling::Fit, Scaling::Fill, Scaling::Stretch] {
        let half = scaled(&gpu, &mut compositor, &scene, (32, 18), scaling, plain);
        for y in [0, 9, 17] {
            for x in [0, 7, 15] {
                assert_codes(&half, (x, y), orange, 1.0);
                assert_codes(&half, (x + 16, y), blue, 1.0);
            }
        }
    }
    // Twice the size.
    let double = scaled(
        &gpu,
        &mut compositor,
        &scene,
        (128, 72),
        Scaling::Fit,
        plain,
    );
    for (x, y) in [(0, 0), (30, 35), (61, 71)] {
        assert_codes(&double, (x, y), orange, 1.0);
        assert_codes(&double, (x + 66, y), blue, 1.0);
    }
    // Into a square of 36 × 36. Fitted: the whole canvas across rows 8 to 27, black above and
    // below.
    let fitted = scaled(&gpu, &mut compositor, &scene, (36, 36), Scaling::Fit, plain);
    for x in [0, 10, 16, 20, 35] {
        for y in [0, 4, 7, 28, 31, 35] {
            assert_codes(&fitted, (x, y), BLACK, 0.0);
        }
        let wanted = if x < 18 { orange } else { blue };
        for y in [8, 9, 18, 26, 27] {
            assert_codes(&fitted, (x, y), wanted, 1.0);
        }
    }
    // Filled: the 36 columns in the middle of the canvas, 14 to 49, over all of it: orange to
    // column 17, blue from 18 on, on every row.
    let filled = scaled(
        &gpu,
        &mut compositor,
        &scene,
        (36, 36),
        Scaling::Fill,
        plain,
    );
    for y in [0, 17, 35] {
        for x in [0, 9, 16] {
            assert_codes(&filled, (x, y), orange, 1.0);
        }
        for x in [19, 26, 35] {
            assert_codes(&filled, (x, y), blue, 1.0);
        }
    }
    // Stretched: the whole canvas over all of it, the halves at its halves.
    let stretched = scaled(
        &gpu,
        &mut compositor,
        &scene,
        (36, 36),
        Scaling::Stretch,
        plain,
    );
    for y in [0, 17, 35] {
        for x in [0, 9, 16] {
            assert_codes(&stretched, (x, y), orange, 1.0);
        }
        for x in [19, 26, 35] {
            assert_codes(&stretched, (x, y), blue, 1.0);
        }
    }
    // With alpha the bars are nothing, and the picture opaque.
    let through = scaled(
        &gpu,
        &mut compositor,
        &scene,
        (36, 36),
        Scaling::Fit,
        Sampling::Yuva444,
    );
    for x in [0, 17, 35] {
        for y in [0, 7, 28, 35] {
            assert_eq!(alpha_at(&through, x, y), 0, "at ({x}, {y})");
        }
        // Whole within the canvas; at its very edge, a step of a half float short of it.
        for y in [8, 18, 27] {
            let edge = x == 0 || x == 35 || y == 8 || y == 27;
            let least = if edge { 65503 } else { 65535 };
            assert!(alpha_at(&through, x, y) >= least, "at ({x}, {y})");
        }
    }
    assert_codes(&through, (5, 18), orange, 1.0);
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn a_canvas_made_smaller_is_the_mean_of_what_each_pixel_covers() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    // Columns of orange and blue by turns, four pixels wide: at a quarter of the size each
    // pixel covers one colour; at an eighth, both alike, and is their mean.
    let mut layers = vec![coloured(ORANGE, Crop::NONE)];
    for stripe in (1..16).step_by(2) {
        let crop = Crop {
            left: f64::from(stripe) / 16.0,
            right: 1.0 - f64::from(stripe + 1) / 16.0,
            ..Crop::NONE
        };
        layers.push(coloured(BLUE, crop));
    }
    let scene = Scene {
        width: 64,
        height: 32,
        layers,
        ..Scene::default()
    };
    let (orange, blue) = (codes_of(ORANGE), codes_of(BLUE));
    let quarter = scaled(
        &gpu,
        &mut compositor,
        &scene,
        (16, 8),
        Scaling::Stretch,
        Sampling::Yuv444,
    );
    for x in 0..16 {
        let wanted = if x % 2 == 0 { orange } else { blue };
        assert_codes(&quarter, (x, 4), wanted, 1.0);
    }
    let eighth = scaled(
        &gpu,
        &mut compositor,
        &scene,
        (8, 4),
        Scaling::Stretch,
        Sampling::Yuv444,
    );
    // The mean of the two colours, in R'G'B', which their codes are straight lines of.
    let mean = [0, 1, 2].map(|part| f64::midpoint(orange[part], blue[part]));
    for x in 0..8 {
        assert_codes(&eighth, (x, 2), mean, 1.5);
    }
    // 4:2:0 in 8 bits and in 10 is scaled as well, and read back as a picture.
    for bits in [8, 10] {
        let target =
            Target::export_scaled(&gpu, 64, 32, bits, Sampling::Yuv420, (16, 8), Scaling::Fit)
                .unwrap();
        compositor.render(&scene, &target).unwrap();
        let mut picture = Picture::default();
        target.read_picture(&mut picture).unwrap();
        assert_eq!((picture.width, picture.height, picture.bits), (16, 8, bits));
        assert_eq!(picture.luma.len(), picture.luma_stride * 8);
        assert_eq!(picture.chroma.len(), picture.chroma_stride * 4);
    }
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn an_export_that_is_not_scaled_is_what_it_always_was() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let scene = halves();
    // The planes of an export of the size of its canvas, by each way to make one.
    for bits in [8, 10] {
        let plain = Target::export(&gpu, 64, 36, bits).unwrap();
        assert_eq!(plain.picture_size(), Some((64, 36)));
        compositor.render(&scene, &plain).unwrap();
        let mut was = Picture::default();
        plain.read_picture(&mut was).unwrap();
        let sampled = Target::export_sampled(&gpu, 64, 36, bits, Sampling::Yuv420).unwrap();
        compositor.render(&scene, &sampled).unwrap();
        let mut now = Picture::default();
        sampled.read_picture(&mut now).unwrap();
        assert!(now == was, "{bits} bits");
    }
    assert_eq!(Target::preview(&gpu, 8, 8).unwrap().picture_size(), None);
    assert_eq!(gpu.uncaught_errors(), (0, None));
}
