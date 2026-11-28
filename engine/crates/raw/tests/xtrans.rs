//! Whole mosaics behind X-Trans developed on the processor: scenes that are known, laid behind
//! the six by six pattern at several of its phases, in each of its two ways.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::similar_names,
    reason = "places of sites as floats, codes of 16 bits from floats that are within them, \
              values that floats hold exactly, and places named for their two directions"
)]

use columbina_raw::colour::{xyz_from_rgb, D65, REC2020};
use columbina_raw::{
    develop, Area, CameraColour, Cfa, Channel, Demosaic, Develop, Developed, Highlights, Mosaic,
    Sensor, SensorLevels, XTrans,
};

// ---------------------------------------------------------------------------------------------
// The bounds of this file. Those marked MEASURED were guesses until the first run of the tests
// (2026-11-28), which gave what each says; each is kept.
// ---------------------------------------------------------------------------------------------

/// How far a value of a flat scene, or of an edge of grey, may be from the scene: the rounding
/// of sums of floats, and the estimates across an edge, weighed some hundred million times
/// less than those along it (the model in Python came within 3e-8 at the edge). MEASURED: 6e-8
/// of a flat scene, 1.2e-7 at an edge, 1.8e-7 of a neutral light cut and 2.4e-7 of it recovered
/// (0 of the cells), the rounding of floats; kept.
const FLAT: f32 = 1e-5;

/// How far a value of the smooth scene may be from the scene, away from its edges, in each
/// way: the bounds of the superpixels and of the whole size behind a Bayer pattern
/// (`tests/develop.rs`). A model of the two ways in Python, run once on this scene at the four
/// phases, came within 0.025 and 0.011. The cells are held to the scene at their middle, from
/// which their sites are up to a site and a half away. The first run gave 0.0246 and 0.0103,
/// as the model said.
const SMOOTH: [(Demosaic, f32); 2] = [(Demosaic::Superpixel, 0.06), (Demosaic::Menon, 0.02)];

/// How many sites from an edge the smooth scene is not held to its bound. MEASURED: the smooth
/// scene is held to its bound to the edges (0.0144 of the whole size at them); a neutral light
/// recovered is held to `FLAT` from 3 sites in (1.3e-4 at 2), and its cells from the second;
/// kept at a period of the pattern.
const MARGIN: usize = 6;

// ---------------------------------------------------------------------------------------------

/// The white of the codes that the scenes are written in.
const WHITE: f32 = 65535.0;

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

/// The pattern at several of its phases: as it begins a period, and begun elsewhere in it.
fn phases() -> [Cfa; 4] {
    let first = xtrans();
    [
        first,
        first.shifted(1, 0),
        first.shifted(2, 3),
        first.shifted(5, 4),
    ]
}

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

/// The place of the mosaic that a pixel of a way is of: a site, or the middle of a cell.
fn place_of(demosaic: Demosaic, x: usize, y: usize) -> (f32, f32) {
    if demosaic == Demosaic::Superpixel {
        (x as f32 * 3.0 + 1.0, y as f32 * 3.0 + 1.0)
    } else {
        (x as f32, y as f32)
    }
}

/// How far a developed picture is at most from a scene, `margin` pixels from its edges and
/// further in.
fn furthest(
    picture: &Developed,
    demosaic: Demosaic,
    margin: usize,
    scene: impl Fn(f32, f32) -> [f32; 3],
) -> f32 {
    let mut most = 0.0_f32;
    for y in margin..picture.height - margin {
        for x in margin..picture.width - margin {
            let (along, down) = place_of(demosaic, x, y);
            let wanted = scene(along, down);
            let pixel = picture.pixels[y * picture.width + x];
            for (value, wanted) in pixel.iter().zip(wanted) {
                most = most.max((value - wanted).abs());
            }
        }
    }
    most
}

