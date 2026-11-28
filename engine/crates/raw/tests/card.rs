//! The developing on the graphics card held to the developing on the processor: the same
//! mosaics developed by both, in each way, behind each pattern.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::similar_names,
    reason = "places of sites as floats, codes of 16 bits from floats that are within them, \
              values that floats hold exactly, and what was seen, sent and wanted named so"
)]

use columbina_compose::{card_for_tests, Gpu};
use columbina_raw::card::{Developer, OUTPUT};
use columbina_raw::colour::{xyz_from_rgb, D65, REC2020};
use columbina_raw::{
    develop, Area, CameraColour, Cfa, Channel, Demosaic, Develop, Highlights, Linearization,
    Mosaic, Sensor, SensorLevels, XTrans,
};

// ---------------------------------------------------------------------------------------------
// The bounds of this file. Those marked MEASURED were guesses until the first run of the tests
// (2026-11-28, on a card through DX12), which gave what each says; each is kept.
// ---------------------------------------------------------------------------------------------

/// How far a value that the card developed may be from the value that the processor developed.
/// The card's is rounded to a half float (a part in 2048 of it: up to 2⁻¹⁰ below 4 and 2⁻⁹
/// from 4 to 8, where the highlights recovered at half a stop up lie), and its sums may be made
/// in another order or with a fused multiplication; where two directions change alike to the
/// last bit, the two may also choose differently, which in a smooth scene moves a value by less
/// than this. MEASURED: 1.95e-3 of the highlights recovered behind a Bayer pattern, the
/// rounding of half floats from 4 to 8, and 9.8e-4 elsewhere, behind X-Trans too; kept.
const CARD: f32 = 2e-3;

// ---------------------------------------------------------------------------------------------

/// A scene whose luminance waves and whose colour drifts slowly.
fn smooth(x: f32, y: f32) -> [f32; 3] {
    let light = 0.5 + 0.25 * (x / 6.0).sin() * (y / 8.0).cos();
    [
        light + 0.1 * (y / 15.0).sin(),
        light,
        light - 0.1 * (x / 13.0).cos(),
    ]
}

/// A camera whose gains are 1.9, 1 and 1.4, in codes of 12 bits above a black that is another
/// at each site of the period, with a matrix that mixes its colours.
fn sensor() -> Sensor {
    let mixing = [[0.9, 0.2, -0.1], [0.1, 1.1, -0.2], [-0.05, 0.3, 0.75]];
    Sensor {
        levels: SensorLevels {
            black: [240.0, 256.0, 250.0, 262.0],
            white: 4095.0,
        },
        linearization: None,
        area: None,
        as_shot: [1.9, 1.0, 1.4],
        colour: CameraColour::ToXyzD65(columbina_raw::colour::product(
            &xyz_from_rgb(REC2020, D65),
            &mixing,
        )),
        gain: 1.25,
    }
}

/// The smooth scene, brighter by `light`, as the camera of [`sensor`] sees it behind a pattern:
/// what is more than its sensor measures is full.
fn seen(width: u32, height: u32, cfa: Cfa, light: f32) -> Mosaic {
    let sensor = sensor();
    let mut samples = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let channel = cfa.channel(x, y).index();
            let value = smooth(x as f32, y as f32)[channel] * light / sensor.as_shot[channel];
            let black = sensor.levels.black[Cfa::site(x, y)];
            let code = black + value.min(1.0) * (sensor.levels.white - black);
            samples.push(code.round() as u16);
        }
    }
    Mosaic {
        width,
        height,
        cfa,
        bits: 12,
        samples,
    }
}

/// A half float as a float.
fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let fraction = f32::from(bits & 0x3ff);
    let value = match exponent {
        0 => fraction * 2_f32.powi(-24),
        31 if fraction == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + fraction / 1024.0) * 2_f32.powi(exponent - 15),
    };
    sign * value
}

/// The pixels of a developed texture, read back: red, green and blue of each, row after row.
fn read(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<[f32; 3]> {
    assert_eq!(texture.format(), OUTPUT);
    let (width, height) = (texture.width(), texture.height());
    let row = (width * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("columbina developed read"),
        size: u64::from(row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("columbina developed read"),
        });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue().submit([encoder.finish()]);
    let (sent, mapping) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = sent.send(result);
        });
    gpu.device()
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the card copies the pixels");
    mapping
        .recv()
        .expect("the mapping is answered")
        .expect("the buffer is mapped");
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .expect("the buffer is read")
        .to_vec();
    buffer.unmap();
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for line in bytes.chunks(row as usize) {
        for pixel in line[..width as usize * 8].as_chunks::<8>().0 {
            pixels.push([0, 2, 4].map(|at| half(u16::from_le_bytes([pixel[at], pixel[at + 1]]))));
        }
    }
    pixels
}

/// A mosaic developed on the card and on the processor, and how far the two are apart at most.
fn apart(gpu: &Gpu, developer: &Developer, mosaic: &Mosaic, sensor: &Sensor, how: &Develop) -> f32 {
    let wanted = develop(mosaic, sensor, how).unwrap();
    let texture = developer
        .develop(gpu.device(), gpu.queue(), mosaic, sensor, how)
        .unwrap();
    assert_eq!(
        (texture.width() as usize, texture.height() as usize),
        (wanted.width, wanted.height)
    );
    let drawn = read(gpu, &texture);
    assert_eq!(drawn.len(), wanted.pixels.len());
    let mut most = 0.0_f32;
    for (drawn, wanted) in drawn.iter().zip(&wanted.pixels) {
        for (drawn, wanted) in drawn.iter().zip(wanted) {
            most = most.max((drawn - wanted).abs());
        }
    }
    most
}

