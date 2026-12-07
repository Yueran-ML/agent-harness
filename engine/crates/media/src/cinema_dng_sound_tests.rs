//! The tests of the sound of `CinemaDNG` and of its gaps, of DNGs and WAVs that the tests write
//! (`columbina_libraw::synthetic`, and a WAV of 16-bit PCM written here byte by byte): which WAV
//! is the sound of a sequence, where it starts, how long it lasts, its first samples as the
//! clip and as every reader of sound give them, and what is told of the frames that are missing.
//!
//! None of these has run yet: they were written without a build (2026-11-27). Their bounds:
//!
//! | bound | value | why |
//! |---|---|---|
//! | [`PCM`] | 1e-6 | 16-bit PCM made floats by libav is `v / 32768`, which a float holds exactly |

use std::path::{Path, PathBuf};

use columbina_libraw::synthetic::Dng;
use columbina_model::{Rate, Time, Timecode};

use super::super::{probe, told_gaps, CinemaDng, Sequence};
use super::*;
use crate::raw::{RawPixels, RawRequest, RawSettings, RawSource, Tier};

/// How far a sample of 16-bit PCM read through libav may lie from `v / 32768`.
const PCM: f32 = 1e-6;

/// A frame of 32 × 24 sites that says a rate of 24 frames a second and the timecode
/// `01:00:00:00`.
fn frame() -> Dng {
    let mut dng = Dng::plain(32, 24);
    dng.frame_rate = Some((24, 1));
    // Frames 0, seconds 0, minutes 0, hours 1, in binary-coded decimal.
    dng.time_code = Some([0x00, 0x00, 0x00, 0x01, 0, 0, 0, 0]);
    dng
}

/// Write the frames of `numbers` as `A001_C002_` and the number in six digits, `.dng`, in
/// `folder`; the path of the first.
fn write_sequence(folder: &Path, numbers: &[u64]) -> PathBuf {
    let bytes = frame().bytes();
    for number in numbers {
        std::fs::write(folder.join(format!("A001_C002_{number:06}.dng")), &bytes).unwrap();
    }
    folder.join(format!("A001_C002_{:06}.dng", numbers[0]))
}

/// A chunk of a `RIFF`: its name, the length of its bytes and the bytes, padded to an even
/// number of them.
fn chunk(name: [u8; 4], bytes: &[u8]) -> Vec<u8> {
    let mut chunk = name.to_vec();
    chunk.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_le_bytes());
    chunk.extend_from_slice(bytes);
    if !bytes.len().is_multiple_of(2) {
        chunk.push(0);
    }
    chunk
}

/// Write a WAV of mono 16-bit PCM at `rate` samples a second holding `samples`, with a `bext`
/// chunk whose time reference is `reference` where one is given (EBU Tech 3285: the time
/// reference is the 64 bits after 338 bytes of text, all of them left 0 here).
fn write_wav(path: &Path, rate: u32, samples: &[i16], reference: Option<u64>) {
    let mut format = 1_u16.to_le_bytes().to_vec();
    format.extend_from_slice(&1_u16.to_le_bytes());
    format.extend_from_slice(&rate.to_le_bytes());
    format.extend_from_slice(&(rate * 2).to_le_bytes());
    format.extend_from_slice(&2_u16.to_le_bytes());
    format.extend_from_slice(&16_u16.to_le_bytes());
    let mut chunks = b"WAVE".to_vec();
    if let Some(reference) = reference {
        let mut bext = vec![0_u8; 602];
        bext[338..346].copy_from_slice(&reference.to_le_bytes());
        chunks.extend(chunk(*b"bext", &bext));
    }
    chunks.extend(chunk(*b"fmt ", &format));
    let data: Vec<u8> = samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .collect();
    chunks.extend(chunk(*b"data", &data));
    std::fs::write(path, chunk(*b"RIFF", &chunks)).unwrap();
}

/// A ramp of `count` samples: the sample `at` is `at` (below 32768).
fn ramp(count: usize) -> Vec<i16> {
    (0..count)
        .map(|at| i16::try_from(at % 32768).unwrap())
        .collect()
}