#[test]
fn a_flat_grey_and_a_flat_colour_develop_flat_to_their_edges_behind_xtrans_in_each_way() {
    let grey = [32768.0 / WHITE; 3];
    let colour = [13107.0 / WHITE, 32768.0 / WHITE, 52428.0 / WHITE];
    for (width, height) in [(18, 12), (13, 8), (6, 6)] {
        for cfa in phases() {
            for flat in [grey, colour] {
                let mosaic = mosaicked(width, height, cfa, |_, _| flat);
                for demosaic in Demosaic::ALL {
                    let picture = developed(&mosaic, &plain(), demosaic);
                    let size = demosaic.size_behind(cfa, width as usize, height as usize);
                    assert_eq!((picture.width, picture.height), size);
                    assert_eq!(picture.pixels.len(), size.0 * size.1);
                    for pixel in &picture.pixels {
                        for (value, wanted) in pixel.iter().zip(flat) {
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
}

#[test]
fn the_cells_of_xtrans_are_a_third_of_the_size_and_the_whole_size_is_the_area() {
    let cfa = xtrans();
    assert_eq!(Demosaic::Superpixel.size_behind(cfa, 13, 8), (4, 2));
    assert_eq!(Demosaic::Directional.size_behind(cfa, 13, 8), (13, 8));
    assert_eq!(Demosaic::Menon.size_behind(cfa, 13, 8), (13, 8));
    assert_eq!(Demosaic::Superpixel.size_behind(Cfa::Rggb, 13, 8), (6, 4));
    assert_eq!(Demosaic::Superpixel.size(13, 8), (6, 4));
}

/// The dark and the light of an edge of grey.
const DARK: f32 = 13107.0 / WHITE;
const LIGHT: f32 = 45875.0 / WHITE;

/// A scene: its colour at a place of the mosaic, in sites.
type Scene = fn(f32, f32) -> [f32; 3];

/// Dark to the left of column 18, light from it on.
fn edge_across(x: f32, _: f32) -> [f32; 3] {
    [if x < 18.0 { DARK } else { LIGHT }; 3]
}

/// Dark above row 18, light from it on.
fn edge_down(_: f32, y: f32) -> [f32; 3] {
    [if y < 18.0 { DARK } else { LIGHT }; 3]
}

#[test]
fn an_edge_of_grey_keeps_its_place_behind_xtrans_in_each_way() {
    let scenes: [(&str, Scene); 2] = [("across", edge_across), ("down", edge_down)];
    for cfa in phases() {
        for (name, scene) in scenes {
            let mosaic = mosaicked(42, 36, cfa, scene);
            for demosaic in Demosaic::ALL {
                let picture = developed(&mosaic, &plain(), demosaic);
                for y in 0..picture.height {
                    for x in 0..picture.width {
                        let (along, below) = place_of(demosaic, x, y);
                        let wanted = scene(along, below);
                        let pixel = picture.pixels[y * picture.width + x];
                        for (value, wanted) in pixel.iter().zip(wanted) {
                            assert!(
                                (value - wanted).abs() < FLAT,
                                "{demosaic:?} {cfa:?} {name} at {x}, {y}: {pixel:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_smooth_scene_comes_back_from_an_xtrans_mosaic_within_the_bound_of_each_way() {
    for cfa in phases() {
        let mosaic = mosaicked(96, 72, cfa, smooth);
        for (demosaic, bound) in SMOOTH {
            let picture = developed(&mosaic, &plain(), demosaic);
            let margin = if demosaic == Demosaic::Superpixel {
                MARGIN / 3
            } else {
                MARGIN
            };
            let far = furthest(&picture, demosaic, margin, smooth);
            assert!(
                far < bound,
                "{demosaic:?} {cfa:?}: {far} is not within {bound}"
            );
        }
        // The two ways of the whole size are one behind X-Trans.
        assert_eq!(
            developed(&mosaic, &plain(), Demosaic::Directional),
            developed(&mosaic, &plain(), Demosaic::Menon)
        );
    }
}

#[test]
fn an_xtrans_mosaic_cut_out_anywhere_develops_as_the_pattern_that_begins_there() {
    // The same samples, said to be a mosaic with an area that begins a site and four rows in,
    // and said to be that area alone with the pattern that begins there.
    let whole = mosaicked(40, 30, xtrans(), smooth);
    let area = Area {
        left: 1,
        top: 4,
        width: 37,
        height: 25,
    };
    let mut samples = Vec::new();
    for y in 4..29 {
        samples.extend_from_slice(&whole.samples[y * 40 + 1..y * 40 + 38]);
    }
    let cut = Mosaic {
        width: 37,
        height: 25,
        cfa: xtrans().shifted(1, 4),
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
    // Said to begin at its first site with the pattern of the whole, it is another picture.
    let wrong = Mosaic {
        cfa: xtrans(),
        ..cut.clone()
    };
    assert_ne!(
        developed(&wrong, &plain(), Demosaic::Menon),
        developed(&cut, &plain(), Demosaic::Menon)
    );
}

#[test]
fn a_neutral_light_that_fills_the_green_behind_xtrans_is_white_when_cut_and_whole_when_recovered() {
    // A grey of 1.2 before a camera whose gains are 2, 1 and 1.5: its red is at 0.6 and its
    // blue at 0.8 of the sensor, and its green is full. Every three by three sites of X-Trans
    // hold a red and a blue, so that every full green is made up from them; but at an edge, the
    // eight about a site may all be green as they are read in the mirror, and there the most
    // of the gains is taken: the recovered picture is held to 1.2 away from its edges.
    let gains = [2.0_f32, 1.0, 1.5];
    let seen = [39321.0 / WHITE, 1.0, 52428.0 / WHITE];
    for cfa in phases() {
        let mosaic = mosaicked(24, 18, cfa, |_, _| seen);
        let sensor = Sensor {
            as_shot: gains,
            ..plain()
        };
        for demosaic in Demosaic::ALL {
            let cut = developed(&mosaic, &sensor, demosaic);
            for pixel in &cut.pixels {
                for value in pixel {
                    assert!((value - 1.0).abs() < FLAT, "{demosaic:?} {cfa:?}: {value}");
                }
            }
            let how = Develop::with(&sensor, gains, 0.0, Highlights::Recover, demosaic).unwrap();
            let recovered = develop(&mosaic, &sensor, &how).unwrap();
            let margin = if demosaic == Demosaic::Superpixel {
                2
            } else {
                MARGIN
            };
            let far = furthest(&recovered, demosaic, margin, |_, _| [1.2; 3]);
            assert!(far < FLAT, "{demosaic:?} {cfa:?}: {far}");
        }
    }
}

#[test]
fn a_mosaic_behind_xtrans_of_less_than_a_period_is_refused() {
    let mosaic = mosaicked(12, 12, xtrans(), smooth);
    let sensor = Sensor {
        area: Some(Area {
            left: 2,
            top: 2,
            width: 5,
            height: 8,
        }),
        ..plain()
    };
    let how = Develop::as_shot(&sensor, Demosaic::Menon).unwrap();
    assert_eq!(
        develop(&mosaic, &sensor, &how),
        Err(columbina_raw::RawError::TooSmall {
            width: 5,
            height: 8
        })
    );
}
