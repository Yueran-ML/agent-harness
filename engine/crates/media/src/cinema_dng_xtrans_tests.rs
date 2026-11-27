//! The tests of what is behind X-Trans, of DNGs that the tests write
//! (`columbina_libraw::synthetic`, a `CFARepeatPatternDim` of six by six): a raw still taken in
//! and developed on the Photo page, given to a timeline as a mosaic that develops at a third of
//! its size at its half tier, and a sequence of `CinemaDNG` refused.
//!
//! None of these has run yet: they were written without a build (2026-11-27).

use columbina_libraw::synthetic::Dng;
use columbina_raw::Demosaic;

use super::*;
use crate::raw::{RawPixels, RawRequest, RawSettings, RawSource, Tier};

/// A DNG of `width` × `height` sites behind the layout of the X-Trans sensors from a site where
/// a period begins (0 red, 1 green, 2 blue, as `CFAPattern` writes them), every sample at the
/// middle of 12 bits.
fn xtrans_dng(width: u32, height: u32) -> Dng {
    let rows: [[u8; 6]; 6] = [
        [1, 1, 0, 1, 1, 2],
        [1, 1, 2, 1, 1, 0],
        [2, 0, 1, 0, 2, 1],
        [1, 1, 2, 1, 1, 0],
        [1, 1, 0, 1, 1, 2],
        [0, 2, 1, 2, 0, 1],
    ];
    let mut dng = Dng::plain(width, height);
    dng.pattern = Some((6, 6, rows.concat()));
    dng
}

#[test]
fn a_raw_still_behind_xtrans_is_probed_with_a_half_tier_of_a_third_and_developed_as_a_photograph() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.dng");
    std::fs::write(&path, xtrans_dng(36, 30).bytes()).unwrap();
    let raw = crate::raw_still::probe(&path).unwrap();
    assert_eq!(raw.size(Tier::Full), Some((36, 30)));
    assert_eq!(raw.size(Tier::Half), Some((12, 10)));
    let still = crate::photo::decode(&path).unwrap();
    assert_eq!(still.format, crate::photo::Format::Raw);
    assert_eq!((still.pixels.width, still.pixels.height), (36, 30));
    let crate::photo::Samples::F32(samples) = &still.pixels.samples else {
        panic!("not floats");
    };
    assert_eq!(samples.len(), 36 * 30 * 3);
    // Every sample at the middle of 12 bits, behind a camera whose colours are XYZ: grey, as
    // bright everywhere.
    let first = [samples[0], samples[1], samples[2]];
    for pixel in samples.as_chunks::<3>().0 {
        for (value, wanted) in pixel.iter().zip(first) {
            assert!((value - wanted).abs() < 1e-3, "{pixel:?} {first:?}");
        }
    }
}

#[test]
fn a_raw_still_behind_xtrans_on_a_timeline_develops_at_a_third_of_its_size_at_its_half_tier() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.dng");
    std::fs::write(&path, xtrans_dng(36, 30).bytes()).unwrap();
    let clip = crate::raw_still::source().open(&path).unwrap();
    let settings = RawSettings::default();
    for (tier, size, demosaic) in [
        (Tier::Half, (12, 10), Demosaic::Superpixel),
        (Tier::Full, (36, 30), Demosaic::Directional),
    ] {
        let frame = clip
            .frame(&RawRequest {
                frame: 0,
                tier,
                pixels: RawPixels::RgbaF16,
                settings: &settings,
                target: None,
                cancel: None,
                best: false,
            })
            .unwrap();
        let mosaic = frame.picture.mosaic.as_ref().unwrap();
        assert_ne!(mosaic.mosaic.cfa.xtrans(), None);
        assert_eq!(mosaic.develop.demosaic, demosaic);
        assert_eq!(mosaic.developed_size().unwrap(), size);
        let developed = mosaic.developed().unwrap();
        let developed_size = (
            u32::try_from(developed.width).unwrap(),
            u32::try_from(developed.height).unwrap(),
        );
        assert_eq!(developed_size, size);
    }
}

#[test]
fn a_sequence_of_cinemadng_behind_xtrans_is_refused_as_such() {
    let dir = tempfile::tempdir().unwrap();
    let mut dng = xtrans_dng(36, 30);
    dng.frame_rate = Some((24, 1));
    let bytes = dng.bytes();
    for number in [1_u64, 2, 3] {
        std::fs::write(dir.path().join(format!("clip_{number:06}.dng")), &bytes).unwrap();
    }
    let error = probe(&dir.path().join("clip_000001.dng"), None).unwrap_err();
    assert_eq!(error.reason(), "unsupported");
    assert!(error.to_string().contains("X-Trans"), "{error}");
}
