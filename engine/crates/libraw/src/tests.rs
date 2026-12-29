//! The reading of raw files through `LibRaw`, held to DNGs that the tests write
//! ([`crate::synthetic`]); and what is made of what `LibRaw` says, held to infos made by hand.
//!
//! None of these has run yet: they were written without a build (2026-11-24).

use clavilux_raw::colour::{self, Matrix};
use clavilux_raw::{Area, CameraColour, Cfa, Channel, SensorLevels, XTrans};

use super::*;
use crate::ffi::Info;
use crate::synthetic::{Dng, Exif};

// ---------------------------------------------------------------------------------------------
// The bounds of this file. Those marked MEASURED were guesses until the first run of the tests
// (2026-11-28), which gave what each says; each is kept, for values that are not whole ten
// thousandths, as those of these tests are.
// ---------------------------------------------------------------------------------------------

/// How far a value of a matrix read back may be from what was written: a rational over 10 000
/// in the file, a float of 32 bits in `LibRaw`. MEASURED: 4.8e-8, the float of 32 bits.
const MATRIX: f64 = 2e-4;

/// How far a focal length or an f-number of EXIF read back may be from what was written: a
/// rational over 10 000 in the file, a float of 32 bits in `LibRaw`. MEASURED: 0.
const SHOT: f32 = 1e-3;

/// How far two matrices are apart at most.
fn apart(a: &Matrix, b: &Matrix) -> f64 {
    a.iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max)
}

/// A mosaic of 32 × 24 sites whose samples count up from 100, so that each is told apart.
fn counting() -> Dng {
    let mut dng = Dng::plain(32, 24);
    dng.samples = (0..32 * 24).map(|at| 100 + at as u16).collect();
    dng
}

#[test]
fn the_shim_lays_out_what_libraw_read_as_the_engine_reads_it() {
    assert!(crate::ffi::info_laid_out_alike());
}

#[test]
fn a_bayer_dng_is_read_as_its_mosaic_with_its_levels() {
    let mut dng = counting();
    dng.black = 64;
    dng.white = 4000;
    let raw = read(dng.bytes()).unwrap();
    assert_eq!((raw.mosaic.width, raw.mosaic.height), (32, 24));
    assert_eq!(raw.mosaic.cfa, Cfa::Rggb);
    assert_eq!(raw.mosaic.samples, dng.samples);
    assert_eq!(raw.sensor.levels, SensorLevels::uniform(64.0, 4000.0));
    assert_eq!(raw.sensor.linearization, None);
    assert_eq!(raw.sensor.area, None);
    assert_eq!(raw.sensor.gain, 1.0);
    assert_eq!(raw.described.make, "Clavilux");
    assert_eq!(raw.described.model, "Synthetic");
    assert_eq!(raw.described.size, (32, 24));
    assert_eq!(raw.described.cfa, Cfa::Rggb);
    assert_ne!(raw.described.dng_version, 0);
}

#[test]
fn each_bayer_pattern_is_read_as_the_pattern_that_its_file_says() {
    for (written, cfa) in [
        ([0, 1, 1, 2], Cfa::Rggb),
        ([2, 1, 1, 0], Cfa::Bggr),
        ([1, 0, 2, 1], Cfa::Grbg),
        ([1, 2, 0, 1], Cfa::Gbrg),
    ] {
        let mut dng = counting();
        dng.cfa = written;
        let raw = read(dng.bytes()).unwrap();
        assert_eq!(raw.mosaic.cfa, cfa, "{written:?}");
        assert_eq!(identify(dng.bytes()).unwrap().cfa, cfa, "{written:?}");
    }
}

