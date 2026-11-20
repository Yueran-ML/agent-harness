//! The timecode of the first frame of a file and the name of its reel, as `probe` reads them
//! from files that the `ffmpeg` of the command line writes them into: `QuickTime` and MP4,
//! which keep the timecode in a `tmcd` track, and MXF, which keeps it in its packages.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use columbina_media::{probe, Rate};
use columbina_model::Timecode;

/// What a file is made with: the rate of its picture, its extension, the encoder of its
/// picture, and the options that say its timecode and its reel.
struct Made<'a> {
    name: &'a str,
    rate: &'a str,
    codec: &'a [&'a str],
    said: &'a [&'a str],
}

/// A second of a small picture, written with the timecode and the reel that are `said`. None
/// if there is no ffmpeg and it is not required: the test is then to be skipped.
///
/// # Panics
/// If ffmpeg is required (`COLUMBINA_REQUIRE_FFMPEG=1`) and is not there, or cannot make the
/// file: the encoders here are those of every build of ffmpeg.
fn made(directory: &Path, file: &Made) -> Option<PathBuf> {
    let Some(program) = support::ffmpeg_program() else {
        assert!(
            std::env::var("COLUMBINA_REQUIRE_FFMPEG").as_deref() != Ok("1"),
            "COLUMBINA_REQUIRE_FFMPEG is 1, and there is no ffmpeg on PATH or in COLUMBINA_FFMPEG"
        );
        eprintln!("skipped: there is no ffmpeg on PATH or in COLUMBINA_FFMPEG");
        return None;
    };
    let path = directory.join(file.name);
    let source = format!("testsrc2=size=320x180:rate={}:duration=1", file.rate);
    let output = Command::new(program)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg(source)
        .args(file.codec)
        .args(file.said)
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}: {}",
        file.name,
        String::from_utf8_lossy(&output.stderr)
    );
    Some(path)
}

/// `ProRes` Proxy, which `QuickTime` and MXF both take, and every build of libav decodes.
const PRORES: [&str; 4] = ["-c:v", "prores_ks", "-profile:v", "0"];
/// Motion JPEG, which MP4 takes.
const MJPEG: [&str; 4] = ["-c:v", "mjpeg", "-pix_fmt", "yuvj420p"];

const PAL: Rate = Rate { num: 25, den: 1 };
const NTSC: Rate = Rate {
    num: 30000,
    den: 1001,
};

#[test]
fn the_timecode_and_the_reel_of_a_quicktime_file_are_read_from_its_timecode_track() {
    let directory = tempfile::tempdir().unwrap();
    let Some(path) = made(
        directory.path(),
        &Made {
            name: "one-hour.mov",
            rate: "25",
            codec: &PRORES,
            said: &[
                "-timecode",
                "01:00:00:00",
                "-metadata:s:v",
                "reel_name=A001",
            ],
        },
    ) else {
        return;
    };
    let facts = probe(&path).unwrap();
    assert_eq!(facts.video.as_ref().unwrap().rate, PAL);
    assert_eq!(facts.timecode, Some(Timecode::hour(PAL)));
    assert_eq!(facts.timecode.unwrap().text(PAL), "01:00:00:00");
    // The reel is in the `tmcd` track, which is not the picture.
    assert_eq!(facts.reel.as_deref(), Some("A001"));
}

#[test]
fn a_timecode_that_drops_frames_is_read_as_one_at_29_97_frames_a_second() {
    let directory = tempfile::tempdir().unwrap();
    let Some(path) = made(
        directory.path(),
        &Made {
            name: "drop-frame.mov",
            rate: "30000/1001",
            codec: &PRORES,
            said: &[
                "-timecode",
                "01:00:00;00",
                "-metadata:s:v",
                "reel_name=B 002",
            ],
        },
    ) else {
        return;
    };
    let facts = probe(&path).unwrap();
    assert_eq!(facts.video.as_ref().unwrap().rate, NTSC);
    // An hour of the clock at 29.97: 107892 frames, 108 fewer than timecode that drops none.
    assert_eq!(
        facts.timecode,
        Some(Timecode {
            frame: 107_892,
            drop_frame: true
        })
    );
    assert_eq!(facts.timecode.unwrap().text(NTSC), "01:00:00;00");
    assert_eq!(facts.reel.as_deref(), Some("B 002"));
}

#[test]
fn the_timecode_of_an_mp4_file_is_read_from_its_timecode_track() {
    let directory = tempfile::tempdir().unwrap();
    let Some(path) = made(
        directory.path(),
        &Made {
            name: "late.mp4",
            rate: "25",
            codec: &MJPEG,
            said: &[
                "-timecode",
                "10:20:30:12",
                "-metadata:s:v",
                "reel_name=C003",
            ],
        },
    ) else {
        return;
    };
    let facts = probe(&path).unwrap();
    assert_eq!(
        facts.timecode,
        Some(Timecode {
            frame: ((10 * 60 + 20) * 60 + 30) * 25 + 12,
            drop_frame: false
        })
    );
    // The muxer of MP4 writes a timecode track without the name of a reel (FFmpeg 8.1); one
    // that kept it would be read.
    assert!(matches!(facts.reel.as_deref(), None | Some("C003")));
}

#[test]
fn the_timecode_and_the_reel_of_an_mxf_file_are_read_from_its_packages() {
    let directory = tempfile::tempdir().unwrap();
    // With a reel, MXF has a source package of the tape, whose timecode and name are tags of
    // the picture.
    let Some(taped) = made(
        directory.path(),
        &Made {
            name: "taped.mxf",
            rate: "25",
            codec: &PRORES,
            said: &["-timecode", "01:00:00:00", "-metadata", "reel_name=D004"],
        },
    ) else {
        return;
    };
    let facts = probe(&taped).unwrap();
    assert_eq!(facts.timecode, Some(Timecode::hour(PAL)));
    assert_eq!(facts.reel.as_deref(), Some("D004"));
    // Without one, the timecode is that of the material package, a tag of the container.
    let plain = made(
        directory.path(),
        &Made {
            name: "untaped.mxf",
            rate: "30000/1001",
            codec: &PRORES,
            said: &["-timecode", "00:59:59;28"],
        },
    )
    .unwrap();
    let facts = probe(&plain).unwrap();
    assert_eq!(
        facts.timecode,
        Some(Timecode {
            frame: 107_890,
            drop_frame: true
        })
    );
    assert_eq!(facts.reel, None);
}

#[test]
fn a_file_that_says_no_timecode_and_no_reel_has_none() {
    let directory = tempfile::tempdir().unwrap();
    let Some(path) = made(
        directory.path(),
        &Made {
            name: "plain.mov",
            rate: "25",
            codec: &PRORES,
            said: &[],
        },
    ) else {
        return;
    };
    let facts = probe(&path).unwrap();
    assert!(facts.video.is_some());
    assert_eq!((facts.timecode, facts.reel.as_deref()), (None, None));
    // And so it is written as it was before they were read: without either.
    let written = serde_json::to_value(&facts).unwrap();
    assert!(written.get("timecode").is_none() && written.get("reel").is_none());
    // Sound alone has no frames to count a timecode in.
    if let Some(sound) = support::media(support::Sample::Wav) {
        let facts = probe(&sound.path).unwrap();
        assert_eq!((facts.timecode, facts.reel.as_deref()), (None, None));
    }
}
