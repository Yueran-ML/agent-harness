//! The tests of `ProRes` RAW that need no file: what a frame's side data makes of its sensor, which
//! file is read by what, the settings and the developing that they become, and a mosaic developed
//! on the processor. What needs a real file is ignored, and says what it would check.

use std::path::Path;

use columbina_raw::colour::{temperature_of, xyz_from_rgb, D65, REC2020};

use super::*;
use crate::raw::Registry;
use crate::PictureFormat;

/// A fraction of a whole number.
const fn whole(num: i32) -> Ratio {
    Ratio { num, den: 1 }
}

/// What a frame of a camera says, as libav would give it: black 0x100 and white 0x100 above a
/// range of 0xF000, as fractions of 65535, a white balance of 5600 K, gains of 2 and 1.5, the
/// matrix of a camera whose balanced colours are those of BT.2020 (so that its matrix to the
/// working space is the identity), and a gain of 1.
fn params() -> ColourParams {
    let matrix = xyz_from_rgb(REC2020, D65).map(|row| {
        row.map(|value| Ratio {
            num: (value * 1_000_000.0).round() as i32,
            den: 1_000_000,
        })
    });
    ColourParams {
        black: Ratio {
            num: 0x100,
            den: 65535,
        },
        white: Ratio {
            num: 0xF100,
            den: 65535,
        },
        temperature: 5600,
        red: Ratio { num: 2, den: 1 },
        blue: Ratio { num: 3, den: 2 },
        matrix,
        gain: whole(1),
    }
}

/// The sensor of [`params`], of a frame of `width` × `height`, cut by nothing.
fn sensor(width: u32, height: u32) -> Sensor {
    sensor_of(&params(), width, height, Crop::default()).unwrap()
}

#[test]
fn the_side_data_of_a_frame_becomes_its_sensor_in_the_samples_that_the_decoder_gives() {
    let read = sensor(8, 6);
    // Fractions of 65535, in samples of 16 bits.
    assert!(
        (read.levels.black[0] - 256.0).abs() < 1e-3,
        "{:?}",
        read.levels
    );
    assert_eq!(read.levels.black, [read.levels.black[0]; 4]);
    assert!(
        (read.levels.white - 61696.0).abs() < 1e-2,
        "{:?}",
        read.levels
    );
    assert_eq!(read.as_shot, [2.0, 1.0, 1.5]);
    assert_eq!(read.gain, 1.0);
    assert_eq!(
        read.linearization, None,
        "the decoder made the samples linear"
    );
    assert_eq!(read.area, None, "nothing is cut");
    let CameraColour::ToXyzD65(matrix) = read.colour else {
        panic!("{:?}", read.colour);
    };
    let wanted = xyz_from_rgb(REC2020, D65);
    for (row, wanted_row) in matrix.iter().zip(wanted) {
        for (value, wanted) in row.iter().zip(wanted_row) {
            assert!((value - wanted).abs() < 1e-6, "{matrix:?}");
        }
    }
    // The gain after the matrix is the file's.
    let gained = ColourParams {
        gain: Ratio { num: 5, den: 4 },
        ..params()
    };
    assert_eq!(
        sensor_of(&gained, 8, 6, Crop::default()).unwrap().gain,
        1.25
    );
}

#[test]
fn a_crop_is_the_area_that_is_developed_and_one_at_an_odd_site_begins_another_pattern() {
    let crop = Crop {
        left: 1,
        right: 3,
        top: 1,
        bottom: 1,
    };
    let read = sensor_of(&params(), 8, 6, crop).unwrap();
    assert_eq!(
        read.area,
        Some(Area {
            left: 1,
            top: 1,
            width: 4,
            height: 4
        })
    );
    let mosaic = Mosaic {
        width: 8,
        height: 6,
        cfa: Cfa::Rggb,
        bits: 16,
        samples: vec![0x8000; 48],
    };
    let plane = columbina_raw::develop::linear(&mosaic, &read).unwrap();
    assert_eq!((plane.width, plane.height), (4, 4));
    assert_eq!(
        plane.cfa,
        Cfa::Bggr,
        "RGGB begun at its second row and column"
    );
    // What leaves less than two sites either way cannot be developed.
    let all = Crop {
        left: 4,
        right: 3,
        ..Crop::default()
    };
    assert_eq!(
        sensor_of(&params(), 8, 6, all).unwrap_err().reason(),
        "decode"
    );
    assert_eq!(
        area_of(8, 6, Crop::default()).unwrap(),
        None,
        "nothing cut, nothing said"
    );
}