/// A sample of 16-bit PCM as libav gives it.
fn float_of(sample: i64) -> f32 {
    f32::from(i16::try_from(sample).unwrap()) / 32768.0
}

/// The samples at 1 h after midnight at 48 kHz: where the first frame of [`frame`] is.
const AN_HOUR: u64 = 3600 * 48000;

fn names(listed: &[&str]) -> Vec<String> {
    listed.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn the_wav_of_a_sequence_is_the_one_named_by_its_prefix_else_the_only_one() {
    let two = names(&["A001_C002.wav", "B002_C001.WAV"]);
    assert_eq!(chosen("A001_C002_", &two), Some("A001_C002.wav"));
    assert_eq!(
        chosen("b002_c001_", &two),
        Some("B002_C001.WAV"),
        "whatever the case"
    );
    assert_eq!(chosen("A001_C002", &two), Some("A001_C002.wav"));
    assert_eq!(chosen("C003_", &two), None, "one of two others");
    let alone = names(&["take 7.Wav"]);
    assert_eq!(chosen("A001_C002_", &alone), Some("take 7.Wav"));
    assert_eq!(chosen("", &names(&["a.wav", "b.wav"])), None);
    assert_eq!(chosen("A001_", &[] as &[String]), None);
}

#[test]
fn the_wav_beside_the_frames_is_found_by_its_stem_or_alone_and_not_among_two_others() {
    let by_stem = tempfile::tempdir().unwrap();
    write_sequence(by_stem.path(), &[1, 2, 3]);
    write_wav(
        &by_stem.path().join("A001_C002.WAV"),
        48000,
        &ramp(10),
        None,
    );
    write_wav(&by_stem.path().join("other.wav"), 48000, &ramp(10), None);
    let sequence = Sequence::of_path(by_stem.path()).unwrap().unwrap();
    assert_eq!(
        wav_of(&sequence),
        Some(by_stem.path().join("A001_C002.WAV"))
    );

    let alone = tempfile::tempdir().unwrap();
    write_sequence(alone.path(), &[1, 2, 3]);
    write_wav(&alone.path().join("sound.wav"), 48000, &ramp(10), None);
    std::fs::write(alone.path().join("notes.txt"), b"slate").unwrap();
    let sequence = Sequence::of_path(alone.path()).unwrap().unwrap();
    assert_eq!(wav_of(&sequence), Some(alone.path().join("sound.wav")));

    let two = tempfile::tempdir().unwrap();
    write_sequence(two.path(), &[1, 2, 3]);
    write_wav(&two.path().join("a.wav"), 48000, &ramp(10), None);
    write_wav(&two.path().join("b.wav"), 48000, &ramp(10), None);
    let sequence = Sequence::of_path(two.path()).unwrap().unwrap();
    assert_eq!(wav_of(&sequence), None);
    let raw = probe(&two.path().join("A001_C002_000001.dng"), None).unwrap();
    assert_eq!((raw.facts.audio, raw.sound), (None, None));
}

#[test]
fn the_file_that_macos_writes_beside_the_only_wav_is_no_second_wav() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_sequence(dir.path(), &[1, 2, 3]);
    write_wav(&dir.path().join("take.wav"), 48000, &ramp(48000), None);
    let sequence = Sequence::of_path(dir.path()).unwrap().unwrap();
    let alone = wav_of(&sequence);
    assert_eq!(alone, Some(dir.path().join("take.wav")));
    // A volume of exFAT that a Mac wrote the WAV to holds one beside it.
    super::super::tests::write_apple_double(&dir.path().join("._take.wav"));
    assert_eq!(wav_of(&sequence), alone);
    // The media is heard as it was: the WAV to the end of its third frame.
    let raw = probe(&first, None).unwrap();
    assert_eq!(
        raw.metadata.get("sound_file").map(String::as_str),
        Some("take.wav")
    );
    assert_eq!(raw.sound.map(|sound| sound.frames), Some(6000));
}

