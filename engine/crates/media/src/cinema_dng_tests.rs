//! The tests of `CinemaDNG` and of the raw files of photographs, of DNGs that the tests write
//! (`columbina_libraw::synthetic`): a sequence found from a frame or its folder, its gaps, its
//! rate (said, given, or asked for), its timecode, its reel and its identity; its frames
//! decoded and given as mosaics; and a raw still probed and developed as a photograph. What
//! needs the files of cameras is ignored, and says what it would check.
//!
//! None of these has run yet: they were written without a build (2026-11-24 and 2026-11-29).

use std::path::{Path, PathBuf};

use columbina_libraw::synthetic::Dng;
use columbina_model::{Rate, Timecode};

use super::*;
use crate::raw::{RawPixels, RawRequest, RawSettings, Registry, Route, Tier};
use crate::PictureFormat;

/// A frame of 32 × 24 sites that says a rate of 24 frames a second, the timecode
/// `01:00:00:00` and a reel.
fn frame() -> Dng {
    let mut dng = Dng::plain(32, 24);
    dng.frame_rate = Some((24, 1));
    // Frames 0, seconds 0, minutes 0, hours 1, in binary-coded decimal.
    dng.time_code = Some([0x00, 0x00, 0x00, 0x01, 0, 0, 0, 0]);
    dng.reel = Some("A001".to_owned());
    dng
}

/// Write the frames of `numbers` of `dng` as `clip_` and the number in six digits, `.dng`, in
/// `folder`; the path of the first.
fn write_sequence(folder: &Path, dng: &Dng, numbers: &[u64]) -> PathBuf {
    let bytes = dng.bytes();
    for number in numbers {
        std::fs::write(folder.join(format!("clip_{number:06}.dng")), &bytes).unwrap();
    }
    folder.join(format!("clip_{:06}.dng", numbers[0]))
}

/// Write at `path` what stands for an `AppleDouble` file of macOS in the tests: 4096 bytes that
/// look random, the same at every run.
pub(super) fn write_apple_double(path: &Path) {
    let bytes: Vec<u8> = (0..128_u32)
        .flat_map(|block| Sha256::digest(block.to_le_bytes()))
        .collect();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn a_name_of_a_frame_is_split_into_its_prefix_its_number_and_its_extension() {
    assert_eq!(
        split_name("A001_C002_000123.dng"),
        Some(("A001_C002_", "000123", ".dng"))
    );
    assert_eq!(split_name("frame7.DNG"), Some(("frame", "7", ".DNG")));
    assert_eq!(split_name("still.dng"), None);
    assert_eq!(split_name("clip_000001.tif"), None);
    assert_eq!(split_name("dng"), None);
}

#[test]
fn a_frame_names_the_sequence_of_its_folder_from_its_least_number_to_its_most() {
    let dir = tempfile::tempdir().unwrap();
    write_sequence(dir.path(), &frame(), &[3, 4, 5, 6]);
    // Another clip beside it, and a file of no sequence.
    std::fs::write(dir.path().join("other_000001.dng"), frame().bytes()).unwrap();
    std::fs::write(dir.path().join("other_000002.dng"), frame().bytes()).unwrap();
    std::fs::write(dir.path().join("notes.txt"), b"slate").unwrap();
    let sequence = Sequence::of_path(&dir.path().join("clip_000005.dng"))
        .unwrap()
        .unwrap();
    assert_eq!((sequence.first, sequence.last), (3, 6));
    assert_eq!(sequence.count(), 4);
    assert_eq!(sequence.digits, 6);
    assert_eq!(sequence.missing, [] as [u64; 0]);
    assert_eq!(sequence.first_path(), dir.path().join("clip_000003.dng"));
    assert_eq!(sequence.name(), "clip_[000003-000006].dng");
    assert_eq!(
        Sequence::of_path(&dir.path().join("notes.txt")).unwrap(),
        None
    );
}

#[test]
fn a_gap_in_a_sequence_is_shown_as_the_frame_before_it() {
    let dir = tempfile::tempdir().unwrap();
    write_sequence(dir.path(), &frame(), &[1, 2, 5, 6, 7]);
    let sequence = Sequence::of_path(&dir.path().join("clip_000001.dng"))
        .unwrap()
        .unwrap();
    assert_eq!(sequence.count(), 7);
    assert_eq!(sequence.missing, [3, 4]);
    assert_eq!(sequence.number_of(0), Some(1));
    assert_eq!(sequence.number_of(2), Some(2));
    assert_eq!(sequence.number_of(3), Some(2));
    assert_eq!(sequence.number_of(4), Some(5));
    assert_eq!(sequence.number_of(7), None);
    assert_eq!(sequence.number_of(-1), None);
}

#[test]
fn a_single_dng_and_a_sequence_mostly_missing_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let alone = dir.path().join("still.dng");
    std::fs::write(&alone, frame().bytes()).unwrap();
    let error = Sequence::of_path(&alone).unwrap_err();
    assert_eq!(error.reason(), "unsupported");
    assert!(error.to_string().contains("Photo page"), "{error}");
    let one = write_sequence(dir.path(), &frame(), &[1]);
    assert_eq!(Sequence::of_path(&one).unwrap_err().reason(), "unsupported");
    let sparse = tempfile::tempdir().unwrap();
    let first = write_sequence(sparse.path(), &frame(), &[1, 10]);
    let error = Sequence::of_path(&first).unwrap_err();
    assert!(error.to_string().contains("too far apart"), "{error}");
}