#[test]
fn side_data_that_says_no_number_or_no_gain_is_refused() {
    let broken = [
        ColourParams {
            black: Ratio { num: 1, den: 0 },
            ..params()
        },
        ColourParams {
            red: whole(0),
            ..params()
        },
        ColourParams {
            blue: whole(-1),
            ..params()
        },
        ColourParams {
            gain: Ratio { num: 0, den: 0 },
            ..params()
        },
    ];
    for params in broken {
        let error = sensor_of(&params, 8, 6, Crop::default()).unwrap_err();
        assert_eq!(error.reason(), "decode", "{params:?}");
        assert!(
            error
                .to_string()
                .starts_with("a frame of ProRes RAW cannot be developed: "),
            "{error}"
        );
    }
    let mut matrix = params();
    matrix.matrix[1][2] = Ratio { num: 3, den: 0 };
    assert!(sensor_of(&matrix, 8, 6, Crop::default()).is_err());
}

#[test]
fn the_samples_of_a_plane_are_read_row_by_row_past_what_pads_each_row() {
    // Two rows of three words, each row padded to eight bytes.
    let plane = [1, 0, 2, 0, 3, 0, 0xff, 0xff, 4, 0, 5, 0, 0, 1, 0xee, 0xee];
    assert_eq!(samples_of(&plane, 8, 3, 2).unwrap(), [1, 2, 3, 4, 5, 256]);
    assert_eq!(
        samples_of(&plane[..13], 8, 3, 2).unwrap_err().reason(),
        "decode"
    );
}

#[test]
fn prores_raw_is_read_only_where_it_is_switched_on_and_libav_is_of_ffmpeg_9() {
    assert_eq!(problem(true, LEAST_AVCODEC, true), None);
    assert_eq!(problem(true, LEAST_AVCODEC + 1, true), None);
    let off = problem(false, LEAST_AVCODEC, true).unwrap();
    assert_eq!(off, "it is switched off in the settings of camera raw");
    let old = problem(true, 62, true).unwrap();
    assert!(old.contains("FFmpeg 9"), "{old}");
    assert!(old.contains("libavcodec 62"), "{old}");
    let none = problem(true, LEAST_AVCODEC, false).unwrap();
    assert_eq!(none, "this build of libav has no decoder of it");
    // Refused as a file whose plugin cannot be used, by the name that shows the decoder.
    let Route::Needs(known, why) = route(true, 62, true) else {
        panic!("ProRes RAW of FFmpeg 8 is read");
    };
    assert_eq!(known, KNOWN);
    let error = crate::raw::needed(known, why);
    assert_eq!(error.reason(), "needs_plugin");
    assert_eq!(
        error.to_string(),
        format!(
            "it is ProRes RAW, which the plugin ProRes RAW (FFmpeg decoder) (prores-raw) reads, \
             and that plugin cannot be used: {old}"
        )
    );
    let Route::Raw(source) = route(true, LEAST_AVCODEC, true) else {
        panic!("ProRes RAW of FFmpeg 9 is refused");
    };
    assert_eq!((source.id(), source.name()), (ID, NAME));
    assert_eq!(
        source.extensions(),
        [] as [String; 0],
        "found by what it holds"
    );
    assert!(columbina_model::raw::valid_id(ID));
}

