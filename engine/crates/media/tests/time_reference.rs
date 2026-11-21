//! The time reference of a Broadcast Wave file, as `probe` reads it: how many samples after
//! midnight the first sample of a recorder's file was taken, from the `bext` chunk that
//! EBU Tech 3285 puts in a WAV file.
//!
//! The files are written here, byte by byte: a `RIFF` of `WAVE` with a `bext` chunk, a `fmt `
//! chunk of 16-bit PCM and a `data` chunk. No other program makes them.

use std::path::{Path, PathBuf};

use columbina_media::{origination, probe, Origination, Time};

/// What a `bext` chunk says of when its file was recorded.
struct Bext<'a> {
    /// The origination date, in 10 bytes.
    date: &'a str,
    /// The origination time, in 8 bytes.
    time: &'a str,
    /// The count of samples after midnight, in 64 bits.
    time_reference: u64,
    /// The version of the chunk: from 1 on it holds a UMID.
    version: u16,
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

/// `text` in `length` bytes, the rest of them 0.
fn field(text: &str, length: usize) -> Vec<u8> {
    let mut field = text.as_bytes().to_vec();
    assert!(
        field.len() <= length,
        "{text} is longer than {length} bytes"
    );
    field.resize(length, 0);
    field
}

/// The 602 bytes of a `bext` chunk without a coding history (EBU Tech 3285): the description
/// in 256 bytes, the originator and its reference in 32 each, the date in 10 and the time in
/// 8, the time reference with its low half first, the version, the UMID in 64, the five
/// values of loudness in 2 each, and 180 bytes kept back.
fn bext(said: &Bext) -> Vec<u8> {
    let mut bytes = field("A take of the tests", 256);
    bytes.extend(field("columbina", 32));
    bytes.extend(field("TEST0001", 32));
    bytes.extend(field(said.date, 10));
    bytes.extend(field(said.time, 8));
    bytes.extend_from_slice(&said.time_reference.to_le_bytes());
    bytes.extend_from_slice(&said.version.to_le_bytes());
    bytes.extend([0_u8; 64]);
    bytes.extend([0_u8; 10]);
    bytes.extend([0_u8; 180]);
    assert_eq!(bytes.len(), 602);
    bytes
}

/// A WAV file of `seconds` of 16-bit PCM at `rate` samples a second in `channels` channels, a
/// tone of 440 Hz, with the `bext` chunk that `said` gives before its `fmt ` chunk, written
/// into `directory` as `name`.
fn wav(
    directory: &Path,
    name: &str,
    said: Option<&Bext>,
    rate: u32,
    channels: u16,
    seconds: u32,
) -> PathBuf {
    let mut format = 1_u16.to_le_bytes().to_vec();
    format.extend_from_slice(&channels.to_le_bytes());
    format.extend_from_slice(&rate.to_le_bytes());
    let frame = channels * 2;
    format.extend_from_slice(&(rate * u32::from(frame)).to_le_bytes());
    format.extend_from_slice(&frame.to_le_bytes());
    format.extend_from_slice(&16_u16.to_le_bytes());
    let mut sound = Vec::new();
    for sample in 0..rate * seconds {
        let turn = std::f64::consts::TAU * 440.0 * f64::from(sample) / f64::from(rate);
        #[allow(clippy::cast_possible_truncation, reason = "a tone within 16 bits")]
        let level = (turn.sin() * 8000.0).round() as i16;
        for _ in 0..channels {
            sound.extend_from_slice(&level.to_le_bytes());
        }
    }
    let mut chunks = b"WAVE".to_vec();
    if let Some(said) = said {
        chunks.extend(chunk(*b"bext", &bext(said)));
    }
    chunks.extend(chunk(*b"fmt ", &format));
    chunks.extend(chunk(*b"data", &sound));
    let path = directory.join(name);
    std::fs::write(&path, chunk(*b"RIFF", &chunks)).unwrap();
    path
}