#[test]
fn two_illuminants_are_read_as_a_calibration_between_their_temperatures() {
    let first: Matrix = [[0.9, 0.1, -0.05], [-0.2, 1.1, 0.1], [0.05, -0.1, 0.8]];
    let second: Matrix = [[1.0, -0.1, 0.0], [-0.1, 1.2, 0.05], [0.0, -0.05, 0.9]];
    let mut dng = counting();
    dng.matrix_1 = Some((first, 17));
    dng.matrix_2 = Some((second, 21));
    let raw = read(dng.bytes()).unwrap();
    let CameraColour::Calibrated(calibration) = raw.sensor.colour else {
        panic!("{:?}", raw.sensor.colour);
    };
    assert_eq!(calibration.first.temperature, 2850.0);
    assert!(apart(&calibration.first.from_xyz, &first) < MATRIX);
    let second_read = calibration.second.unwrap();
    assert_eq!(second_read.temperature, 6500.0);
    assert!(apart(&second_read.from_xyz, &second) < MATRIX);
    assert_eq!(calibration.first.forward, None);
}

#[test]
fn a_forward_matrix_is_read_with_its_illuminant() {
    let forward: Matrix = [[0.6, 0.3, 0.05], [0.25, 0.7, 0.05], [0.0, 0.1, 0.75]];
    let mut dng = counting();
    dng.forward_1 = Some(forward);
    let raw = read(dng.bytes()).unwrap();
    let CameraColour::Calibrated(calibration) = raw.sensor.colour else {
        panic!("{:?}", raw.sensor.colour);
    };
    assert!(apart(&calibration.first.forward.unwrap(), &forward) < MATRIX);
}

#[test]
fn the_neutral_as_shot_is_the_white_balance_and_the_baseline_exposure_the_gain() {
    let mut dng = counting();
    dng.neutral = Some([0.5, 1.0, 0.8]);
    dng.baseline_exposure = Some(1.0);
    let raw = read(dng.bytes()).unwrap();
    let [red, green, blue] = raw.sensor.as_shot;
    assert!((red - 2.0).abs() < 1e-4, "{:?}", raw.sensor.as_shot);
    assert_eq!(green, 1.0);
    assert!((blue - 1.25).abs() < 1e-4, "{:?}", raw.sensor.as_shot);
    assert!((raw.sensor.gain - 2.0).abs() < 1e-4, "{}", raw.sensor.gain);
}

#[test]
fn a_default_crop_is_the_area_that_is_developed() {
    let mut dng = counting();
    dng.default_crop = Some([2, 4, 26, 18]);
    let raw = read(dng.bytes()).unwrap();
    assert_eq!(
        raw.sensor.area,
        Some(Area {
            left: 2,
            top: 4,
            width: 26,
            height: 18
        })
    );
    assert_eq!(raw.described.size, (26, 18));
}

#[test]
fn a_default_crop_that_begins_within_a_period_of_the_pattern_begins_at_the_next() {
    // LibRaw moves an edge of the crop that is not on a period of the pattern (2 of Bayer, 6 of
    // X-Trans) to the next one, keeping the far edge, so that the pattern is the same within it
    // (`open_datastream`, `adjust_margins`).
    let mut dng = counting();
    dng.default_crop = Some([3, 3, 26, 18]);
    let raw = read(dng.bytes()).unwrap();
    assert_eq!(
        raw.sensor.area,
        Some(Area {
            left: 4,
            top: 4,
            width: 25,
            height: 17
        })
    );
    assert_eq!(raw.mosaic.cfa, Cfa::Rggb);
}

#[test]
fn a_table_of_linearization_is_applied_as_the_samples_are_unpacked() {
    let mut dng = counting();
    // Each code made twice itself.
    dng.linearization = Some((0..4096_u16).map(|code| code * 2).collect());
    dng.white = 8190;
    let raw = read(dng.bytes()).unwrap();
    let doubled: Vec<u16> = dng.samples.iter().map(|sample| sample * 2).collect();
    assert_eq!(raw.mosaic.samples, doubled);
    assert_eq!(raw.sensor.linearization, None);
}

#[test]
fn what_is_no_raw_file_is_refused_with_the_code_of_libraw() {
    let error = read(b"no raw file at all, but some words".to_vec()).unwrap_err();
    assert!(
        matches!(error, LibRawError::Code { what: "open", .. }),
        "{error:?}"
    );
    let error = identify(Vec::new()).unwrap_err();
    assert!(matches!(error, LibRawError::Code { .. }), "{error:?}");
}

