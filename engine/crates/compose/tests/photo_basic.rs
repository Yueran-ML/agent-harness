//! The node of the Photo tab of a photo (`grade::basic`) on the card: its sliders held to the
//! processor (`grade::evaluate_picture`), alone and with nodes after it, on a layer and over the
//! canvas; and a node at rest drawing the picture as it was, to the bit, reading no
//! neighbourhood. Without an adapter the tests are skipped, unless `COLUMBINA_REQUIRE_GPU` is 1.

#![allow(
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    reason = "places of pixels, as the card takes them; scenes and what they are to show"
)]

use std::sync::Arc;

use columbina_compose::grade::{evaluate_picture, stage_of, GradeOptions, NoLuts};
use columbina_compose::neighbourhood::half;
use columbina_compose::{
    card_for_tests, gpu_for_tests, ColorRange, Compositor, Gpu, LayerColor, Scene, SceneLayer,
    Source, Stage, Target, Transform,
};
use columbina_media::{NativePicture, PictureFormat};
use columbina_model::grade::{
    Basic, Corrector, Grade, Kind, Link, Node, NodeKind, Param, Port, OUTPUT, SOURCE,
};

/// The most that the card may be off the processor, and the most but for 1 in 1000 of the
/// values. The neighbourhoods go through textures of half floats (which the card may round
/// towards 0, the processor to the nearest), Texture multiplies the difference of two of them by
/// up to 1.5, and Dehaze divides by the light let through. Not measured yet: to be set on the
/// first run against a card, as the Blur palette's were.
const MOST: f32 = 1e-2;
const NEARLY: f32 = 5e-3;

fn link(from: &str, to: &str) -> Link {
    Link {
        from: from.into(),
        to: to.into(),
        kind: Port::Rgb,
        input: 0,
    }
}

/// The nodes in a row from the source to the output.
fn serial(nodes: Vec<Node>) -> Grade {
    let mut links = Vec::new();
    let mut from = SOURCE.to_owned();
    for node in &nodes {
        links.push(link(&from, &node.id));
        from.clone_from(&node.id);
    }
    links.push(link(&from, OUTPUT));
    let mut grade = Grade { nodes, links };
    grade.sort_links();
    assert!(grade.is_complete());
    grade
}

fn photo(set: impl FnOnce(&mut Basic)) -> Node {
    let mut basic = Basic::default();
    set(&mut basic);
    let mut node = Node::new("p", Kind::Photo);
    node.kind = NodeKind::Photo(Box::new(basic));
    node
}

fn corrector(id: &str, set: impl FnOnce(&mut Corrector)) -> Node {
    let mut node = Node::corrector(id);
    if let NodeKind::Corrector(corrector) = &mut node.kind {
        set(corrector);
    }
    node
}

fn layer(source: Source, grade: Stage) -> SceneLayer {
    SceneLayer {
        source,
        transform: Transform::NONE,
        opacity: 1.0,
        color: LayerColor {
            grade,
            ..LayerColor::default()
        },
        crop: columbina_compose::Crop::NONE,
        composite: columbina_compose::Composite::Normal,
    }
}

fn whole_scene(width: u32, height: u32, layers: Vec<SceneLayer>) -> Scene {
    Scene {
        width,
        height,
        layers,
        ..Scene::default()
    }
}

/// The half floats of the texture of a preview, R, G, B and A of each pixel, row after row.
fn halves(gpu: &Gpu, target: &Target) -> Vec<u16> {
    let texture = target.texture();
    let (width, height) = target.size();
    let row = (width * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("photo basic test read"),
        size: u64::from(row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
        },
        texture.size(),
    );
    gpu.queue().submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.device()
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    let mut out = Vec::with_capacity(width as usize * height as usize * 4);
    for line in mapped.chunks(row as usize) {
        for pair in line[..width as usize * 8].as_chunks::<2>().0 {
            out.push(u16::from_le_bytes(*pair));
        }
    }
    drop(mapped);
    buffer.unmap();
    out
}