#[test]
fn two_numbers_too_far_apart_for_a_clip_are_refused_before_what_is_missing_is_counted() {
    // Of the first pair, twice what is missing is 2 to the power of 64; of the second, how many
    // there are from one to the other is that; the third pair is one number too far apart.
    for (first, last) in [(1, (1_u64 << 63) + 2), (0, u64::MAX), (1, MOST_FRAMES + 1)] {
        let dir = tempfile::tempdir().unwrap();
        let path = write_sequence(dir.path(), &frame(), &[first, last]);
        // Named by a frame of it, or by its folder.
        for named in [path.as_path(), dir.path()] {
            let error = Sequence::of_path(named).unwrap_err();
            assert_eq!(error.reason(), "unsupported");
            let said = format!("from {first} to {last} there are more than 10000000");
            assert!(error.to_string().ends_with(&said), "{error}");
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = write_sequence(dir.path(), &frame(), &[1, MOST_FRAMES]);
    let error = Sequence::of_path(&path).unwrap_err();
    let said = "9999998 of the 10000000 from 1 to 10000000 are missing";
    assert!(error.to_string().ends_with(said), "{error}");
}

#[test]
fn a_folder_is_its_one_sequence_and_one_of_two_sequences_is_refused_and_one_of_none_is_none() {
    let dir = tempfile::tempdir().unwrap();
    write_sequence(dir.path(), &frame(), &[10, 11, 12]);
    let sequence = Sequence::of_path(dir.path()).unwrap().unwrap();
    assert_eq!((sequence.first, sequence.last), (10, 12));
    std::fs::write(dir.path().join("b_01.dng"), frame().bytes()).unwrap();
    std::fs::write(dir.path().join("b_02.dng"), frame().bytes()).unwrap();
    let error = Sequence::of_path(dir.path()).unwrap_err();
    assert!(error.to_string().contains("more than one"), "{error}");
    // A folder of no sequence is no sequence, and no media either.
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(Sequence::of_path(empty.path()).unwrap(), None);
}

#[test]
fn the_files_that_macos_writes_beside_the_frames_of_a_folder_are_no_sequence_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_sequence(dir.path(), &frame(), &[1, 2, 3]);
    let alone = Sequence::of_path(dir.path()).unwrap();
    assert!(alone.is_some());
    // A volume of exFAT that a Mac wrote the frames to holds one beside each of them.
    for number in [1, 2, 3] {
        write_apple_double(&dir.path().join(format!("._clip_{number:06}.dng")));
    }
    assert_eq!(Sequence::of_path(dir.path()).unwrap(), alone);
    assert_eq!(Sequence::of_path(&first).unwrap(), alone);
}

#[test]
fn the_file_that_macos_writes_beside_a_frame_is_no_frame_where_it_is_named() {
    let dir = tempfile::tempdir().unwrap();
    write_sequence(dir.path(), &frame(), &[1, 2, 3]);
    for number in [1, 2, 3] {
        write_apple_double(&dir.path().join(format!("._clip_{number:06}.dng")));
    }
    let named = dir.path().join("._clip_000002.dng");
    assert_eq!(Sequence::of_path(&named).unwrap(), None);
    // As media, it is refused as none of CinemaDNG, and not as a frame that cannot be read.
    let error = probe(&named, None).unwrap_err();
    assert_eq!(error.reason(), "unsupported");
    assert!(
        error
            .to_string()
            .contains("it is not a frame or a folder of CinemaDNG"),
        "{error}"
    );
}

#[test]
fn a_sequence_is_probed_with_its_rate_its_timecode_and_its_reel() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_sequence(dir.path(), &frame(), &[1, 2, 3, 4, 5]);
    let raw = probe(&first, None).unwrap();
    assert_eq!(raw.source, ID);
    assert_eq!(raw.frames, 5);
    let video = raw.facts.video.as_ref().unwrap();
    assert_eq!(video.codec, CODEC);
    assert_eq!((video.width, video.height), (32, 24));
    assert_eq!(video.rate, Rate { num: 24, den: 1 });
    assert!(!video.still);
    assert_eq!(
        raw.facts.duration,
        Time {
            ticks: 5,
            scale: 24
        }
    );
    assert_eq!(
        raw.facts.timecode,
        Some(Timecode {
            frame: 24 * 3600,
            drop_frame: false
        })
    );
    assert_eq!(raw.facts.reel.as_deref(), Some("A001"));
    assert_eq!(raw.facts.audio, None);
    assert_eq!(raw.sizes, [(Tier::Full, 32, 24), (Tier::Half, 16, 12)]);
    assert_eq!(raw.settings, specs(raw_temperature(&raw)));
}