#[test]
fn a_sensor_wider_than_a_sensor_is_is_refused_before_it_is_unpacked() {
    let dng = Dng::plain(MOST_SIDE + 2, 24);
    let error = identify(dng.bytes()).unwrap_err();
    assert!(
        matches!(error, LibRawError::Size { width, .. } if width == MOST_SIDE + 2),
        "{error:?}"
    );
}

/// The layout of the X-Trans sensors from a site where a period begins, as the engine names
/// it.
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

/// The colours of the 36 sites of a pattern, row after row, as `CFAPattern` writes them and as
/// `LibRaw`'s `COLOR` gives them of a sensor whose letters are `RGBG`: 0 red, 1 green, 2 blue.
fn indices(cfa: Cfa) -> [[u8; 6]; 6] {
    std::array::from_fn(|row| std::array::from_fn(|column| cfa.channel(column, row).index() as u8))
}

/// A DNG of 36 × 30 sites behind a pattern of X-Trans, whose samples count up from 100.
fn counting_xtrans(cfa: Cfa) -> Dng {
    let mut dng = Dng::plain(36, 30);
    dng.samples = (0..36 * 30).map(|at| 100 + at as u16).collect();
    dng.pattern = Some((6, 6, indices(cfa).concat()));
    dng
}

#[test]
fn an_x_trans_dng_is_read_as_its_mosaic_behind_the_pattern_that_it_says() {
    for cfa in [xtrans(), xtrans().shifted(2, 3), xtrans().shifted(5, 0)] {
        let dng = counting_xtrans(cfa);
        let raw = read(dng.bytes()).unwrap();
        assert_eq!((raw.mosaic.width, raw.mosaic.height), (36, 30));
        assert_eq!(raw.mosaic.cfa, cfa);
        assert_eq!(raw.mosaic.samples, dng.samples);
        assert_eq!(raw.sensor.levels, SensorLevels::uniform(0.0, 4095.0));
        assert_eq!(raw.sensor.area, None);
        assert_eq!(raw.described.cfa, cfa);
        assert_eq!(identify(dng.bytes()).unwrap().cfa, cfa);
    }
}

#[test]
fn the_pattern_of_an_x_trans_dng_within_its_crop_is_the_pattern_that_begins_at_the_crop() {
    // Of a camera that is not Fujifilm's, LibRaw leaves a crop where the file says it: the
    // pattern of the mosaic is from the first site of the visible area, and the developing
    // shifts it to the first site of the crop.
    let cfa = xtrans();
    let mut dng = counting_xtrans(cfa);
    dng.default_crop = Some([1, 4, 30, 24]);
    let raw = read(dng.bytes()).unwrap();
    assert_eq!(
        raw.sensor.area,
        Some(Area {
            left: 1,
            top: 4,
            width: 30,
            height: 24
        })
    );
    assert_eq!(raw.mosaic.cfa, cfa);
    let plane = clavilux_raw::develop::linear(&raw.mosaic, &raw.sensor).unwrap();
    assert_eq!(plane.cfa, cfa.shifted(1, 4));
    assert_ne!(plane.cfa, cfa);
    assert_eq!(plane.values.len(), 30 * 24);
    // Of Fujifilm's, LibRaw moves an edge of the crop that is not on a period of six to the
    // next one, keeping the far edge (`adjust_margins`): the pattern within the crop begins
    // as that of the whole.
    dng.make = "FUJIFILM".to_owned();
    let raw = read(dng.bytes()).unwrap();
    assert_eq!(
        raw.sensor.area,
        Some(Area {
            left: 6,
            top: 6,
            width: 25,
            height: 22
        })
    );
    let plane = clavilux_raw::develop::linear(&raw.mosaic, &raw.sensor).unwrap();
    assert_eq!(plane.cfa, cfa);
}

#[test]
fn a_file_too_large_is_refused_before_libraw_is_given_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.dng");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(MOST_FILE_BYTES + 1).unwrap();
    drop(file);
    let error = read_file(&path).unwrap_err();
    assert!(matches!(error, LibRawError::TooLarge { .. }), "{error:?}");
}