#[test]
fn a_file_is_routed_to_prores_raw_by_the_codec_of_its_picture_and_not_by_its_name() {
    let registry = Registry::new();
    let mov = Path::new("A001.mov");
    assert!(matches!(registry.route_media(mov, None), Route::Libav));
    assert!(matches!(
        registry.route_media(mov, Some("prores")),
        Route::Libav
    ));
    // Of FFmpeg 9 and on, its source; else refused with why.
    let routed = registry.route_media(mov, Some(CODEC));
    let usable = avcodec_major() >= LEAST_AVCODEC && has_decoder();
    match routed {
        Route::Raw(source) => assert!(usable && source.id() == ID),
        Route::Needs(known, why) => assert!(!usable && known.plugin == ID && why.is_some()),
        Route::Libav => panic!("ProRes RAW is given to libav to be shown as it is"),
    }
    // Switched off, it is refused as a plugin that cannot be used, whatever libav is.
    assert!(registry.prores_raw_on(), "on as the engine starts");
    registry.set_prores_raw(false);
    assert!(!registry.prores_raw_on());
    let Route::Needs(known, Some(why)) = registry.route_media(mov, Some(CODEC)) else {
        panic!("ProRes RAW switched off is read");
    };
    assert_eq!(known.plugin, ID);
    assert_eq!(why, "it is switched off in the settings of camera raw");
    // A file whose name says camera raw is still routed by its name.
    assert!(matches!(
        registry.route_media(Path::new("A001.braw"), Some(CODEC)),
        Route::Needs(..)
    ));
    registry.set_prores_raw(true);
    assert!(registry.prores_raw_on());
}

#[test]
fn the_settings_are_described_from_the_white_balance_of_the_file() {
    let described = specs(5600);
    let ids: Vec<&str> = described.iter().map(|spec| spec.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "white_balance",
            "temperature",
            "tint",
            "exposure",
            "highlight_recovery",
            "debayer"
        ]
    );
    for spec in &described {
        assert!(spec.known_kind().is_some(), "{spec:?}");
        let default = spec.default.as_ref().unwrap();
        assert!(spec.takes(default), "{spec:?}");
        assert!(columbina_model::raw::valid_id(&spec.id));
    }
    let temperature = &described[1];
    assert_eq!(temperature.default, Some(SettingValue::Number(5600.0)));
    assert_eq!(temperature.unit.as_deref(), Some("K"));
    assert_eq!(
        temperature.when["white_balance"],
        WhenValues(vec![SettingValue::Choice("custom".to_owned())])
    );
    assert!(!temperature.takes(&SettingValue::Number(1000.0)));
    assert!(described[2].takes(&SettingValue::Number(-150.0)));
    assert!(!described[2].takes(&SettingValue::Number(151.0)));
    assert!(described[3].takes(&SettingValue::Number(5.0)));
    // A file that says no temperature starts from D65's.
    assert_eq!(specs(0)[1].default, Some(SettingValue::Number(6504.0)));
    // What the file says is what every setting is by default.
    let said = camera(5600);
    for spec in &described {
        assert_eq!(said.0.get(&spec.id), spec.default.as_ref(), "{}", spec.id);
    }
}

/// Settings of these values.
fn settings(values: &[(&str, SettingValue)]) -> RawSettings {
    RawSettings(
        values
            .iter()
            .map(|(id, value)| ((*id).to_owned(), value.clone()))
            .collect(),
    )
}