#[test]
fn the_card_develops_a_mosaic_as_the_processor_does_in_each_way_and_behind_each_pattern() {
    let Some(gpu) = card_for_tests() else {
        return;
    };
    let developer = Developer::new(gpu.device());
    let sensor = sensor();
    for cfa in Cfa::ALL {
        let mosaic = seen(64, 48, cfa, 1.0);
        for demosaic in Demosaic::ALL {
            let how = Develop::as_shot(&sensor, demosaic).unwrap();
            let far = apart(&gpu, &developer, &mosaic, &sensor, &how);
            assert!(far < CARD, "{demosaic:?} {cfa:?}: {far}");
        }
    }
}

#[test]
fn the_card_cuts_and_recovers_highlights_as_the_processor_does() {
    let Some(gpu) = card_for_tests() else {
        return;
    };
    let developer = Developer::new(gpu.device());
    let sensor = sensor();
    // Twice the light: much of the scene is more than the sensor measures.
    let mosaic = seen(64, 48, Cfa::Grbg, 2.0);
    for highlights in [Highlights::Clip, Highlights::Recover] {
        for demosaic in Demosaic::ALL {
            let how = Develop::with(&sensor, sensor.as_shot, 0.5, highlights, demosaic).unwrap();
            let far = apart(&gpu, &developer, &mosaic, &sensor, &how);
            assert!(far < CARD, "{demosaic:?} {highlights:?}: {far}");
        }
    }
}

#[test]
fn the_card_cuts_out_an_area_and_reads_a_table_as_the_processor_does() {
    let Some(gpu) = card_for_tests() else {
        return;
    };
    let developer = Developer::new(gpu.device());
    // An area of odd sizes that begins at an odd site, and a table that squares the codes.
    let table: Vec<u16> = (0..4096_u32)
        .map(|code| (code * code / 4095) as u16)
        .collect();
    let sensor = Sensor {
        area: Some(Area {
            left: 3,
            top: 1,
            width: 51,
            height: 37,
        }),
        linearization: Some(Linearization(table)),
        ..sensor()
    };
    for cfa in [Cfa::Rggb, Cfa::Gbrg] {
        let mosaic = seen(64, 48, cfa, 1.0);
        for demosaic in Demosaic::ALL {
            let how = Develop::as_shot(&sensor, demosaic).unwrap();
            let far = apart(&gpu, &developer, &mosaic, &sensor, &how);
            assert!(far < CARD, "{demosaic:?} {cfa:?}: {far}");
        }
    }
}

#[test]
fn the_card_refuses_what_the_processor_refuses() {
    let Some(gpu) = card_for_tests() else {
        return;
    };
    let developer = Developer::new(gpu.device());
    let sensor = Sensor {
        levels: SensorLevels::uniform(100.0, 100.0),
        ..sensor()
    };
    let mosaic = seen(8, 8, Cfa::Rggb, 1.0);
    let how = Develop::as_shot(&sensor, Demosaic::Superpixel).unwrap();
    assert_eq!(
        developer
            .develop(gpu.device(), gpu.queue(), &mosaic, &sensor, &how)
            .err(),
        develop(&mosaic, &sensor, &how).err()
    );
}

/// The layout of the X-Trans sensors from a site where a period begins.
fn xtrans() -> Cfa {
    let letters = ["ggrggb", "ggbggr", "brgrbg", "ggbggr", "ggrggb", "rbgbrg"];
    let rows: [[Channel; 6]; 6] = letters.map(|row| {
        let bytes = row.as_bytes();
        std::array::from_fn(|at| match bytes[at] {
            b'r' => Channel::Red,
            b'g' => Channel::Green,
            _ => Channel::Blue,
        })
    });
    Cfa::XTrans(XTrans::new(rows).unwrap())
}

#[test]
fn the_card_develops_a_mosaic_behind_xtrans_as_the_processor_does_in_each_way() {
    let Some(gpu) = card_for_tests() else {
        return;
    };
    let developer = Developer::new(gpu.device());
    let sensor = sensor();
    // Half as much light again: some of the scene is more than the sensor measures.
    for cfa in [xtrans(), xtrans().shifted(1, 4)] {
        let mosaic = seen(66, 48, cfa, 1.5);
        for highlights in [Highlights::Clip, Highlights::Recover] {
            for demosaic in Demosaic::ALL {
                let how =
                    Develop::with(&sensor, sensor.as_shot, 0.0, highlights, demosaic).unwrap();
                let far = apart(&gpu, &developer, &mosaic, &sensor, &how);
                assert!(far < CARD, "{demosaic:?} {highlights:?} {cfa:?}: {far}");
            }
        }
    }
}

#[test]
fn the_card_cuts_out_an_area_of_a_mosaic_behind_xtrans_as_the_processor_does() {
    let Some(gpu) = card_for_tests() else {
        return;
    };
    let developer = Developer::new(gpu.device());
    // An area that begins within a period, of sizes that are not of whole cells.
    let sensor = Sensor {
        area: Some(Area {
            left: 4,
            top: 1,
            width: 50,
            height: 41,
        }),
        ..sensor()
    };
    let mosaic = seen(64, 48, xtrans(), 1.0);
    for demosaic in Demosaic::ALL {
        let how = Develop::as_shot(&sensor, demosaic).unwrap();
        let far = apart(&gpu, &developer, &mosaic, &sensor, &how);
        assert!(far < CARD, "{demosaic:?}: {far}");
    }
}