/// The temperature that the settings of a probed sequence start from.
fn raw_temperature(raw: &RawFacts) -> u32 {
    raw.metadata
        .get("white_balance_temperature")
        .and_then(|said| said.parse().ok())
        .unwrap_or(0)
}

#[test]
fn a_sequence_that_says_no_rate_needs_one_and_takes_the_one_given() {
    let dir = tempfile::tempdir().unwrap();
    let mut dng = frame();
    dng.frame_rate = None;
    dng.reel = None;
    let first = write_sequence(dir.path(), &dng, &[1, 2, 3]);
    let error = probe(&first, None).unwrap_err();
    assert_eq!(error.reason(), "needs_rate");
    assert!(
        matches!(&error, MediaError::NeedsRate { path } if Path::new(path) == first),
        "{error:?}"
    );
    let given = Rate { num: 25, den: 1 };
    let raw = probe(&first, Some(given)).unwrap();
    assert_eq!(raw.facts.video.as_ref().unwrap().rate, given);
    assert_eq!(
        raw.facts.duration,
        Time {
            ticks: 3,
            scale: 25
        }
    );
    // The reel of a sequence that says none is the name of its folder.
    let folder = dir.path().file_name().unwrap().to_str().unwrap();
    assert_eq!(raw.facts.reel.as_deref(), Some(folder));
    // A rate of the file wins over one given.
    let said = tempfile::tempdir().unwrap();
    let first = write_sequence(said.path(), &frame(), &[1, 2]);
    let raw = probe(&first, Some(given)).unwrap();
    assert_eq!(raw.facts.video.as_ref().unwrap().rate.num, 24);
}

#[test]
fn rates_of_ntsc_are_made_exact_and_others_lowest_terms() {
    assert_eq!(
        rate_of(23976, 1000),
        Some(Rate {
            num: 24000,
            den: 1001
        })
    );
    assert_eq!(
        rate_of(2997, 100),
        Some(Rate {
            num: 30000,
            den: 1001
        })
    );
    assert_eq!(rate_of(50, 2), Some(Rate { num: 25, den: 1 }));
    assert_eq!(rate_of(0, 1), None);
    assert_eq!(rate_of(-24, 1), None);
    assert_eq!(rate_of(24, 0), None);
    assert_eq!(rate_of(5000, 1), None);
}

#[test]
fn a_time_code_of_smpte_is_the_timecode_of_the_first_frame() {
    let rate = Rate { num: 25, den: 1 };
    // 10:20:30:12, in binary-coded decimal.
    let code = [0x12, 0x30, 0x20, 0x10, 0, 0, 0, 0];
    let expected = ((10 * 60 + 20) * 60 + 30) * 25 + 12;
    assert_eq!(
        timecode_of(code, rate),
        Some(Timecode {
            frame: expected,
            drop_frame: false
        })
    );
    // Seconds of 75 are no time.
    assert_eq!(timecode_of([0, 0x75, 0, 0, 0, 0, 0, 0], rate), None);
    let ntsc = Rate {
        num: 30000,
        den: 1001,
    };
    let dropping = timecode_of([0x42, 0, 0, 0, 0, 0, 0, 0], ntsc).unwrap();
    assert!(dropping.drop_frame);
}

