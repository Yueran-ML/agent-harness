//! Whole mosaics developed on the processor: scenes that are known, laid behind each of the
//! four patterns, and held to what they were once developed, in each of the three ways.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::similar_names,
    reason = "places of sites as floats, codes of 16 bits from floats that are within them, \
              values that floats hold exactly, and what was seen, sent and wanted named so"
)]

use columbina_raw::colour::{xyz_from_rgb, D65, REC2020};
use columbina_raw::{
    develop, CameraColour, Cfa, Demosaic, Develop, Developed, Highlights, Mosaic, Sensor,
    SensorLevels,
};

// ---------------------------------------------------------------------------------------------
// The bounds of this file. Those marked GUESS were written without the tests having run: they
// are to be set by what the first run says, and then kept.
// ---------------------------------------------------------------------------------------------

/// How far a value of a flat scene may be from the scene, in each way and behind each pattern:
/// the rounding of sums of floats, and no more, since no way has anything to interpolate.
const FLAT: f32 = 1e-5;

/// How far a value of the smooth scene may be from the scene, away from its edges, in each
/// way. GUESS, all three. The superpixels are held to the scene at the middle of their period,
/// from which their red and their blue are half a site away.
const SMOOTH: [(Demosaic, f32); 3] = [
    (Demosaic::Superpixel, 0.06),
    (Demosaic::Directional, 0.02),
    (Demosaic::Menon, 0.02),
];

/// How many sites from an edge the smooth scene is not held to its bound: there a way reads
/// in a mirror, which a scene that goes on beyond the edge is not. GUESS.
const MARGIN: usize = 6;

/// How far the smooth scene, sampled as codes of 12 bits above a black and developed with
/// gains, may be from the bound of its way besides: the steps of the codes, times the gains.
/// GUESS.
const CODED: f32 = 2e-3;

// ---------------------------------------------------------------------------------------------

/// The white of the codes that the scenes are written in.
const WHITE: f32 = 65535.0;

/// A sensor that says nothing but the levels of codes of 16 bits: gains of 1, and colours that
/// are those of the working space, so that the developed picture is the scene.
fn plain() -> Sensor {
    Sensor {
        levels: SensorLevels::of_bits(16),
        linearization: None,
        area: None,
        as_shot: [1.0; 3],
        colour: CameraColour::ToXyzD65(xyz_from_rgb(REC2020, D65)),
        gain: 1.0,
    }
}

/// A scene laid behind a pattern: each site the code of its colour of the scene at its place.
fn mosaicked(width: u32, height: u32, cfa: Cfa, scene: impl Fn(f32, f32) -> [f32; 3]) -> Mosaic {
    let mut samples = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let value = scene(x as f32, y as f32)[cfa.channel(x, y).index()];
            samples.push((value * WHITE).round().clamp(0.0, WHITE) as u16);
        }
    }
    Mosaic {
        width,
        height,
        cfa,
        bits: 16,
        samples,
    }
}

/// A scene whose luminance waves and whose colour drifts slowly, as those of pictures do.
fn smooth(x: f32, y: f32) -> [f32; 3] {
    let light = 0.5 + 0.25 * (x / 6.0).sin() * (y / 8.0).cos();
    [
        light + 0.1 * (y / 15.0).sin(),
        light,
        light - 0.1 * (x / 13.0).cos(),
    ]
}

/// A mosaic developed as its sensor says, in a way.
fn developed(mosaic: &Mosaic, sensor: &Sensor, demosaic: Demosaic) -> Developed {
    let how = Develop::as_shot(sensor, demosaic).unwrap();
    develop(mosaic, sensor, &how).unwrap()
}

/// How far a developed picture is at most from a scene, `margin` pixels from its edges and
/// further in: each pixel is held to the scene at the place of the mosaic that it is of.
fn furthest(
    picture: &Developed,
    demosaic: Demosaic,
    margin: usize,
    scene: impl Fn(f32, f32) -> [f32; 3],
) -> f32 {
    let mut most = 0.0_f32;
    for y in margin..picture.height - margin {
        for x in margin..picture.width - margin {
            let place = match demosaic {
                Demosaic::Superpixel => (x as f32 * 2.0 + 0.5, y as f32 * 2.0 + 0.5),
                Demosaic::Directional | Demosaic::Menon => (x as f32, y as f32),
            };
            let wanted = scene(place.0, place.1);
            let pixel = picture.pixels[y * picture.width + x];
            for (value, wanted) in pixel.iter().zip(wanted) {
                most = most.max((value - wanted).abs());
            }
        }
    }
    most
}

