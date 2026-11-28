//! The reader of the source monitor on camera raw: a sequence of `CinemaDNG` that the test writes
//! (`columbina_libraw::synthetic`), read through its source frame after frame, every frame a key
//! frame, its frames developed by whoever is handed them.
//!
//! None of these has run yet: they were written without a build (2026-11-25).

use std::path::Path;

use columbina_media::columbina_libraw::synthetic::Dng;
use columbina_media::PictureFormat;
use columbina_model::{ColorOverride, Identity, Media, Slate};

use super::*;

/// Write a sequence of `count` frames of 32 × 24 sites at 25 a second into `folder`, and give it
/// as media, as its source says it.
fn sequence(folder: &Path, count: u64) -> Media {
    let mut dng = Dng::plain(32, 24);
    dng.frame_rate = Some((25, 1));
    let bytes = dng.bytes();
    for number in 1..=count {
        std::fs::write(folder.join(format!("A001_{number:06}.dng")), &bytes).unwrap();
    }
    let first = folder.join("A001_000001.dng");
    let probed = columbina_media::cinema_dng::probe(&first, None).unwrap();
    Media {
        id: "m1".into(),
        path: first.to_string_lossy().into_owned(),
        identity: Identity {
            size: 1,
            modified_us: 0,
            digest: "0".repeat(64),
        },
        facts: probed.facts,
        proxy: None,
        name: "A001".into(),
        bin: None,
        mark_in: None,
        mark_out: None,
        color_override: ColorOverride::default(),
        audio_config: None,
        slate: Slate::default(),
        raw: None,
        read_by: Some(columbina_media::cinema_dng::ID.into()),
        ai: columbina_model::ai::MediaAi::default(),
    }
}

/// The number of a frame that the reader gave.
fn number(frame: Result<Frame, MediaError>) -> i64 {
    frame.expect("a frame").frame()
}

#[test]
fn a_sequence_of_cinema_dng_is_read_through_its_source_every_frame_a_key_frame() {
    let dir = tempfile::tempdir().unwrap();
    let media = sequence(dir.path(), 4);
    let mut reader = Reader::of_raw(&media, Path::new(&media.path), None)
        .expect("CinemaDNG is camera raw")
        .expect("it is read");
    assert_eq!(reader.name(), "camera_raw");
    assert_eq!(reader.tier(), Some("full"));
    assert_eq!(
        reader.last_frame(),
        Some(3),
        "known before any frame is read"
    );
    assert_eq!(reader.keyframe_at_or_before(2), Some(2));
    assert_eq!(reader.keyframe_at_or_before(4), None);
    assert_eq!(reader.shape(), (32, 24, 16));
    // A frame sought, and those after it, to the end.
    assert_eq!(number(reader.decoded_at(1)), 1);
    let next: Vec<i64> = std::iter::from_fn(|| reader.next_decoded().ok().flatten())
        .map(|frame| Frame::frame(&frame))
        .collect();
    assert_eq!(next, [2, 3]);
    // Beyond the last, the last is named.
    let Err(MediaError::OutOfRange { last, .. }) = reader.decoded_at(9) else {
        panic!("frame 9 is beyond the sequence");
    };
    assert_eq!(last, Some(3));
    // What the converter is handed is developed as a mosaic, to be developed as it is drawn.
    let Ok(Frame::Raw(job)) = reader.decoded_at(2) else {
        panic!("a frame of camera raw");
    };
    let picture = job.develop().unwrap();
    assert_eq!(picture.format, PictureFormat::Mosaic);
    assert_eq!((picture.frame, picture.width, picture.height), (2, 32, 24));
}

#[test]
fn media_that_libav_reads_has_no_reader_of_camera_raw() {
    let dir = tempfile::tempdir().unwrap();
    let mut media = sequence(dir.path(), 2);
    media.path = dir.path().join("clip.mov").to_string_lossy().into_owned();
    if let Some(video) = &mut media.facts.video {
        video.codec = "h264".into();
    }
    assert!(Reader::of_raw(&media, Path::new(&media.path), None).is_none());
}
