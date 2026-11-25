//! A picture of the mosaic of camera raw that the engine develops itself
//! (`PictureFormat::Mosaic`, `ProRes` RAW) drawn by the compositor: developed on the card as it
//! is uploaded, and drawn as the picture of half floats that the processor develops it into
//! (`NativePicture::developed`) is drawn, in each way of demosaicing and with its area cut out.
//! Without an adapter the tests are skipped, unless `COLUMBINA_REQUIRE_GPU` is 1. Not run yet:
//! the bound below is a guess, to be set on the first run against a card.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "places of sites, made samples of a sensor"
)]

use std::sync::Arc;

use columbina_compose::{
    gpu_for_tests, Compositor, Gpu, LayerColor, Scene, SceneLayer, Source, Target, Transform,
};
use columbina_media::columbina_raw::colour::{xyz_from_rgb, D65, REC2020};
use columbina_media::columbina_raw::{
    Area, CameraColour, Cfa, Demosaic, Develop, Highlights, Mosaic, Sensor, SensorLevels,
};
use columbina_media::{NativePicture, PictureFormat, RawMosaic};

/// The most that a pixel drawn from the mosaic may be off the one drawn from the picture that
/// the processor developed, as a part of the pixel where it is above 1: both are drawn through
/// half floats, and the passes of the card work in floats of 32 bits as the processor does.
/// A guess, made a part of the value after a recovered highlight (Superpixel, Recover) came out
/// 0.0029 apart in all.
const MOST: f32 = 2e-3;

/// One pixel in so many may be further apart than [`MOST`]. Where the two ways of the
/// directional demosaic change alike but for the last bits of a float (0.051004589 across and
/// 0.051004708 down at a red site of this mosaic, its highlights recovered), the card and the
/// processor may take different ways, which moves that pixel and those beside it by the
/// difference of the two greens (0.014 of the value, 9 pixels of 1040).
const FEW: usize = 100;

/// A mosaic of RGGB of `width` × `height` sites, 12 bits, with a slope across, another down, an
/// edge and some noise, so that every way of demosaicing has something to do.
fn mosaic(width: u32, height: u32) -> Mosaic {
    let mut samples = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let slope = 200.0 + 2400.0 * x as f32 / width as f32 + 800.0 * y as f32 / height as f32;
            let edge = if x > width / 2 { 600.0 } else { 0.0 };
            let noise = ((x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)) % 61) as f32;
            let colour = match Cfa::Rggb.channel(x as usize, y as usize).index() {
                0 => 1.2,
                1 => 1.0,
                _ => 0.7,
            };
            samples.push(((slope + edge) * colour + noise).min(4095.0) as u16);
        }
    }
    Mosaic {
        width,
        height,
        cfa: Cfa::Rggb,
        bits: 12,
        samples,
    }
}

/// A sensor of 12 bits whose balanced colours are those of BT.2020, as a frame of `ProRes` RAW
/// says them, with an area cut out at an odd site where `area` is given.
fn sensor(area: Option<Area>) -> Sensor {
    Sensor {
        levels: SensorLevels::uniform(64.0, 4095.0),
        linearization: None,
        area,
        as_shot: [1.8, 1.0, 1.4],
        colour: CameraColour::ToXyzD65(xyz_from_rgb(REC2020, D65)),
        gain: 1.0,
    }
}

fn layer(picture: NativePicture) -> SceneLayer {
    SceneLayer {
        source: Source::Picture(Arc::new(picture), 0),
        transform: Transform::NONE,
        opacity: 1.0,
        color: LayerColor::default(),
        crop: columbina_compose::Crop::NONE,
        composite: columbina_compose::Composite::Normal,
    }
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

/// R, G and B of each pixel of a preview of a picture drawn alone, as the card wrote them.
fn drawn(gpu: &Arc<Gpu>, compositor: &mut Compositor, picture: NativePicture) -> Vec<[f32; 3]> {
    let (width, height) = (picture.width, picture.height);
    let scene = Scene {
        width,
        height,
        layers: vec![layer(picture)],
        ..Scene::default()
    };
    let target = Target::preview(gpu, width, height).unwrap();
    compositor.render(&scene, &target).unwrap();
    let texture = target.texture();
    let row = (width * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("mosaic test read"),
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
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for line in mapped.chunks(row as usize) {
        for pixel in line[..width as usize * 8].as_chunks::<8>().0 {
            let value = |at: usize| half_value(u16::from_le_bytes([pixel[at], pixel[at + 1]]));
            pixels.push([value(0), value(2), value(4)]);
        }
    }
    drop(mapped);
    buffer.unmap();
    pixels
}

#[test]
fn a_mosaic_is_drawn_as_the_picture_that_the_processor_develops_it_into() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let samples = Arc::new(mosaic(40, 26));
    let cut = Area {
        left: 1,
        top: 3,
        width: 34,
        height: 20,
    };
    for area in [None, Some(cut)] {
        let read = Arc::new(sensor(area));
        for demosaic in Demosaic::ALL {
            for highlights in [Highlights::Clip, Highlights::Recover] {
                let develop =
                    Develop::with(&read, read.as_shot, 0.5, highlights, demosaic).unwrap();
                let picture = NativePicture::of_mosaic(
                    0,
                    RawMosaic {
                        mosaic: Arc::clone(&samples),
                        sensor: Arc::clone(&read),
                        develop,
                    },
                )
                .unwrap();
                assert_eq!(picture.format, PictureFormat::Mosaic);
                let processor = picture.developed().unwrap().unwrap();
                assert_eq!(
                    (processor.width, processor.height),
                    (picture.width, picture.height)
                );
                let card = drawn(&gpu, &mut compositor, picture);
                let reference = drawn(&gpu, &mut compositor, processor);
                // How far each pixel is apart, by as much of its value as it is above 1: the
                // steps of half floats grow with the value, and what a recovered highlight is
                // lies beyond 1.
                let apart: Vec<f32> = card
                    .iter()
                    .zip(&reference)
                    .map(|(a, b)| {
                        [0, 1, 2]
                            .map(|i| (a[i] - b[i]).abs() / b[i].abs().max(1.0))
                            .into_iter()
                            .fold(0.0_f32, f32::max)
                    })
                    .collect();
                let far = apart.iter().filter(|&&value| value > MOST).count();
                assert!(
                    far * FEW <= apart.len(),
                    "{demosaic:?}, {highlights:?}, {area:?}: {far} of {} pixels more than \
                     {MOST} apart",
                    apart.len()
                );
            }
        }
    }
}