#[test]
fn the_tags_of_cinemadng_are_read_from_the_first_directory_and_nothing_else_is() {
    let tags = cinema_tags(&frame().bytes());
    assert_eq!(tags.frame_rate, Some((24, 1)));
    assert_eq!(tags.time_code, Some([0, 0, 0, 1, 0, 0, 0, 0]));
    assert_eq!(tags.reel.as_deref(), Some("A001"));
    assert_eq!(
        cinema_tags(&Dng::plain(32, 24).bytes()),
        CinemaTags::default()
    );
    // Bytes that are no TIFF, or cut short, say nothing and break nothing.
    assert_eq!(cinema_tags(b"not a tiff"), CinemaTags::default());
    let bytes = frame().bytes();
    for length in [0, 4, 8, 10, 40, 200] {
        let _ = cinema_tags(&bytes[..length.min(bytes.len())]);
    }
}

#[test]
fn the_identity_of_a_sequence_changes_when_a_frame_is_added_at_its_end() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_sequence(dir.path(), &frame(), &[1, 2, 3]);
    let before = Sequence::of_path(&first)
        .unwrap()
        .unwrap()
        .identity()
        .unwrap();
    assert_eq!(
        before,
        Sequence::of_path(&first)
            .unwrap()
            .unwrap()
            .identity()
            .unwrap()
    );
    assert_eq!(before.size, 3 * frame().bytes().len() as u64);
    assert_eq!(before.digest.len(), 64);
    write_sequence(dir.path(), &frame(), &[4]);
    let after = Sequence::of_path(&first)
        .unwrap()
        .unwrap()
        .identity()
        .unwrap();
    assert_ne!(before.digest, after.digest);
}

#[test]
fn the_frames_of_one_sequence_given_together_are_taken_in_once() {
    let dir = tempfile::tempdir().unwrap();
    write_sequence(dir.path(), &frame(), &[1, 2, 3]);
    let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
    let kept = once_each(vec![
        path("clip_000002.dng"),
        path("clip_000001.dng"),
        "C:/elsewhere/a.mp4".to_owned(),
        path("clip_000003.dng"),
        dir.path().to_string_lossy().into_owned(),
    ]);
    assert_eq!(
        kept,
        [path("clip_000002.dng"), "C:/elsewhere/a.mp4".to_owned()]
    );
}

#[test]
fn a_dng_is_routed_to_cinemadng_and_a_still_taken_in_by_its_codec() {
    let registry = Registry::new();
    let Route::Raw(source) = registry.route(Path::new("C:/a/clip_000001.DNG")) else {
        panic!("not routed to a source");
    };
    assert_eq!(source.id(), ID);
    let Route::Raw(source) = registry.route_media(
        Path::new("C:/a/clip_000001.dng"),
        Some(crate::raw_still::CODEC),
    ) else {
        panic!("not routed to a source");
    };
    assert_eq!(source.id(), crate::raw_still::ID);
    let Route::Raw(source) = registry.route(Path::new("C:/a/IMG_0001.CR3")) else {
        panic!("not routed to a source");
    };
    assert_eq!(source.id(), crate::raw_still::ID);
    assert!(columbina_model::raw::valid_id(ID));
    assert!(columbina_model::raw::valid_id(crate::raw_still::ID));
}