#[test]
fn a_dng_is_read_from_its_path_as_from_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("frame_000001.dng");
    let dng = counting();
    std::fs::write(&path, dng.bytes()).unwrap();
    assert_eq!(read_file(&path).unwrap(), read(dng.bytes()).unwrap());
    assert_eq!(identify_file(&path).unwrap().size, (32, 24));
    let missing = read_file(&dir.path().join("none.dng")).unwrap_err();
    assert!(matches!(missing, LibRawError::Io(_)), "{missing:?}");
}

#[test]
fn reads_on_many_threads_at_once_each_have_their_own_libraw() {
    let dng = counting();
    let bytes = dng.bytes();
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let bytes = bytes.clone();
            std::thread::spawn(move || read(bytes).unwrap().mosaic)
        })
        .collect();
    for thread in threads {
        assert_eq!(thread.join().unwrap().samples, dng.samples);
    }
}

// ---------------------------------------------------------------------------------------------
// What is made of what LibRaw says, of infos made by hand.
// ---------------------------------------------------------------------------------------------

/// An info of a visible sensor of 40 × 30 sites behind RGGB (green of the second row as the
/// fourth colour, as `LibRaw` marks it), black 0, white 1000.
fn made() -> Box<Info> {
    let mut info = Info::empty();
    info.raw_width = 40;
    info.raw_height = 30;
    info.raw_pitch = 80;
    info.width = 40;
    info.height = 30;
    info.filters = 0x9494_9494;
    info.colors = 3;
    for (row, colours) in info.pattern.iter_mut().enumerate() {
        *colours = if row % 2 == 0 { [0, 1] } else { [3, 2] };
    }
    info.cdesc[..4].copy_from_slice(b"RGBG");
    info.maximum = 1000;
    info.crop_left = 0xffff;
    info.crop_top = 0xffff;
    info
}

#[test]
fn the_pattern_of_a_sensor_is_read_by_the_letters_of_its_colours() {
    assert_eq!(cfa_of(&made()).unwrap(), Cfa::Rggb);
    let mut shifted = made();
    for (row, colours) in shifted.pattern.iter_mut().enumerate() {
        *colours = if row % 2 == 0 { [1, 0] } else { [2, 3] };
    }
    assert_eq!(cfa_of(&shifted).unwrap(), Cfa::Grbg);
}

#[test]
fn what_is_not_a_bayer_mosaic_of_red_green_and_blue_is_refused_by_what_it_is() {
    let mut linear = made();
    linear.filters = 0;
    assert!(matches!(cfa_of(&linear), Err(LibRawError::NotMosaic(_))));
    let mut foveon = made();
    foveon.is_foveon = 1;
    assert!(matches!(cfa_of(&foveon), Err(LibRawError::NotMosaic(_))));
    let mut xtrans = made();
    xtrans.filters = 9;
    assert!(matches!(cfa_of(&xtrans), Err(LibRawError::Pattern(why)) if why.contains("X-Trans")));
    let mut leaf = made();
    leaf.filters = 1;
    assert!(matches!(cfa_of(&leaf), Err(LibRawError::Pattern(_))));
    let mut emerald = made();
    emerald.cdesc[..4].copy_from_slice(b"RGBE");
    assert!(matches!(cfa_of(&emerald), Err(LibRawError::Pattern(_))));
    let mut uneven = made();
    uneven.pattern[4] = [1, 0];
    assert!(matches!(cfa_of(&uneven), Err(LibRawError::Pattern(_))));
}

#[test]
fn an_x_trans_pattern_is_read_by_the_letters_of_its_colours() {
    let mut info = made();
    info.filters = 9;
    let cfa = xtrans().shifted(1, 2);
    info.xtrans = indices(cfa).map(|row| row.map(i32::from));
    assert_eq!(cfa_of(&info).unwrap(), cfa);
    // A colour of no letter of red, green or blue.
    info.xtrans[3][3] = 7;
    assert!(matches!(cfa_of(&info), Err(LibRawError::Pattern(_))));
}

