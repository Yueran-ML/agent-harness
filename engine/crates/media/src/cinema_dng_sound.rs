//! The sound of a clip of `CinemaDNG`: the WAV that the camera writes beside its frames, heard as
//! the sound of the media, as `DaVinci Resolve` shows one clip of picture and sound.
//!
//! # Which WAV
//!
//! In the folder of the frames, the WAV whose name, without its extension, is the prefix of the
//! frames, without the separator that ends it (frames `A001_C002_0101XY_000123.dng`, sound
//! `A001_C002_0101XY.wav`); else the only WAV there; else none ([`wav_of`]). Extensions and the
//! name are compared whatever their case. A file whose name begins with `._` is no WAV of them:
//! it is the `AppleDouble` file that macOS writes beside a WAV on a volume that keeps no
//! extended attributes ([`crate::is_apple_double`]). A WAV that is there and cannot be read as
//! sound leaves the clip without sound: its picture is not refused for it.
//!
//! # Where it starts
//!
//! With the first frame, unless the WAV says when its first sample was taken (the time reference
//! of a Broadcast Wave file) and the frames say the timecode of the first of them, and the two lie
//! within a second of each other ([`lead_of`]). A camera that writes both starts them at one press
//! of its button from one clock, so that they differ by what the camera itself puts between its
//! first sample and its first frame, a few hundredths of a second, which the two clocks tell to
//! the sample; a difference of more than a second is not of one camera's clock (a time reference
//! of nought, written by a program that knows no time, or a recorder's of another clock), and the
//! WAV then starts with the first frame, as it was recorded with it. Sound of other clocks is laid
//! against pictures by the sync of the editing, not here.
//!
//! # How it is heard
//!
//! The source of `CinemaDNG` gives it as the sound of its clip ([`crate::raw::RawClip::audio`]),
//! read from the WAV by libav with its own channels and at its own rate: whoever hears media of
//! camera raw (`crate::raw_audio`: the playback, an export, the waveforms, the sync of sound)
//! hears it so, and changes its rate and its channels there as it does for every clip of camera
//! raw. Its sample `s` is the sample `s + lead` of the WAV: silence where the WAV has none (before
//! it starts), and it ends with the WAV or with the last frame, whichever is first. Whoever opens
//! the media for its sound alone ([`crate::raw::RawSource::open_sound`]) has it found from the
//! tags of the first frame, and no frame decoded.
//!
//! The WAV is not part of the identity of the media ([`super::Sequence::identity`]): media that
//! was taken in before it was heard is the same media, relinked as it was, and a WAV that is put
//! beside its frames later is heard once the media is read again.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use columbina_model::{AudioFacts, AudioStream, Rate, Time, Timecode};

use super::Sequence;
use crate::raw::{Cancel, RawAudio, RawSound};
use crate::{AudioDecoder, MediaError, Samples};

/// The extension of the sound, in lowercase.
pub const EXTENSION: &str = "wav";

/// How far, in seconds, the clock of the WAV may lie from the timecode of the first frame for it
/// to be placed by the two: within one camera's clock.
pub const MOST_LEAD_SECONDS: i64 = 1;

/// How many samples before the end of what was read last are kept, so that the next read, which
/// the filter that changes the rate starts a few samples back, starts among them.
const BEHIND: i64 = 1024;

/// How the sound was placed against the frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    /// Its first sample is with the first frame.
    FirstFrame,
    /// By the time reference of the WAV and the timecode of the first frame.
    Clock,
}

/// The WAV beside a sequence, as its sound is heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beside {
    /// The WAV.
    pub path: PathBuf,
    /// The index of its stream of sound, as libav numbers it.
    pub stream: usize,
    /// What the media's facts say of its sound: the WAV's, as one stream numbered 0.
    pub audio: AudioFacts,
    /// The sample of the WAV that is heard with the first frame; below 0 where the WAV starts
    /// after it.
    pub lead: i64,
    /// How it was placed.
    pub placed: Placed,
    /// How many samples of each channel the sound of the media has: those of the WAV from the
    /// first frame on, to the end of the last frame at most.
    pub frames: i64,
}

impl Beside {
    /// What the source says of the sound of its clip.
    #[must_use]
    pub fn sound(&self) -> RawSound {
        RawSound {
            rate: self.audio.rate,
            channels: self.audio.channels,
            frames: self.frames,
        }
    }
}

/// Whether a name is that of a WAV, by its extension.
fn is_wav(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

/// The name of a file without its extension.
fn stem_of(name: &str) -> Option<&str> {
    Path::new(name)
        .file_stem()
        .and_then(std::ffi::OsStr::to_str)
}

/// Which of the names of WAVs (`names`) is the sound of frames of the prefix `prefix`: the one
/// whose stem is the prefix, with or without the separator that ends it, whatever the case; else
/// the only one; else none.
#[must_use]
pub fn chosen<'a>(prefix: &str, names: &'a [String]) -> Option<&'a str> {
    let trimmed = prefix.trim_end_matches(['_', '-', '.', ' ']);
    let by_name = names.iter().find(|name| {
        stem_of(name).is_some_and(|stem| {
            !stem.is_empty()
                && (stem.eq_ignore_ascii_case(prefix) || stem.eq_ignore_ascii_case(trimmed))
        })
    });
    if let Some(name) = by_name {
        return Some(name.as_str());
    }
    if let [only] = names {
        return Some(only.as_str());
    }
    None
}