#[test]
fn the_wav_is_placed_by_the_clocks_only_where_they_lie_within_a_second() {
    let rate = Rate { num: 24, den: 1 };
    let timecode = Some(Timecode {
        frame: 24 * 3600,
        drop_frame: false,
    });
    let at = |ticks: i64| {
        Some(Time {
            ticks,
            scale: 48000,
        })
    };
    let hour = i64::try_from(AN_HOUR).unwrap();
    // Begun 10 ms before the first frame: its sample 480 is heard with it.
    assert_eq!(
        lead_of(timecode, rate, at(hour - 480), 48000),
        (480, Placed::Clock)
    );
    assert_eq!(
        lead_of(timecode, rate, at(hour + 480), 48000),
        (-480, Placed::Clock)
    );
    assert_eq!(lead_of(timecode, rate, at(hour), 48000), (0, Placed::Clock));
    // Two seconds apart, or a time reference of midnight: not one clock.
    assert_eq!(
        lead_of(timecode, rate, at(hour - 96000), 48000),
        (0, Placed::FirstFrame)
    );
    assert_eq!(
        lead_of(timecode, rate, at(0), 48000),
        (0, Placed::FirstFrame)
    );
    assert_eq!(
        lead_of(None, rate, at(hour), 48000),
        (0, Placed::FirstFrame)
    );
    assert_eq!(
        lead_of(timecode, rate, None, 48000),
        (0, Placed::FirstFrame)
    );
    // At 23.976 a frame lasts 1001/24000 s: the hour of timecode is 3603.6 s.
    let ntsc = Rate {
        num: 24000,
        den: 1001,
    };
    assert_eq!(
        lead_of(timecode, ntsc, at(3_603_600 * 48 - 48), 48000),
        (48, Placed::Clock)
    );
}

#[test]
fn the_sound_ends_with_the_wav_or_with_the_last_frame_whichever_is_first() {
    let rate = Rate { num: 24, den: 1 };
    // 5 frames at 24 are 10000 samples at 48 kHz.
    assert_eq!(heard_frames(5, rate, 48000, 48000, 0), 10000);
    assert_eq!(heard_frames(5, rate, 4800, 48000, 0), 4800);
    assert_eq!(heard_frames(5, rate, 4800, 48000, 480), 4320);
    assert_eq!(heard_frames(5, rate, 4800, 48000, -480), 5280);
    assert_eq!(heard_frames(5, rate, 400, 48000, 480), 0);
    // A third of a sample is a whole one.
    assert_eq!(
        heard_frames(
            1,
            Rate {
                num: 30000,
                den: 1001
            },
            48000,
            48000,
            0
        ),
        1602
    );
}

#[test]
fn a_sequence_with_a_wav_beside_it_has_its_sound_cut_at_the_last_frame() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_sequence(dir.path(), &[1, 2, 3, 4, 5]);
    write_wav(&dir.path().join("A001_C002.wav"), 48000, &ramp(48000), None);
    let raw = probe(&first, None).unwrap();
    let audio = raw.facts.audio.as_ref().unwrap();
    assert_eq!((audio.rate, audio.channels), (48000, 1));
    assert_eq!(audio.codec, "pcm_s16le");
    assert_eq!(
        audio.streams.as_ref().map(|streams| streams[0].index),
        Some(0)
    );
    assert_eq!(
        raw.sound,
        Some(RawSound {
            rate: 48000,
            channels: 1,
            frames: 10000
        })
    );
    assert_eq!(
        raw.metadata.get("sound_file").map(String::as_str),
        Some("A001_C002.wav")
    );
    assert_eq!(raw.metadata.get("sound_offset_samples"), None);
    // The picture is as it was: the media is the length of its frames.
    assert_eq!(
        raw.facts.duration,
        Time {
            ticks: 5,
            scale: 24
        }
    );
    let clip = CinemaDng.open(&first).unwrap();
    let read = clip.audio(0, 4, None).unwrap();
    assert_eq!((read.start, read.rate, read.channels), (0, 48000, 1));
    assert_eq!(read.samples.len(), 4);
    for (at, sample) in read.samples.iter().enumerate() {
        let expected = float_of(i64::try_from(at).unwrap());
        assert!((sample - expected).abs() <= PCM, "{at}: {sample}");
    }
    // Read again from further on, and back: the WAV is sought.
    let later = clip.audio(9000, 2, None).unwrap();
    assert!((later.samples[1] - float_of(9001)).abs() <= PCM);
    let back = clip.audio(100, 1, None).unwrap();
    assert!((back.samples[0] - float_of(100)).abs() <= PCM);
    // Its end: fewer than asked for, and nothing beyond it.
    assert_eq!(clip.audio(9998, 10, None).unwrap().samples.len(), 2);
    assert_eq!(
        clip.audio(10001, 1, None).unwrap_err().reason(),
        "out_of_range"
    );
}