#[test]
fn the_settings_become_the_gains_the_exposure_the_highlights_and_the_demosaic() {
    let read = sensor(8, 6);
    let none = RawSettings::default();
    let as_shot = develop_of(&read, 5600, &none, Tier::Full, false).unwrap();
    assert_eq!(as_shot.gains, [2.0, 1.0, 1.5]);
    assert_eq!(as_shot.highlights, Highlights::Clip);
    assert_eq!(as_shot.demosaic, Demosaic::Directional);
    // The camera's colours are the working space: the matrix is the identity.
    for (row, values) in as_shot.matrix.iter().enumerate() {
        for (column, value) in values.iter().enumerate() {
            let wanted = if row == column { 1.0 } else { 0.0 };
            assert!((value - wanted).abs() < 1e-5, "{:?}", as_shot.matrix);
        }
    }
    // A stop more is twice as much; highlights recovered.
    let brighter = develop_of(
        &read,
        5600,
        &settings(&[
            ("exposure", SettingValue::Number(1.0)),
            ("highlight_recovery", SettingValue::Toggle(true)),
        ]),
        Tier::Full,
        false,
    )
    .unwrap();
    assert!((brighter.matrix[1][1] - 2.0).abs() < 1e-5);
    assert_eq!(brighter.highlights, Highlights::Recover);
    // The demosaic by the tier, the setting and whether it is a render.
    assert_eq!(demosaic_of(&none, Tier::Half, true), Demosaic::Superpixel);
    assert_eq!(demosaic_of(&none, Tier::Full, true), Demosaic::Menon);
    let menon = settings(&[("debayer", SettingValue::Choice("menon".to_owned()))]);
    assert_eq!(demosaic_of(&menon, Tier::Full, false), Demosaic::Menon);
    assert_eq!(demosaic_of(&menon, Tier::Half, false), Demosaic::Superpixel);
    let directional = settings(&[("debayer", SettingValue::Choice("directional".to_owned()))]);
    assert_eq!(
        demosaic_of(&directional, Tier::Full, true),
        Demosaic::Directional
    );
    // A temperature means nothing while the white balance is as shot.
    let ignored = settings(&[("temperature", SettingValue::Number(3200.0))]);
    assert_eq!(gains_of(&read, 5600, &ignored), [2.0, 1.0, 1.5]);
}

/// Whether two gains are within a part in ten thousand.
fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| (a - b).abs() <= 1e-4 * b.abs())
}

#[test]
fn the_temperature_of_the_file_and_no_tint_give_the_gains_of_the_file() {
    let matrix = xyz_from_rgb(REC2020, D65);
    for shot in [0, 3200, 5600, 6504, 9000] {
        let temperature = if shot == 0 { 6504.0 } else { f64::from(shot) };
        let gains = gains_for(&matrix, [2.0, 1.0, 1.5], shot, temperature, 0.0).unwrap();
        // A file that says no temperature is taken as D65, which is off the locus of Planck: its
        // gains are only near.
        if shot == 0 {
            assert!(gains.iter().all(|gain| *gain > 0.0), "{gains:?}");
        } else {
            assert!(near(gains, [2.0, 1.0, 1.5]), "{shot}: {gains:?}");
        }
    }
    let custom = settings(&[
        ("white_balance", SettingValue::Choice("custom".to_owned())),
        ("temperature", SettingValue::Number(5600.0)),
    ]);
    assert!(near(
        gains_of(&sensor(8, 6), 5600, &custom),
        [2.0, 1.0, 1.5]
    ));
}

#[test]
fn a_bluer_white_raises_the_gain_of_red_and_lowers_that_of_blue_and_a_redder_one_the_other_way() {
    let matrix = xyz_from_rgb(REC2020, D65);
    let shot = [2.0, 1.0, 1.5];
    let bluer = gains_for(&matrix, shot, 5600, 8000.0, 0.0).unwrap();
    assert!(bluer[0] > shot[0] && bluer[2] < shot[2], "{bluer:?}");
    let redder = gains_for(&matrix, shot, 5600, 3200.0, 0.0).unwrap();
    assert!(redder[0] < shot[0] && redder[2] > shot[2], "{redder:?}");
    assert_eq!((bluer[1], redder[1]), (1.0, 1.0));
    // A greener white is made neutral by less green: more of red and blue against it.
    let greener = gains_for(&matrix, shot, 5600, 5600.0, 50.0).unwrap();
    assert!(greener[0] > shot[0] && greener[2] > shot[2], "{greener:?}");
    // A matrix with no inverse gives none.
    assert_eq!(gains_for(&[[0.0; 3]; 3], shot, 5600, 8000.0, 0.0), None);
}