#[test]
fn a_broadcast_wave_file_says_how_long_after_midnight_its_first_sample_was_taken() {
    let directory = tempfile::tempdir().unwrap();
    // 10:20:30 and 12345 samples after midnight, at 48000 samples a second.
    let samples = (10 * 3600 + 20 * 60 + 30) * 48000 + 12345;
    let said = Bext {
        date: "2026-11-21",
        time: "10:20:30",
        time_reference: samples,
        version: 1,
    };
    let path = wav(directory.path(), "take.wav", Some(&said), 48000, 2, 2);
    let facts = probe(&path).unwrap();
    assert!(facts.video.is_none());
    let audio = facts.audio.as_ref().unwrap();
    assert_eq!((audio.rate, audio.channels), (48000, 2));
    assert_eq!(
        facts.duration,
        Time {
            ticks: 96000,
            scale: 48000
        }
    );
    assert_eq!(
        facts.time_reference,
        Some(Time {
            ticks: 1_787_052_345,
            scale: 48000
        })
    );
    // Sound alone has no frames to count a timecode in.
    assert_eq!(facts.timecode, None);
    // It is written with the facts, and read back.
    let written = serde_json::to_value(&facts).unwrap();
    assert_eq!(
        written["time_reference"],
        serde_json::json!({"ticks": 1_787_052_345_i64, "scale": 48000})
    );
    assert_eq!(
        serde_json::from_value::<columbina_media::Facts>(written).unwrap(),
        facts
    );
    assert_eq!(
        origination(&path).unwrap(),
        Origination {
            date: Some("2026-11-21".into()),
            time: Some("10:20:30".into()),
            time_reference: Some(1_787_052_345),
        }
    );
}

#[test]
fn the_time_reference_counts_samples_at_the_rate_of_the_file() {
    let directory = tempfile::tempdir().unwrap();
    // An hour after midnight at 44100 samples a second, in one channel, by the first version
    // of the chunk, which holds no UMID.
    let said = Bext {
        date: "2026:11:21",
        time: "01.00.00",
        time_reference: 3600 * 44100,
        version: 0,
    };
    let path = wav(directory.path(), "mono.wav", Some(&said), 44100, 1, 1);
    let facts = probe(&path).unwrap();
    assert_eq!(
        facts.time_reference,
        Some(Time {
            ticks: 158_760_000,
            scale: 44100
        })
    );
    // The day and the time are given as the file writes them.
    let made = origination(&path).unwrap();
    assert_eq!(
        (made.date.as_deref(), made.time.as_deref()),
        (Some("2026:11:21"), Some("01.00.00"))
    );
}

#[test]
fn midnight_is_a_time_and_a_day_of_samples_or_more_is_none() {
    let directory = tempfile::tempdir().unwrap();
    let at = |name: &str, time_reference: u64| {
        let said = Bext {
            date: "",
            time: "",
            time_reference,
            version: 1,
        };
        let path = wav(directory.path(), name, Some(&said), 48000, 2, 1);
        (
            probe(&path).unwrap().time_reference,
            origination(&path).unwrap(),
        )
    };
    // What a program that knows no time writes: nought, which is midnight.
    let (midnight, made) = at("midnight.wav", 0);
    assert_eq!(
        midnight,
        Some(Time {
            ticks: 0,
            scale: 48000
        })
    );
    assert_eq!(
        made,
        Origination {
            date: None,
            time: None,
            time_reference: Some(0),
        }
    );
    // The last sample of the day.
    let (last, _) = at("last.wav", 86400 * 48000 - 1);
    assert_eq!(last.map(|time| time.ticks), Some(4_147_199_999));
    // A day of samples, and a number that no clock counts to: no time of the day, though the
    // file says them.
    let (day, made) = at("day.wav", 86400 * 48000);
    assert_eq!(day, None);
    assert_eq!(made.time_reference, Some(4_147_200_000));
    let (most, made) = at("most.wav", u64::MAX);
    assert_eq!(most, None);
    assert_eq!(made.time_reference, Some(u64::MAX));
}

#[test]
fn a_wave_file_without_the_chunk_says_no_time_reference() {
    let directory = tempfile::tempdir().unwrap();
    let path = wav(directory.path(), "plain.wav", None, 48000, 2, 1);
    let facts = probe(&path).unwrap();
    assert!(facts.audio.is_some());
    assert_eq!(facts.time_reference, None);
    assert_eq!(origination(&path).unwrap(), Origination::default());
    // And so it is written as it was before the time reference was read: without it.
    let written = serde_json::to_value(&facts).unwrap();
    assert!(written.get("time_reference").is_none());
}