#[test]
fn a_black_behind_x_trans_is_its_least_in_the_levels_and_the_rest_from_the_samples() {
    let mut info = made();
    info.filters = 9;
    let cfa = xtrans();
    info.xtrans = indices(cfa).map(|row| row.map(i32::from));
    info.black = 100;
    // One black for all: nothing is taken from the samples.
    let (levels, excess) = levels_of(&info);
    assert_eq!(levels, SensorLevels::uniform(100.0, 1000.0));
    assert_eq!(excess, None);
    // A black a colour: red, green, blue (the second green is not among the colours of X-Trans).
    info.cblack[..4].copy_from_slice(&[1, 2, 3, 4]);
    let (levels, excess) = levels_of(&info);
    assert_eq!(levels, SensorLevels::uniform(101.0, 1000.0));
    let excess = excess.unwrap();
    assert_eq!((excess.rows, excess.columns), (6, 6));
    for row in 0..6 {
        for column in 0..6 {
            let wanted = cfa.channel(column, row).index() as u32;
            assert_eq!(excess.values[row * 6 + column], wanted, "{column} {row}");
        }
    }
    // A pattern of four rows of one column besides: the two repeat together every twelve rows.
    info.cblack[4] = 4;
    info.cblack[5] = 1;
    info.cblack[6..10].copy_from_slice(&[0, 5, 0, 5]);
    let (levels, excess) = levels_of(&info);
    assert_eq!(levels, SensorLevels::uniform(101.0, 1000.0));
    let excess = excess.unwrap();
    assert_eq!((excess.rows, excess.columns), (12, 6));
    assert_eq!(excess.values[6 + 2], cfa.channel(2, 1).index() as u32 + 5);
    assert_eq!(
        excess.values[7 * 6 + 2],
        cfa.channel(2, 1).index() as u32 + 5
    );
}

#[test]
fn the_black_of_a_site_is_the_black_of_all_of_its_colour_and_of_its_place() {
    let mut info = made();
    info.black = 100;
    // A black a colour: red, green, blue, the second green.
    info.cblack[..4].copy_from_slice(&[1, 2, 3, 4]);
    let (levels, excess) = levels_of(&info);
    assert_eq!(levels.black, [101.0, 102.0, 104.0, 103.0]);
    assert_eq!(levels.white, 1000.0);
    assert_eq!(excess, None);
    // A pattern of two by two: added to the four.
    info.cblack[4] = 2;
    info.cblack[5] = 2;
    info.cblack[6..10].copy_from_slice(&[10, 20, 30, 40]);
    let (levels, excess) = levels_of(&info);
    assert_eq!(levels.black, [111.0, 122.0, 134.0, 143.0]);
    assert_eq!(excess, None);
    // A pattern of one row of four: its least to the four, the rest from the samples.
    info.cblack[4] = 1;
    info.cblack[5] = 4;
    info.cblack[6..10].copy_from_slice(&[5, 7, 6, 9]);
    let (levels, excess) = levels_of(&info);
    assert_eq!(levels.black, [106.0, 107.0, 109.0, 108.0]);
    let excess = excess.unwrap();
    assert_eq!((excess.rows, excess.columns), (1, 4));
    assert_eq!(excess.values, [0, 2, 1, 4]);
    let mut samples = vec![200_u16, 200, 200, 200, 200, 3, 200, 200];
    excess.take_from(&mut samples, 4, levels.white);
    assert_eq!(samples, [200, 198, 199, 196, 200, 1, 199, 196]);
}

#[test]
fn a_crop_is_the_area_where_it_is_within_the_visible_area_and_not_all_of_it() {
    let mut info = made();
    info.left_margin = 4;
    info.top_margin = 2;
    info.raw_width = 44;
    info.raw_height = 32;
    assert_eq!(area_of(&info), None);
    info.crop_left = 6;
    info.crop_top = 3;
    info.crop_width = 30;
    info.crop_height = 20;
    assert_eq!(
        area_of(&info),
        Some(Area {
            left: 2,
            top: 1,
            width: 30,
            height: 20
        })
    );
    // Beyond the visible area, or before it, or all of it: none.
    info.crop_width = 40;
    assert_eq!(area_of(&info), None);
    info.crop_left = 2;
    info.crop_width = 30;
    assert_eq!(area_of(&info), None);
    info.crop_left = 4;
    info.crop_top = 2;
    info.crop_width = 40;
    info.crop_height = 30;
    assert_eq!(area_of(&info), None);
}