#[test]
fn a_white_is_on_the_locus_of_planck_and_a_tint_moves_it_across_toward_green() {
    for kelvins in [2856.0, 4000.0, 5000.0, 6500.0] {
        let found = temperature_of(white_of(kelvins, 0.0));
        assert!(
            (found - kelvins).abs() < 0.01 * kelvins,
            "{kelvins}: {found}"
        );
    }
    let plain = uv_of(white_of(5000.0, 0.0));
    let green = uv_of(white_of(5000.0, 60.0));
    let magenta = uv_of(white_of(5000.0, -60.0));
    assert!(green[1] > plain[1] && magenta[1] < plain[1]);
    // 60 of tint is a Δuv of 0.02.
    let apart = (green[0] - plain[0]).hypot(green[1] - plain[1]);
    assert!((apart - 0.02).abs() < 1e-9, "{apart}");
}

#[test]
fn a_mosaic_is_a_picture_of_the_size_that_it_develops_into_and_is_developed_on_the_processor() {
    // A grey half way from black to white, balanced by gains of 1: grey of 0.5 in the working
    // space, whose matrix is the identity.
    let read = Sensor {
        as_shot: [1.0; 3],
        ..sensor(4, 4)
    };
    let half = f32::midpoint(read.levels.black[0], read.levels.white);
    let grey = Mosaic {
        width: 4,
        height: 4,
        cfa: Cfa::Rggb,
        bits: 16,
        samples: vec![half.round() as u16; 16],
    };
    let mosaic = Arc::new(grey);
    let sensor = Arc::new(read);
    for (tier, size) in [(Tier::Half, (2, 2)), (Tier::Full, (4, 4))] {
        let develop = develop_of(&sensor, 5600, &RawSettings::default(), tier, false).unwrap();
        let picture = NativePicture::of_mosaic(
            7,
            RawMosaic {
                mosaic: Arc::clone(&mosaic),
                sensor: Arc::clone(&sensor),
                develop,
            },
        )
        .unwrap();
        assert_eq!(picture.format, PictureFormat::Mosaic);
        assert_eq!(picture.format.drawn(), PictureFormat::RgbaF16);
        assert_eq!((picture.width, picture.height), size);
        assert_eq!(picture.chroma_size(), (0, 0));
        assert_eq!(picture.bytes(), 32, "the samples of the mosaic");
        let developed = picture.developed().unwrap().unwrap();
        assert_eq!(developed.format, PictureFormat::RgbaF16);
        assert_eq!(
            (developed.width, developed.height, developed.frame),
            (size.0, size.1, 7)
        );
        assert_eq!(developed.mosaic, None);
        let [red, green, blue, alpha] = developed.rgba(1, 1);
        for value in [red, green, blue] {
            let value = crate::native::float_of_half(value);
            assert!((value - 0.5).abs() < 1e-3, "{tier:?}: {value}");
        }
        assert_eq!(alpha, crate::native::half_of(1.0));
    }
    // A picture of any other format is what it is already.
    assert_eq!(NativePicture::default().developed().unwrap(), None);
}

#[test]
fn a_developed_picture_is_made_a_thumbnail_of_srgb_codes() {
    let developed = Developed {
        width: 2,
        height: 1,
        pixels: vec![[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]],
    };
    let small = rgba_of(&developed, 2, 1);
    assert_eq!((small.width, small.height), (2, 1));
    assert_eq!(small.data, [0, 0, 0, 255, 255, 255, 255, 255]);
    // Linear 0.18 is about 118 in sRGB.
    let grey = Developed {
        width: 1,
        height: 1,
        pixels: vec![[0.18; 3]],
    };
    let code = rgba_of(&grey, 1, 1).data[0];
    assert!((117..=119).contains(&code), "{code}");
}