/// The WAV beside the frames of a sequence ([`chosen`] among the WAVs of its folder, its
/// `AppleDouble` files left out); none where there is none, or the folder cannot be listed.
/// This blocks.
#[must_use]
pub fn wav_of(sequence: &Sequence) -> Option<PathBuf> {
    let listed = if sequence.folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        sequence.folder.as_path()
    };
    let mut names: Vec<String> = std::fs::read_dir(listed)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| is_wav(name) && !crate::is_apple_double(name))
        .collect();
    names.sort();
    chosen(&sequence.prefix, &names).map(|name| sequence.folder.join(name))
}

/// `numerator / denominator`, which is above 0, to the nearest whole number, a half upwards.
fn rounded(numerator: i128, denominator: i128) -> i128 {
    (2 * numerator + denominator).div_euclid(2 * denominator)
}

/// Which sample of a WAV of `sound_rate` samples a second is heard with the first frame of a
/// sequence at `rate` whose first frame has the timecode `timecode`, where the WAV was begun
/// `reference` after midnight, and how that was decided (see the module's doc): by the two
/// clocks where both are said and lie within [`MOST_LEAD_SECONDS`] of each other (even where
/// they agree to the sample, and the lead is 0); else the first sample.
#[must_use]
pub fn lead_of(
    timecode: Option<Timecode>,
    rate: Rate,
    reference: Option<Time>,
    sound_rate: u32,
) -> (i64, Placed) {
    let (Some(timecode), Some(reference)) = (timecode, reference) else {
        return (0, Placed::FirstFrame);
    };
    if rate.num == 0 || sound_rate == 0 || reference.scale != sound_rate {
        return (0, Placed::FirstFrame);
    }
    // The first frame is `frame · den / num` seconds after midnight: in samples of the WAV.
    let picture = rounded(
        i128::from(timecode.frame) * i128::from(rate.den) * i128::from(sound_rate),
        i128::from(rate.num),
    );
    let lead = picture - i128::from(reference.ticks);
    if lead.abs() > i128::from(MOST_LEAD_SECONDS) * i128::from(sound_rate) {
        return (0, Placed::FirstFrame);
    }
    (i64::try_from(lead).unwrap_or_default(), Placed::Clock)
}

/// How many samples of each channel the sound of media of `frames` frames at `rate` has, of a WAV
/// of `samples` samples at `sound_rate` whose sample `lead` is heard with the first frame: those of
/// the WAV from there, cut at the end of the last frame (rounded up to a whole sample); none below
/// 0.
#[must_use]
pub fn heard_frames(frames: i64, rate: Rate, samples: i64, sound_rate: u32, lead: i64) -> i64 {
    if rate.num == 0 {
        return 0;
    }
    let picture =
        (u128::from(frames.max(0).unsigned_abs()) * u128::from(rate.den) * u128::from(sound_rate))
            .div_ceil(u128::from(rate.num));
    let picture = i128::try_from(picture).unwrap_or(i128::MAX);
    let after = i128::from(samples) - i128::from(lead);
    i64::try_from(picture.min(after).max(0)).unwrap_or(i64::MAX)
}

/// The samples of a duration of sound alone, at its rate, to the nearest.
fn samples_of(duration: Time, sound_rate: u32) -> i64 {
    if duration.scale == 0 {
        return 0;
    }
    let samples = rounded(
        i128::from(duration.ticks) * i128::from(sound_rate),
        i128::from(duration.scale),
    );
    i64::try_from(samples.max(0)).unwrap_or(i64::MAX)
}

/// The sound of a sequence of `frames` frames at `rate` whose first frame has the timecode
/// `timecode`: the WAV beside its frames ([`wav_of`]) as it is heard with them; none where there
/// is none, it cannot be read as sound, or nothing of it is heard with the frames. This blocks,
/// and reads only the head of the WAV.
#[must_use]
pub fn beside(
    sequence: &Sequence,
    frames: i64,
    rate: Rate,
    timecode: Option<Timecode>,
) -> Option<Beside> {
    let path = wav_of(sequence)?;
    let facts = crate::probe::probe(&path).ok()?;
    let said = facts.audio?;
    let stream = said
        .streams
        .as_ref()
        .and_then(|streams| streams.first())
        .and_then(|stream| usize::try_from(stream.index).ok())
        .unwrap_or(0);
    let (lead, placed) = lead_of(timecode, rate, facts.time_reference, said.rate);
    let samples = samples_of(facts.duration, said.rate);
    let heard = heard_frames(frames, rate, samples, said.rate, lead);
    if heard == 0 {
        return None;
    }
    let audio = AudioFacts {
        rate: said.rate,
        channels: said.channels,
        codec: said.codec,
        streams: Some(vec![AudioStream {
            index: 0,
            channels: said.channels,
            layout: said.layout.clone(),
        }]),
        layout: said.layout,
    };
    Some(Beside {
        path,
        stream,
        audio,
        lead,
        placed,
        frames: heard,
    })
}