#[test]
fn the_white_balance_as_shot_is_the_neutral_of_dng_else_the_multipliers_of_the_camera() {
    let mut info = made();
    assert_eq!(as_shot_of(&info), [1.0, 1.0, 1.0]);
    info.pre_mul = [2.0, 1.0, 1.5, 0.0];
    assert_eq!(as_shot_of(&info), [2.0, 1.0, 1.5]);
    info.cam_mul = [1000.0, 500.0, 800.0, 500.0];
    assert_eq!(as_shot_of(&info), [2.0, 1.0, 1.6]);
    info.asshotneutral = [0.5, 1.0, 0.25, 0.0];
    assert_eq!(as_shot_of(&info), [2.0, 1.0, 1.6], "not marked as parsed");
    info.dng_level_fields = 1 << 12;
    assert_eq!(as_shot_of(&info), [2.0, 1.0, 4.0]);
}

#[test]
fn the_illuminants_of_exif_are_of_their_temperatures_and_others_of_none() {
    assert_eq!(temperature_of_illuminant(17), Some(2850.0));
    assert_eq!(temperature_of_illuminant(21), Some(6500.0));
    assert_eq!(temperature_of_illuminant(23), Some(5000.0));
    assert_eq!(temperature_of_illuminant(0), None);
    assert_eq!(temperature_of_illuminant(255), None);
}

#[test]
fn a_camera_of_no_dng_is_calibrated_under_d65_by_the_matrix_of_libraw() {
    let mut info = made();
    assert!(matches!(
        colour_of(&info),
        Err(LibRawError::Sensor(RawError::Singular))
    ));
    info.cam_xyz = [[0.8, 0.1, 0.1], [0.1, 0.9, 0.0], [0.0, 0.2, 0.8], [0.0; 3]];
    let CameraColour::Calibrated(calibration) = colour_of(&info).unwrap() else {
        panic!("not calibrated");
    };
    assert_eq!(calibration.first.temperature, 6504.0);
    assert_eq!(calibration.second, None);
    assert!(
        apart(
            &calibration.first.from_xyz,
            &[[0.8, 0.1, 0.1], [0.1, 0.9, 0.0], [0.0, 0.2, 0.8]]
        ) < 1e-6
    );
}

#[test]
fn the_matrix_from_xyz_of_dng_has_its_analog_balance_and_calibration_in_it() {
    let mut info = made();
    info.dng_color_fields = [(1 << 2) | (1 << 1) | (1 << 3), 0];
    info.illuminant = [21, 0];
    info.colormatrix[0] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]];
    info.calibration[0] = [
        [2.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 0.5, 0.0],
        [0.0; 4],
    ];
    info.dng_level_fields = 1 << 4;
    info.analogbalance = [1.0, 2.0, 1.0, 0.0];
    let CameraColour::Calibrated(calibration) = colour_of(&info).unwrap() else {
        panic!("not calibrated");
    };
    assert!(
        apart(
            &calibration.first.from_xyz,
            &colour::diagonal([2.0, 2.0, 0.5])
        ) < 1e-9
    );
    assert_eq!(calibration.first.temperature, 6500.0);
}

#[test]
fn of_two_illuminants_one_that_says_no_temperature_is_left_out() {
    let mut info = made();
    info.dng_color_fields = [(1 << 2) | (1 << 1), (1 << 2) | (1 << 1)];
    info.illuminant = [0, 21];
    info.colormatrix[0] = [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0], [0.0; 3]];
    info.colormatrix[1] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]];
    let CameraColour::Calibrated(calibration) = colour_of(&info).unwrap() else {
        panic!("not calibrated");
    };
    assert_eq!(calibration.second, None);
    assert_eq!(calibration.first.temperature, 6500.0);
    assert!(apart(&calibration.first.from_xyz, &colour::IDENTITY) < 1e-9);
}