/// The file of `ProRes` RAW that the ignored tests read: the path in `COLUMBINA_PRORES_RAW`.
fn real_file() -> std::path::PathBuf {
    std::env::var_os("COLUMBINA_PRORES_RAW")
        .map(std::path::PathBuf::from)
        .expect("COLUMBINA_PRORES_RAW names a file of ProRes RAW")
}

#[test]
#[ignore = "needs a ProRes RAW file: its facts are of this source, of the size left of its crop, \
            with its sound and timecode read by libav"]
fn a_real_file_of_prores_raw_is_probed_by_its_source_with_its_sound_and_its_timecode() {
    let path = real_file();
    let facts = crate::probe(&path).unwrap();
    let video = facts.video.as_ref().unwrap();
    assert_eq!(video.codec, CODEC);
    assert_eq!(video.bits, 16);
    let raw = source().probe(&path).unwrap();
    assert_eq!(raw.facts, facts);
    assert_eq!(raw.size(Tier::Full), Some((video.width, video.height)));
    assert!(
        raw.facts.audio.is_some(),
        "the sound of the file, read by libav"
    );
}

#[test]
#[ignore = "needs a ProRes RAW file: a frame is a mosaic with the side data of its colours, \
            developed as shot to the grey of a grey card (to be checked against Final Cut Pro)"]
fn a_real_frame_of_prores_raw_is_developed_as_its_file_says() {
    let path = real_file();
    let clip = source().open(&path).unwrap();
    let none = RawSettings::default();
    let frame = clip
        .frame(&RawRequest {
            frame: 0,
            tier: Tier::Half,
            pixels: RawPixels::RgbaF16,
            settings: &none,
            target: None,
            cancel: None,
            best: false,
        })
        .unwrap();
    assert_eq!(frame.picture.format, PictureFormat::Mosaic);
    let raw = frame.picture.mosaic.as_ref().unwrap();
    assert!(raw.sensor.levels.white > raw.sensor.levels.black[0]);
    let developed = frame.picture.developed().unwrap().unwrap();
    assert_eq!(
        (developed.width, developed.height),
        clip.facts().size(Tier::Half).unwrap()
    );
}

#[test]
#[ignore = "needs a ProRes RAW file: what reads it through libav is given its mosaic, to be \
            developed as its file says (the thumbnails develop it), never its mosaic made Y'CbCr"]
fn a_real_file_of_prores_raw_is_developed_for_whoever_reads_it_through_libav() {
    let path = real_file();
    let mut decoder = VideoDecoder::open(&path, Hardware::Auto).unwrap();
    let decoded = decoder.decoded_at(0).unwrap();
    assert!(
        is_mosaic(decoded.raw()),
        "a mosaic with the side data of its colours"
    );
    let mut converter = crate::Converter::new();
    let picture = converter.native(&decoded).unwrap();
    assert_eq!(picture.format, PictureFormat::Mosaic);
    let picture = picture.developed().unwrap().unwrap();
    assert_eq!(picture.format, PictureFormat::RgbaF16);
    let raw = source().probe(&path).unwrap();
    assert_eq!(
        Some((picture.width, picture.height)),
        raw.size(Tier::Full),
        "the size left of its crop"
    );
    let small = converter.rgba_scaled(&decoded, 160, 90).unwrap();
    assert_eq!(small.data.len(), 160 * 90 * 4);
}

#[test]
#[ignore = "needs a ProRes RAW file: switched off, libav decodes its picture for no reader, and \
            the file is refused by the name of its source"]
fn a_real_file_of_prores_raw_switched_off_is_refused_by_every_reader() {
    let path = real_file();
    crate::raw::shared().set_prores_raw(false);
    let probed = crate::probe(&path).map(|_| ());
    let decoded = VideoDecoder::open(&path, Hardware::Off).map(|_| ());
    crate::raw::shared().set_prores_raw(true);
    for refused in [probed.unwrap_err(), decoded.unwrap_err()] {
        assert_eq!(refused.reason(), "needs_plugin", "{refused}");
        assert!(refused.to_string().contains(NAME), "{refused}");
    }
}