#[test]
fn a_flat_grey_mosaic_develops_to_flat_grey_in_each_way_and_behind_each_pattern() {
    let grey = 32768.0 / WHITE;
    for (width, height) in [(8, 6), (7, 5), (2, 2)] {
        for cfa in Cfa::ALL {
            let mosaic = mosaicked(width, height, cfa, |_, _| [grey; 3]);
            for demosaic in Demosaic::ALL {
                let picture = developed(&mosaic, &plain(), demosaic);
                let size = demosaic.size(width as usize, height as usize);
                assert_eq!((picture.width, picture.height), size);
                assert_eq!(picture.pixels.len(), size.0 * size.1);
                for pixel in &picture.pixels {
                    for value in pixel {
                        assert!(
                            (value - grey).abs() < FLAT,
                            "{demosaic:?} {cfa:?} {width}×{height}: {pixel:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_flat_colour_develops_to_that_colour_to_its_edges() {
    let colour = [13107.0 / WHITE, 32768.0 / WHITE, 52428.0 / WHITE];
    for (width, height) in [(10, 8), (9, 7)] {
        for cfa in Cfa::ALL {
            let mosaic = mosaicked(width, height, cfa, |_, _| colour);
            for demosaic in Demosaic::ALL {
                let picture = developed(&mosaic, &plain(), demosaic);
                for pixel in &picture.pixels {
                    for (value, wanted) in pixel.iter().zip(colour) {
                        assert!(
                            (value - wanted).abs() < FLAT,
                            "{demosaic:?} {cfa:?} {width}×{height}: {pixel:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_smooth_scene_comes_back_from_its_mosaic_within_the_bound_of_each_way() {
    for cfa in Cfa::ALL {
        let mosaic = mosaicked(96, 64, cfa, smooth);
        for (demosaic, bound) in SMOOTH {
            let picture = developed(&mosaic, &plain(), demosaic);
            let far = furthest(&picture, demosaic, MARGIN, smooth);
            assert!(
                far < bound,
                "{demosaic:?} {cfa:?}: {far} is not within {bound}"
            );
        }
    }
}

#[test]
fn the_four_patterns_give_the_same_picture_of_the_same_scene() {
    for (demosaic, bound) in SMOOTH {
        let first = developed(&mosaicked(96, 64, Cfa::Rggb, smooth), &plain(), demosaic);
        for cfa in [Cfa::Bggr, Cfa::Grbg, Cfa::Gbrg] {
            let other = developed(&mosaicked(96, 64, cfa, smooth), &plain(), demosaic);
            assert_eq!((other.width, other.height), (first.width, first.height));
            let mut far = 0.0_f32;
            for y in MARGIN..first.height - MARGIN {
                for x in MARGIN..first.width - MARGIN {
                    let at = y * first.width + x;
                    for (one, two) in first.pixels[at].iter().zip(other.pixels[at]) {
                        far = far.max((one - two).abs());
                    }
                }
            }
            // Each is within the bound of the scene, so that the two are within twice it.
            assert!(far < 2.0 * bound, "{demosaic:?} {cfa:?}: {far}");
        }
    }
}

#[test]
fn a_pattern_cut_out_at_an_odd_site_develops_as_the_pattern_that_begins_there() {
    // The same samples, said to be a mosaic of one pattern with an area that begins a site in,
    // and said to be that area alone with the pattern that begins there.
    let whole = mosaicked(34, 26, Cfa::Rggb, smooth);
    let area = columbina_raw::Area {
        left: 1,
        top: 1,
        width: 32,
        height: 24,
    };
    let mut samples = Vec::new();
    for y in 1..25 {
        samples.extend_from_slice(&whole.samples[y * 34 + 1..y * 34 + 33]);
    }
    let cut = Mosaic {
        width: 32,
        height: 24,
        cfa: Cfa::Bggr,
        bits: 16,
        samples,
    };
    let within = Sensor {
        area: Some(area),
        ..plain()
    };
    for demosaic in Demosaic::ALL {
        assert_eq!(
            developed(&whole, &within, demosaic),
            developed(&cut, &plain(), demosaic),
            "{demosaic:?}"
        );
    }
}

#[test]
fn the_superpixels_are_half_the_size_and_hold_the_sites_of_their_period() {
    let mosaic = Mosaic {
        width: 4,
        height: 2,
        cfa: Cfa::Gbrg,
        bits: 16,
        // Green, blue, green, blue; red, green, red, green.
        samples: vec![100, 200, 300, 400, 500, 700, 600, 900],
    };
    let sensor = Sensor {
        levels: SensorLevels::uniform(0.0, 1000.0),
        ..plain()
    };
    let picture = developed(&mosaic, &sensor, Demosaic::Superpixel);
    assert_eq!((picture.width, picture.height), (2, 1));
    let wanted = [[0.5, 0.4, 0.2], [0.6, 0.6, 0.4]];
    for (pixel, wanted) in picture.pixels.iter().zip(wanted) {
        for (value, wanted) in pixel.iter().zip(wanted) {
            assert!((value - wanted).abs() < FLAT, "{:?}", picture.pixels);
        }
    }
    // A last odd column and a last odd row are left out.
    let odd = mosaicked(7, 5, Cfa::Rggb, smooth);
    let picture = developed(&odd, &plain(), Demosaic::Superpixel);
    assert_eq!((picture.width, picture.height), (3, 2));
    assert_eq!(picture.pixels.len(), 6);
}

#[test]
fn a_scene_behind_a_black_level_and_gains_comes_back_through_the_whole_developing() {
    // A camera that sees half the red and two thirds of the blue of the scene, in codes of 12
    // bits above a black of 256; the gains of its white balance are 2, 1 and 1.5.
    let gains = [2.0_f32, 1.0, 1.5];
    let (black, white) = (256.0_f32, 4095.0_f32);
    for cfa in Cfa::ALL {
        let mut samples = Vec::new();
        for y in 0..64_usize {
            for x in 0..96_usize {
                let channel = cfa.channel(x, y).index();
                let seen = smooth(x as f32, y as f32)[channel] / gains[channel];
                samples.push((black + seen * (white - black)).round() as u16);
            }
        }
        let mosaic = Mosaic {
            width: 96,
            height: 64,
            cfa,
            bits: 12,
            samples,
        };
        let sensor = Sensor {
            levels: SensorLevels::uniform(black, white),
            as_shot: gains,
            ..plain()
        };
        for (demosaic, bound) in SMOOTH {
            let how = Develop::with(&sensor, gains, 0.0, Highlights::Recover, demosaic).unwrap();
            let picture = develop(&mosaic, &sensor, &how).unwrap();
            let far = furthest(&picture, demosaic, MARGIN, smooth);
            assert!(far < bound + CODED, "{demosaic:?} {cfa:?}: {far}");
        }
    }
}

#[test]
fn a_neutral_light_that_fills_the_green_is_white_when_cut_and_whole_when_recovered() {
    // A grey of 1.2 before a camera whose gains are 2, 1 and 1.5: its red is at 0.6 and its
    // blue at 0.8 of the sensor, and its green is full.
    let gains = [2.0_f32, 1.0, 1.5];
    let seen = [39321.0 / WHITE, 1.0, 52428.0 / WHITE];
    for cfa in Cfa::ALL {
        let mosaic = mosaicked(12, 8, cfa, |_, _| seen);
        let sensor = Sensor {
            as_shot: gains,
            ..plain()
        };
        for demosaic in Demosaic::ALL {
            let cut = developed(&mosaic, &sensor, demosaic);
            let how = Develop::with(&sensor, gains, 0.0, Highlights::Recover, demosaic).unwrap();
            let recovered = develop(&mosaic, &sensor, &how).unwrap();
            for (cut, recovered) in cut.pixels.iter().zip(&recovered.pixels) {
                for (cut, recovered) in cut.iter().zip(recovered) {
                    assert!((cut - 1.0).abs() < FLAT, "{demosaic:?} {cfa:?}: {cut}");
                    assert!(
                        (recovered - 1.2).abs() < FLAT,
                        "{demosaic:?} {cfa:?}: {recovered}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_stop_of_exposure_doubles_every_value_of_the_picture() {
    let mosaic = mosaicked(16, 12, Cfa::Grbg, smooth);
    let sensor = plain();
    for demosaic in Demosaic::ALL {
        let as_shot = developed(&mosaic, &sensor, demosaic);
        let how = Develop::with(&sensor, [1.0; 3], 1.0, Highlights::Clip, demosaic).unwrap();
        let brighter = develop(&mosaic, &sensor, &how).unwrap();
        for (one, two) in as_shot.pixels.iter().zip(&brighter.pixels) {
            for (one, two) in one.iter().zip(two) {
                assert!((one * 2.0 - two).abs() < FLAT, "{demosaic:?}: {one} {two}");
            }
        }
    }
}