#[test]
fn a_sensor_is_refused_where_it_is_too_large_or_its_visible_area_is_beyond_it() {
    let mut info = made();
    assert!(check_size(&info).is_ok());
    info.raw_width = MOST_SIDE + 1;
    assert!(matches!(check_size(&info), Err(LibRawError::Size { .. })));
    let mut many = made();
    many.raw_width = 20_000;
    many.raw_height = 20_000;
    assert!(matches!(check_size(&many), Err(LibRawError::Size { .. })));
    let mut beyond = made();
    beyond.left_margin = 2;
    assert!(matches!(check_size(&beyond), Err(LibRawError::Size { .. })));
}

#[test]
fn a_decoder_that_this_build_cannot_use_is_refused_by_its_compression() {
    let mut info = made();
    assert!(check_decoder(&info).is_ok());
    for (decoder, said) in [
        ("lossy_dng_load_raw()", "lossy JPEG"),
        ("deflate_dng_load_raw()", "Deflate"),
        ("jxl_dng_load_raw_placeholder()", "JPEG XL"),
    ] {
        info.decoder = [0; 64];
        info.decoder[..decoder.len()].copy_from_slice(decoder.as_bytes());
        assert!(
            matches!(check_decoder(&info), Err(LibRawError::Compression(why)) if why == said),
            "{decoder}"
        );
    }
}

#[test]
#[ignore = "needs raw files of cameras (a CR2, a CR3, a NEF, an ARW), named by CLAVILUX_RAW_SAMPLES"]
fn the_raw_files_of_cameras_are_read_as_mosaics_behind_bayer_patterns() {
    let folder = std::env::var_os("CLAVILUX_RAW_SAMPLES").expect("CLAVILUX_RAW_SAMPLES");
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let raw = read_file(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert_eq!(
            raw.mosaic.samples.len(),
            raw.mosaic.width as usize * raw.mosaic.height as usize
        );
        assert!(raw.sensor.levels.white > raw.sensor.levels.black[0]);
    }
}

// ---------------------------------------------------------------------------------------------
// What a file says of its camera and its lens.
// ---------------------------------------------------------------------------------------------

/// What the EXIF of a DNG of these tests says of its lens and of its shot.
fn lens_exif() -> Exif {
    Exif {
        lens: Some("EF24-105mm f/4L IS USM".to_owned()),
        lens_make: Some("Canon".to_owned()),
        focal_length: Some(50.0),
        focal_35: Some(80),
        aperture: Some(5.6),
    }
}

/// A text of C written into a field of an info made by hand, which is all zeros.
fn put(field: &mut [u8], text: &str) {
    field[..text.len()].copy_from_slice(text.as_bytes());
}

#[test]
fn the_lens_that_the_exif_of_a_dng_names_is_said_with_its_focal_lengths_and_its_aperture() {
    let mut dng = counting();
    dng.exif = lens_exif();
    let described = identify(dng.bytes()).unwrap();
    assert_eq!(described.lens.as_deref(), Some("EF24-105mm f/4L IS USM"));
    assert_eq!(described.lens_maker.as_deref(), Some("Canon"));
    assert_eq!(described.focal_35, Some(80.0));
    let focal = described.focal_length.unwrap();
    assert!((focal - 50.0).abs() < SHOT, "{focal}");
    let aperture = described.aperture.unwrap();
    assert!((aperture - 5.6).abs() < SHOT, "{aperture}");
    // Read whole, it says the same of its lens.
    assert_eq!(read(dng.bytes()).unwrap().described.lens, described.lens);
    // And so does what is read of its camera and its lens alone.
    let said = metadata(dng.bytes()).unwrap();
    assert_eq!(
        said,
        Metadata {
            make: "Clavilux".to_owned(),
            model: "Synthetic".to_owned(),
            lens: described.lens.clone(),
            lens_maker: described.lens_maker.clone(),
            focal_length: described.focal_length,
            focal_35: Some(80.0),
            aperture: described.aperture,
        }
    );
}