/// The bits of the half float nearest `value`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
fn half_bits(value: f32) -> u16 {
    let value = half(value);
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    if value == 0.0 {
        return sign;
    }
    let exponent = ((bits >> 23) & 0xFF) as i32 - 127;
    if exponent < -14 {
        return sign | (value.abs() * 16_777_216.0) as u16;
    }
    sign | (((exponent + 15) as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

/// The value of a half float.
fn half_value(bits: u16) -> f32 {
    let exponent = i32::from((bits >> 10) & 0x1F);
    let fraction = f32::from(bits & 0x3FF);
    let size = match exponent {
        0 => fraction * 2.0_f32.powi(-24),
        _ => (1.0 + fraction / 1024.0) * 2.0_f32.powi(exponent - 15),
    };
    if bits & 0x8000 == 0 {
        size
    } else {
        -size
    }
}

/// A picture of half floats, opaque, whose pixel at (x, y) is `pixel`; and its pixels as the
/// card holds them.
fn float_picture(
    width: u32,
    height: u32,
    pixel: impl Fn(u32, u32) -> [f32; 3],
) -> (NativePicture, Vec<[f32; 3]>) {
    let stride = width as usize * 8;
    let mut luma = Vec::with_capacity(stride * height as usize);
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let rgb = pixel(x, y).map(half);
            pixels.push(rgb);
            for value in [rgb[0], rgb[1], rgb[2], 1.0] {
                luma.extend(half_bits(value).to_le_bytes());
            }
        }
    }
    let picture = NativePicture {
        width,
        height,
        format: PictureFormat::RgbaF16,
        bits: 16,
        range: ColorRange::Full,
        luma,
        luma_stride: stride,
        ..NativePicture::default()
    };
    (picture, pixels)
}

/// A hazy landscape of sorts: a bright, pale sky over a dark, textured ground, an edge between
/// them, a disc of shadow, stripes, and a faint noise.
fn landscape(width: u32, height: u32) -> impl Fn(u32, u32) -> [f32; 3] {
    move |x, y| {
        let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
        let noise = ((x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)) % 97) as f32 / 97.0 * 0.03;
        let stripes = if (x / 4 + y / 6) % 2 == 0 {
            0.06
        } else {
            -0.06
        };
        let disc = if (u - 0.3).powi(2) + (v - 0.75).powi(2) < 0.01 {
            -0.12
        } else {
            0.0
        };
        if v < 0.45 {
            let sky = 0.7 + 0.2 * v + noise;
            [sky, sky + 0.03, sky + 0.08]
        } else {
            let ground = 0.18 + 0.3 * u + stripes + disc + noise;
            [ground + 0.05, ground, (ground - 0.06).max(0.01)]
        }
    }
}

/// The R'G'B' of a preview of `scene`, as half floats the card wrote, row after row.
fn rgb_of(gpu: &Arc<Gpu>, compositor: &mut Compositor, scene: &Scene) -> Vec<[f32; 3]> {
    let target = Target::preview(gpu, scene.width, scene.height).unwrap();
    compositor.render(scene, &target).unwrap();
    halves(gpu, &target)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|[r, g, b, _]| [half_value(*r), half_value(*g), half_value(*b)])
        .collect()
}

/// How far apart two pictures are: the most, and the most but for the farthest 1 in 1000.
fn apart(card: &[[f32; 3]], processor: &[[f32; 3]]) -> (f32, f32) {
    assert_eq!(card.len(), processor.len());
    let mut offs: Vec<f32> = card
        .iter()
        .zip(processor)
        .flat_map(|(a, b)| [0, 1, 2].map(|i| (a[i] - b[i]).abs()))
        .collect();
    offs.sort_by(f32::total_cmp);
    let most = *offs.last().unwrap();
    let nearly = offs[offs.len() - 1 - offs.len() / 1000];
    (most, nearly)
}

