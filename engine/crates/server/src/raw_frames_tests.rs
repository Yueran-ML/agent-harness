//! The pictures of camera raw read apart from the pool: made small pictures of bytes for whoever
//! reads their pixels, a still named by its path read by `LibRaw` as its file says, and a DNG
//! taken in as a still of TIFF refused.
//!
//! None of these has run yet: they were written without a build (2026-11-25, the last
//! 2026-11-29).

use std::path::Path;

use columbina_media::columbina_libraw::synthetic::Dng;
use columbina_media::raw::{picture_of, RawPixels};
use columbina_media::{NativePicture, PictureFormat};

use super::*;

/// A picture of camera raw of `width` × `height` whose pixels are `pixels`, in words of 16 bits
/// (or the bits of half floats), as a plugin develops it.
fn developed(width: u32, height: u32, pixels: RawPixels, values: &[[u16; 4]]) -> NativePicture {
    let data: Vec<u8> = values
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    picture_of(0, width, height, pixels, data).unwrap()
}

#[test]
fn a_picture_of_words_is_made_bytes_by_the_pixel_nearest_the_middle_of_each() {
    let picture = developed(
        2,
        1,
        RawPixels::Rgba16,
        &[[0, 32_768, 65_535, 65_535], [257, 514, 771, 0]],
    );
    let same = rgba_of(&picture, 2, 1).unwrap();
    assert_eq!((same.width, same.height), (2, 1));
    assert_eq!(same.data, [0, 128, 255, 255, 1, 2, 3, 255], "alpha is 255");
    // Four across, each takes the pixel under its middle: the first two the first, and so on.
    let wider = rgba_of(&picture, 4, 1).unwrap();
    assert_eq!(
        wider.data,
        [0, 128, 255, 255, 0, 128, 255, 255, 1, 2, 3, 255, 1, 2, 3, 255]
    );
}

#[test]
fn half_floats_of_linear_light_are_encoded_by_the_curve_of_srgb_and_cut_to_one() {
    // 0, a half and two, as half floats; and one that is not a number.
    let (zero, half, two, nan) = (0x0000, 0x3800, 0x4000, 0x7e00);
    let picture = developed(
        2,
        1,
        RawPixels::RgbaF16,
        &[[zero, half, two, 0x3c00], [nan, half, zero, 0x3c00]],
    );
    let made = rgba_of(&picture, 2, 1).unwrap();
    // The curve of sRGB takes a half to 0.7354, which is 188 of 255.
    assert_eq!(made.data, [0, 188, 255, 255, 0, 188, 0, 255]);
}

#[test]
fn a_picture_of_ycbcr_is_no_picture_of_camera_raw() {
    let picture = NativePicture {
        width: 2,
        height: 2,
        format: PictureFormat::Nv12,
        ..NativePicture::default()
    };
    let error = rgba_of(&picture, 2, 2).unwrap_err();
    assert_eq!(error.reason(), "unsupported");
}

#[test]
fn a_file_that_libav_reads_is_not_opened_as_camera_raw() {
    assert!(RawFrames::of_path(Path::new("A001.mov")).is_none());
    assert!(still_of_path(Path::new("still.png")).is_none());
}

#[test]
fn a_braw_whose_plugin_is_not_installed_is_refused_by_the_name_of_its_plugin() {
    // The registry of the process holds no plugin in the unit tests.
    let Some(Err(error)) = RawFrames::of_path(Path::new("A001_C002.braw")) else {
        panic!("a file of Blackmagic RAW is no file of libav");
    };
    assert_eq!(error.reason(), "needs_plugin");
}

#[test]
fn a_dng_named_by_its_path_is_a_still_of_libraw_given_as_a_mosaic_at_its_whole_size() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("IMG_0001.dng");
    std::fs::write(&path, Dng::plain(40, 30).bytes()).unwrap();
    let frames = RawFrames::of_path(&path)
        .expect("a DNG is camera raw")
        .unwrap();
    assert_eq!(frames.facts().source, columbina_media::raw_still::ID);
    assert_eq!(frames.tier(), Tier::Full);
    assert_eq!(frames.last(), 0, "a still has one frame");
    let picture = still_of_path(&path).unwrap().unwrap();
    assert_eq!(picture.format, PictureFormat::Mosaic);
    assert_eq!(picture.frame, 0);
    assert_eq!((picture.width, picture.height), frames.size());
    // Developed on the processor for whoever reads its pixels: of the size asked, opaque, and
    // of one colour, as every site of it holds the same sample.
    let rgba = frames.rgba(0, 8, 6).unwrap();
    assert_eq!((rgba.width, rgba.height), (8, 6));
    assert_eq!(rgba.data.len(), 8 * 6 * 4);
    let pixels = rgba.data.as_chunks::<4>().0;
    assert_eq!(pixels[0][3], 255);
    let apart = pixels
        .iter()
        .filter(|pixel| {
            pixel
                .iter()
                .zip(pixels[0])
                .any(|(value, first)| value.abs_diff(first) > 2)
        })
        .count();
    assert_eq!(apart, 0, "the bound of 2 is a guess until it is run");
}

#[test]
fn a_dng_taken_in_as_a_still_of_tiff_is_refused_and_not_read_as_the_first_of_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = Dng::plain(40, 30).bytes();
    for number in 1..=3 {
        std::fs::write(dir.path().join(format!("IMG_{number:04}.dng")), &bytes).unwrap();
    }
    // As an engine that read a DNG with libav took in the second.
    let mut media = Media::clone(&Project::sample().media[0]);
    media.path = dir
        .path()
        .join("IMG_0002.dng")
        .to_string_lossy()
        .into_owned();
    let video = media
        .facts
        .video
        .as_mut()
        .expect("the sample has a picture");
    video.codec = "tiff".into();
    video.still = true;
    let Some(Err(error)) = RawFrames::of_media(None, &media, "", None, false) else {
        panic!("a still is no frame of CinemaDNG");
    };
    assert_eq!(error.reason(), "unsupported");
    assert!(error.to_string().contains("Photo page"), "{error}");
    // Media of the same file that is no still is the sequence of the three.
    let video = media
        .facts
        .video
        .as_mut()
        .expect("the sample has a picture");
    video.still = false;
    let frames = RawFrames::of_media(None, &media, "", None, false)
        .expect("a DNG is camera raw")
        .unwrap();
    assert_eq!(frames.facts().source, columbina_media::cinema_dng::ID);
    assert_eq!(frames.last(), 2);
}