#[test]
fn a_frame_of_a_sequence_is_a_mosaic_developed_with_the_settings_of_its_clip() {
    let dir = tempfile::tempdir().unwrap();
    let mut dng = frame();
    dng.neutral = Some([0.5, 1.0, 0.8]);
    let first = write_sequence(dir.path(), &dng, &[1, 2, 3, 5]);
    let clip = CinemaDng.open(&first).unwrap();
    assert_eq!(clip.facts().frames, 5);
    let settings = RawSettings::default();
    let request = |frame| RawRequest {
        frame,
        tier: Tier::Full,
        pixels: RawPixels::RgbaF16,
        settings: &settings,
        target: None,
        cancel: None,
        best: false,
    };
    for frame in 0..5 {
        let developed = clip.frame(&request(frame)).unwrap();
        assert_eq!(developed.picture.frame, frame);
        assert_eq!(developed.picture.format, PictureFormat::Mosaic);
        let mosaic = developed.picture.mosaic.as_ref().unwrap();
        assert_eq!((mosaic.mosaic.width, mosaic.mosaic.height), (32, 24));
        let gains = mosaic.develop.gains;
        assert!((gains[0] - 2.0).abs() < 1e-3, "{gains:?}");
        assert!((gains[2] - 1.25).abs() < 1e-3, "{gains:?}");
    }
    assert!(matches!(
        clip.frame(&request(5)),
        Err(MediaError::OutOfRange { frame: 5, .. })
    ));
    // White balances of our own: a bluer white than another lowers the gain of blue.
    let custom = |kelvins: f64| {
        RawSettings(BTreeMap::from([
            (
                "white_balance".to_owned(),
                SettingValue::Choice("custom".to_owned()),
            ),
            ("temperature".to_owned(), SettingValue::Number(kelvins)),
        ]))
    };
    let (warm, cool) = (custom(4000.0), custom(9000.0));
    let blue = |settings: &RawSettings| {
        clip.frame(&RawRequest {
            settings,
            ..request(0)
        })
        .unwrap()
        .picture
        .mosaic
        .unwrap()
        .develop
        .gains[2]
    };
    assert!(blue(&cool) < blue(&warm), "{} {}", blue(&cool), blue(&warm));
}

#[test]
fn a_raw_still_is_probed_as_a_still_and_developed_as_a_photograph() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.dng");
    let mut dng = Dng::plain(40, 30);
    dng.orientation = 6;
    std::fs::write(&path, dng.bytes()).unwrap();
    let raw = crate::raw_still::probe(&path).unwrap();
    let video = raw.facts.video.as_ref().unwrap();
    assert!(video.still);
    assert_eq!(video.codec, crate::raw_still::CODEC);
    assert_eq!((video.width, video.height), (40, 30));
    assert_eq!(raw.frames, 1);
    let still = crate::photo::decode(&path).unwrap();
    assert_eq!(still.format, crate::photo::Format::Raw);
    assert_eq!((still.pixels.width, still.pixels.height), (40, 30));
    assert_eq!(still.pixels.channels, crate::photo::Channels::Rgb);
    assert_eq!(
        still.codes,
        Some(crate::photo::Codes {
            primaries: 9,
            transfer: 8
        })
    );
    let crate::photo::Samples::F32(samples) = &still.pixels.samples else {
        panic!("not floats");
    };
    assert_eq!(samples.len(), 40 * 30 * 3);
    // Every sample at the middle of 12 bits, behind a camera whose colours are XYZ: grey, as
    // bright everywhere.
    let first = [samples[0], samples[1], samples[2]];
    for pixel in samples.as_chunks::<3>().0 {
        for (value, wanted) in pixel.iter().zip(first) {
            assert!((value - wanted).abs() < 1e-3, "{pixel:?} {first:?}");
        }
    }
    let working = crate::photo::working(&still).unwrap();
    assert_eq!((working.width, working.height), (40, 30));
}

#[test]
#[ignore = "needs a folder of CinemaDNG of a camera (Blackmagic, DJI, Sigma fp), named by \
            COLUMBINA_CINEMADNG"]
fn a_folder_of_cinemadng_of_a_camera_is_probed_and_its_frames_developed() {
    let folder = PathBuf::from(std::env::var_os("COLUMBINA_CINEMADNG").expect("the folder"));
    let raw = probe(&folder, Some(Rate { num: 24, den: 1 })).unwrap();
    assert!(raw.frames > 1);
    let clip = CinemaDng.open(&Sequence::of_path(&folder).unwrap().unwrap().first_path());
    let clip = clip.unwrap();
    let settings = RawSettings::default();
    for frame in [0, raw.frames / 2, raw.frames - 1] {
        let developed = clip
            .frame(&RawRequest {
                frame,
                tier: Tier::Full,
                pixels: RawPixels::RgbaF16,
                settings: &settings,
                target: None,
                cancel: None,
                best: true,
            })
            .unwrap();
        assert!(developed.picture.developed().is_ok());
    }
}