#[test]
fn a_wav_shorter_than_the_frames_stops_and_one_begun_before_them_is_heard_from_the_first_frame() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_sequence(dir.path(), &[1, 2, 3, 4, 5]);
    // 4800 samples, begun 480 samples (10 ms) before the first frame by the same clock.
    write_wav(
        &dir.path().join("A001_C002.wav"),
        48000,
        &ramp(4800),
        Some(AN_HOUR - 480),
    );
    let raw = probe(&first, None).unwrap();
    assert_eq!(raw.sound.map(|sound| sound.frames), Some(4320));
    assert_eq!(
        raw.metadata.get("sound_offset_samples").map(String::as_str),
        Some("480")
    );
    let clip = CinemaDng.open(&first).unwrap();
    let read = clip.audio(0, 2, None).unwrap();
    assert!((read.samples[0] - float_of(480)).abs() <= PCM);
    assert!((read.samples[1] - float_of(481)).abs() <= PCM);
    drop(clip);
    // A time reference of midnight is no clock of the camera's: the WAV starts with the frames.
    write_wav(
        &dir.path().join("A001_C002.wav"),
        48000,
        &ramp(4800),
        Some(0),
    );
    let raw = probe(&first, None).unwrap();
    assert_eq!(raw.sound.map(|sound| sound.frames), Some(4800));
    assert_eq!(raw.metadata.get("sound_offset_samples"), None);
}

#[test]
fn a_wav_begun_after_the_first_frame_is_silence_until_it_starts() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_sequence(dir.path(), &[1, 2, 3, 4, 5]);
    write_wav(
        &dir.path().join("A001_C002.wav"),
        48000,
        &ramp(48000),
        Some(AN_HOUR + 100),
    );
    let clip = CinemaDng.open(&first).unwrap();
    assert_eq!(clip.facts().sound.map(|sound| sound.frames), Some(10000));
    let read = clip.audio(98, 4, None).unwrap();
    assert_eq!(read.samples[..2], [0.0, 0.0]);
    assert!((read.samples[2] - float_of(0)).abs() <= PCM);
    assert!((read.samples[3] - float_of(1)).abs() <= PCM);
}

#[test]
fn every_reader_of_sound_hears_the_wav_as_the_one_stream_of_the_media() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_sequence(dir.path(), &[1, 2, 3, 4, 5]);
    write_wav(&dir.path().join("A001_C002.wav"), 48000, &ramp(48000), None);
    let sounds = crate::sounds(&first).unwrap();
    assert_eq!(sounds.best, Some(0));
    assert_eq!(
        sounds
            .streams
            .iter()
            .map(|stream| (stream.index, stream.channels, stream.rate))
            .collect::<Vec<_>>(),
        [(0, 1, 48000)]
    );
    assert_eq!(
        crate::sound_start(&first).unwrap(),
        Time { ticks: 0, scale: 1 }
    );
    let mut decoder = crate::AudioDecoder::open(&first, None).unwrap();
    let mut heard = Vec::new();
    while let Some(run) = decoder.next().unwrap() {
        heard.extend(run.data);
    }
    assert_eq!(heard.len(), 10000);
    assert!((heard[1234] - float_of(1234)).abs() <= PCM);
    // At twice the rate and in stereo, as the timeline mixes it: twice as long, each side at
    // -3 dB.
    let format = crate::AudioFormat {
        rate: 96000,
        channels: 2,
    };
    let mut decoder = crate::AudioDecoder::open(&first, Some(format)).unwrap();
    let mut length = 0;
    while let Some(run) = decoder.next().unwrap() {
        length += run.data.len() / 2;
    }
    assert_eq!(length, 20000);
}