/// Grades with the node of the Photo tab, each slider moved somewhere, and what each is called.
fn photo_grades() -> Vec<(&'static str, Grade)> {
    vec![
        (
            "white balance, exposure, contrast, vibrance and saturation",
            serial(vec![photo(|b| {
                b.temperature = 35.0;
                b.tint = -20.0;
                b.exposure = 0.7;
                b.contrast = 30.0;
                b.vibrance = 40.0;
                b.saturation = -15.0;
            })]),
        ),
        (
            "highlights and shadows",
            serial(vec![photo(|b| {
                b.highlights = -80.0;
                b.shadows = 70.0;
            })]),
        ),
        (
            "whites and blacks",
            serial(vec![photo(|b| {
                b.whites = -60.0;
                b.blacks = 45.0;
                b.exposure = 1.5;
            })]),
        ),
        (
            "texture and clarity",
            serial(vec![photo(|b| {
                b.texture = 80.0;
                b.clarity = 60.0;
            })]),
        ),
        (
            "texture and clarity lowered",
            serial(vec![photo(|b| {
                b.texture = -100.0;
                b.clarity = -70.0;
            })]),
        ),
        (
            "dehaze",
            serial(vec![photo(|b| {
                b.dehaze = 70.0;
                b.contrast = 10.0;
            })]),
        ),
        ("haze added", serial(vec![photo(|b| b.dehaze = -60.0)])),
        (
            "every slider, and correctors after it",
            serial(vec![
                photo(|b| {
                    b.temperature = -25.0;
                    b.exposure = -0.4;
                    b.contrast = -30.0;
                    b.highlights = -50.0;
                    b.shadows = 40.0;
                    b.whites = 20.0;
                    b.blacks = -20.0;
                    b.texture = 30.0;
                    b.clarity = 25.0;
                    b.dehaze = 35.0;
                    b.vibrance = 20.0;
                    b.saturation = 10.0;
                }),
                corrector("n1", |c| {
                    c.primaries.midtone_detail = Param::Fixed(30.0);
                }),
                corrector("n2", |c| c.primaries.saturation = Param::Fixed(60.0)),
            ]),
        ),
    ]
}

#[test]
fn the_node_of_the_photo_tab_on_the_card_is_that_of_the_processor() {
    let Some(gpu) = card_for_tests() else { return };
    eprintln!("on {} ({})", gpu.name(), gpu.backend());
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let options = GradeOptions::default();
    // A picture 1080 high, a pixel of it a pixel of the reference frame; and one 324 high, where
    // the filters of texture are narrower than a pixel.
    for (width, height) in [(384, 1080), (432, 324)] {
        let (picture, pixels) = float_picture(width, height, landscape(width, height));
        let picture = Arc::new(picture);
        let units = height as f32 / 1080.0;
        for (what, grade) in photo_grades() {
            let wanted = evaluate_picture(
                &grade,
                0.0,
                &options,
                &NoLuts,
                &|_, rgb| rgb,
                (width, height),
                &pixels,
                units,
            );
            let (changed, _) = apart(&wanted, &pixels);
            assert!(changed > 0.02, "{what}: the node changes only {changed}");
            let stage = stage_of(&grade, 0.0, &options, &NoLuts);
            let on_layer = whole_scene(
                width,
                height,
                vec![layer(
                    Source::Picture(Arc::clone(&picture), 0),
                    stage.clone(),
                )],
            );
            let (most, nearly) = apart(&rgb_of(&gpu, &mut compositor, &on_layer), &wanted);
            eprintln!("{what}, {width}×{height}, on a layer: at most {most} off, {nearly}");
            assert!(most < MOST && nearly < NEARLY, "{what}: {most}, {nearly}");
            let on_canvas = Scene {
                grade: stage,
                ..whole_scene(
                    width,
                    height,
                    vec![layer(
                        Source::Picture(Arc::clone(&picture), 0),
                        Stage::default(),
                    )],
                )
            };
            let (most, nearly) = apart(&rgb_of(&gpu, &mut compositor, &on_canvas), &wanted);
            eprintln!("{what}, {width}×{height}, over the canvas: at most {most} off, {nearly}");
            assert!(most < MOST && nearly < NEARLY, "{what}: {most}, {nearly}");
        }
    }
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn a_node_of_the_photo_tab_at_rest_draws_the_picture_as_it_was_to_the_bit() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let options = GradeOptions::default();
    let (picture, _) = float_picture(97, 61, landscape(97, 61));
    let picture = Arc::new(picture);
    let after = || corrector("n1", |c| c.primaries.contrast = Param::Fixed(1.3));
    for (with, without) in [
        (serial(vec![photo(|_| {})]), Grade::default()),
        (serial(vec![photo(|_| {}), after()]), serial(vec![after()])),
    ] {
        let drawn = |grade: &Grade, compositor: &mut Compositor| {
            let stage = stage_of(grade, 0.0, &options, &NoLuts);
            let scene = whole_scene(
                97,
                61,
                vec![layer(Source::Picture(Arc::clone(&picture), 0), stage)],
            );
            let target = Target::preview(&gpu, 97, 61).unwrap();
            compositor.render(&scene, &target).unwrap();
            halves(&gpu, &target)
        };
        assert_eq!(
            drawn(&with, &mut compositor),
            drawn(&without, &mut compositor)
        );
        assert_eq!(compositor.neighbourhood_bytes(), 0);
    }
    assert_eq!(gpu.uncaught_errors(), (0, None));
}