/// The sound of an open clip: the WAV, read as it is asked for.
pub(super) struct Heard {
    beside: Beside,
    /// The WAV, open, once it was read.
    reader: Mutex<Option<Reader>>,
}

/// The WAV, open, and what was read of it last.
struct Reader {
    decoder: AudioDecoder,
    /// Samples of the WAV decoded, one after another, the first of them at `kept.start`.
    kept: Samples,
}

/// How many samples of `channels` channels `data` holds.
fn count_of(data: &[f32], channels: usize) -> i64 {
    i64::try_from(data.len() / channels.max(1)).unwrap_or(i64::MAX)
}

/// The place of a sample among the floats of `channels` channels.
fn at(samples: i64, channels: usize) -> usize {
    usize::try_from(samples).unwrap_or(0) * channels
}

impl Reader {
    /// The WAV at `path`, its stream `stream` opened with its own channels and at its own rate.
    fn open(path: &Path, stream: usize) -> Result<Reader, MediaError> {
        Ok(Reader {
            decoder: AudioDecoder::open_unmixed(path, stream, None)?,
            kept: Samples::default(),
        })
    }

    /// The samples of the WAV from `from` to `to` (from 0 on) into `into`, which holds as many
    /// of `channels` channels and is silent: where the WAV has none, it stays so.
    fn read(
        &mut self,
        from: i64,
        to: i64,
        channels: usize,
        into: &mut [f32],
    ) -> Result<(), MediaError> {
        let kept_end = self.kept.start + count_of(&self.kept.data, channels);
        if from < self.kept.start || from > kept_end {
            self.decoder.seek(from)?;
            self.kept = Samples {
                start: from,
                data: Vec::new(),
            };
        }
        let mut done = from;
        while done < to {
            let end = self.kept.start + count_of(&self.kept.data, channels);
            if done < end {
                let begin = done.max(self.kept.start);
                let until = to.min(end);
                if begin < until {
                    let source = at(begin - self.kept.start, channels)
                        ..at(until - self.kept.start, channels);
                    let target = at(begin - from, channels)..at(until - from, channels);
                    into[target].copy_from_slice(&self.kept.data[source]);
                }
                done = until;
                continue;
            }
            let Some(run) = self.decoder.next()? else {
                break;
            };
            if run.start == end {
                self.kept.data.extend_from_slice(&run.data);
            } else {
                self.kept = run;
            }
        }
        // What lies before the last few samples read is let go.
        let keep_from = (to - BEHIND).max(self.kept.start);
        let dropped = at(keep_from - self.kept.start, channels).min(self.kept.data.len());
        self.kept.data.drain(..dropped);
        self.kept.start += i64::try_from(dropped / channels.max(1)).unwrap_or(0);
        Ok(())
    }
}

impl Heard {
    /// The sound of a clip, of the WAV beside its frames.
    pub(super) fn new(beside: Beside) -> Heard {
        Heard {
            beside,
            reader: Mutex::new(None),
        }
    }

    /// `frames` samples of each channel from the sample `start` of the sound of the clip, fewer
    /// only at its end. This blocks.
    ///
    /// # Errors
    /// `start` is beyond the sound ([`MediaError::OutOfRange`]); it was cancelled; or the WAV
    /// cannot be opened, sought in or decoded.
    pub(super) fn read(
        &self,
        start: i64,
        frames: u32,
        cancel: Option<&Cancel>,
    ) -> Result<RawAudio, MediaError> {
        let length = self.beside.frames;
        if !(0..=length).contains(&start) {
            return Err(MediaError::OutOfRange {
                frame: start,
                last: Some(length - 1),
            });
        }
        if cancel.is_some_and(Cancel::is_cancelled) {
            return Err(MediaError::Cancelled);
        }
        let channels = usize::from(self.beside.audio.channels);
        let end = start.saturating_add(i64::from(frames)).min(length);
        let mut samples = vec![0.0_f32; at(end - start, channels)];
        // In samples of the WAV, what of them lies within it.
        let lead = self.beside.lead;
        let from = start.saturating_add(lead).max(0);
        let to = end.saturating_add(lead);
        if from < to {
            let mut reader = self.reader.lock().unwrap_or_else(PoisonError::into_inner);
            let mut open = if let Some(open) = reader.take() {
                open
            } else {
                Reader::open(&self.beside.path, self.beside.stream)?
            };
            let first = at(from - (start + lead), channels);
            // A reader that failed is let go: the next read opens the WAV again.
            open.read(from, to, channels, &mut samples[first..])?;
            *reader = Some(open);
        }
        Ok(RawAudio {
            start,
            rate: self.beside.audio.rate,
            channels: self.beside.audio.channels,
            samples,
        })
    }
}

#[cfg(test)]
#[path = "cinema_dng_sound_tests.rs"]
mod tests;