#[test]
fn the_sound_alone_is_found_without_a_frame_decoded_as_the_whole_probe_finds_it() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_sequence(dir.path(), &[1, 2, 3, 4, 5]);
    write_wav(
        &dir.path().join("A001_C002.wav"),
        48000,
        &ramp(48000),
        Some(AN_HOUR - 480),
    );
    let whole = probe(&first, None).unwrap();
    let alone = CinemaDng.probe_sound(&first).unwrap();
    assert_eq!(alone.sound, whole.sound);
    assert_eq!(alone.facts.audio, whole.facts.audio);
    assert_eq!(alone.facts.duration, whole.facts.duration);
    assert_eq!(alone.frames, whole.frames);
    let clip = CinemaDng.open_sound(&first).unwrap();
    let read = clip.audio(10, 1, None).unwrap();
    assert!((read.samples[0] - float_of(490)).abs() <= PCM);
    // It gives no frame.
    let settings = RawSettings::default();
    let request = RawRequest {
        frame: 0,
        tier: Tier::Full,
        pixels: RawPixels::RgbaF16,
        settings: &settings,
        target: None,
        cancel: None,
        best: false,
    };
    assert_eq!(clip.frame(&request).unwrap_err().reason(), "unsupported");
    // Without a WAV, it has no sound.
    let silent = tempfile::tempdir().unwrap();
    let first = write_sequence(silent.path(), &[1, 2, 3]);
    assert_eq!(CinemaDng.probe_sound(&first).unwrap().sound, None);
}

#[test]
fn the_wav_is_no_part_of_the_identity_of_its_sequence() {
    let dir = tempfile::tempdir().unwrap();
    write_sequence(dir.path(), &[1, 2, 3]);
    let before = Sequence::of_path(dir.path())
        .unwrap()
        .unwrap()
        .identity()
        .unwrap();
    write_wav(&dir.path().join("A001_C002.wav"), 48000, &ramp(480), None);
    let after = Sequence::of_path(dir.path())
        .unwrap()
        .unwrap()
        .identity()
        .unwrap();
    assert_eq!(before, after);
}

#[test]
fn the_gaps_of_a_sequence_are_counted_and_told_by_their_first_runs() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_sequence(dir.path(), &[1, 2, 5, 6, 7, 9, 10]);
    let sequence = Sequence::of_path(&first).unwrap().unwrap();
    assert_eq!(sequence.gaps(), [(3, 4), (8, 8)]);
    assert_eq!(told_gaps(&sequence.gaps()), "3-4, 8");
    let raw = probe(&first, None).unwrap();
    assert_eq!(
        raw.metadata.get("missing_count").map(String::as_str),
        Some("3")
    );
    assert_eq!(
        raw.metadata.get("missing_frames").map(String::as_str),
        Some("3-4, 8")
    );
    // Only the first few runs are told.
    let many: Vec<(u64, u64)> = (0..7).map(|run| (run * 10, run * 10 + 1)).collect();
    assert_eq!(
        told_gaps(&many),
        "0-1, 10-11, 20-21, 30-31, 40-41, \u{2026}"
    );
    let whole = tempfile::tempdir().unwrap();
    let first = write_sequence(whole.path(), &[1, 2, 3]);
    let sequence = Sequence::of_path(&first).unwrap().unwrap();
    assert_eq!(sequence.gaps(), [] as [(u64, u64); 0]);
    assert_eq!(
        probe(&first, None).unwrap().metadata.get("missing_count"),
        None
    );
}