#[test]
fn a_dng_whose_exif_names_no_lens_says_none() {
    let described = identify(counting().bytes()).unwrap();
    assert_eq!(
        (described.lens, described.lens_maker, described.focal_35),
        (None, None, None)
    );
    let said = metadata(counting().bytes()).unwrap();
    assert_eq!((said.lens, said.lens_maker), (None, None));
    assert_eq!(
        (said.focal_length, said.focal_35, said.aperture),
        (None, None, None)
    );
}

#[test]
fn the_camera_and_the_lens_of_a_linear_dng_are_read_where_identify_refuses_it() {
    let mut dng = Dng::plain(32, 24);
    dng.linear = true;
    dng.samples = vec![2048; 32 * 24 * 3];
    dng.exif = lens_exif();
    let refused = identify(dng.bytes()).unwrap_err();
    assert!(matches!(refused, LibRawError::NotMosaic(_)), "{refused:?}");
    let said = metadata(dng.bytes()).unwrap();
    assert_eq!(
        (said.make.as_str(), said.model.as_str()),
        ("Clavilux", "Synthetic")
    );
    assert_eq!(said.lens.as_deref(), Some("EF24-105mm f/4L IS USM"));
    assert_eq!(said.focal_35, Some(80.0));
}

#[test]
fn what_libraw_read_of_a_camera_and_its_lens_is_said_whatever_is_behind_its_sensor() {
    let mut info = made();
    info.is_foveon = 1;
    put(&mut info.make, "Sigma");
    put(&mut info.model, "sd Quattro H");
    // The maker's notes name the lens and its focal length in film, the EXIF does not.
    put(
        &mut info.makernotes_lens,
        "Sigma 24-70mm F2.8 DG OS HSM | Art",
    );
    info.makernotes_focal_35 = 52.5;
    info.focal_len = 40.0;
    info.aperture = 4.0;
    assert!(matches!(
        described_of(&info),
        Err(LibRawError::NotMosaic(_))
    ));
    assert_eq!(
        metadata_of(&info),
        Metadata {
            make: "Sigma".to_owned(),
            model: "sd Quattro H".to_owned(),
            lens: Some("Sigma 24-70mm F2.8 DG OS HSM | Art".to_owned()),
            lens_maker: None,
            focal_length: Some(40.0),
            focal_35: Some(52.5),
            aperture: Some(4.0),
        }
    );
    // What the EXIF says comes first.
    put(&mut info.lens, "24-70mm F2.8 DG OS HSM | Art 017");
    put(&mut info.lens_make, "SIGMA");
    info.focal_35 = 52;
    let said = metadata_of(&info);
    assert_eq!(
        said.lens.as_deref(),
        Some("24-70mm F2.8 DG OS HSM | Art 017")
    );
    assert_eq!(said.lens_maker.as_deref(), Some("SIGMA"));
    assert_eq!(said.focal_35, Some(52.0));
    // What is not said, or is not a number, is none.
    let mut nothing = made();
    nothing.aperture = f32::NAN;
    nothing.makernotes_focal_35 = -1.0;
    assert_eq!(metadata_of(&nothing), Metadata::default());
}

#[test]
fn the_camera_and_the_lens_of_a_dng_are_read_from_its_path_as_from_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.dng");
    let mut dng = counting();
    dng.exif = lens_exif();
    std::fs::write(&path, dng.bytes()).unwrap();
    assert_eq!(
        metadata_file(&path).unwrap(),
        metadata(dng.bytes()).unwrap()
    );
    let missing = metadata_file(&dir.path().join("none.dng")).unwrap_err();
    assert!(matches!(missing, LibRawError::Io(_)), "{missing:?}");
    let unknown = metadata(b"no raw file at all, but some words".to_vec()).unwrap_err();
    assert!(
        matches!(unknown, LibRawError::Code { what: "open", .. }),
        "{unknown:?}"
    );
}
