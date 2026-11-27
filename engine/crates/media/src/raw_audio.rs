//! The sound of camera raw: the samples of a clip that a source of camera raw reads
//! ([`RawClip::audio`]), given as [`crate::AudioDecoder`] gives the sound of every other file,
//! so that whoever plays, exports, draws or measures the sound of media does not know which it
//! has.
//!
//! A clip of camera raw has one stream of sound, numbered 0, which starts with its first
//! picture: its sample `s` is at `s / rate` seconds, and its frame `n` at `n / rate of frames`,
//! both from 0. What its source gives is floats from -1 to 1, a value of each channel after
//! another. They are given at the rate and with the channels that are asked for:
//!
//! - at another rate, through a windowed sinc (a Blackman window over 16 samples of the clip on
//!   each side), cut a little below half the lower of the two rates, whose output grid is that
//!   of the samples given from 0, wherever it is sought;
//! - with other channels: a mono sound made stereo (or 2.1) is on the left and the right at
//!   -3 dB each, and on the centre (the third channel) of a layout of four channels or more; a
//!   mono sound made of a stereo one is the left and the right at -3 dB each; any other is the
//!   channels that both have, each on its own, and silence on the rest.
//!
//! A source that reads no sound (a plugin that does not answer `audio`) is found out as the
//! sound is opened, and the error says why: nothing is opened that could only give silence.
//!
//! Why the sound of a file of camera raw could not be read when it was last read, by whoever
//! read it, is kept ([`unheard`]) until it is read again, so that a client is told why it is
//! silent: as the picture of such a file is told of by the engine.

use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::probe::{SoundStream, Sounds};
use crate::raw::{self, RawClip, RawFacts, RawSound, RawSource, Route};
use crate::{AudioFormat, MediaError, Samples};

/// How many samples, at the rate given, a run holds.
const RUN: i64 = 4096;

/// How many samples of the clip on each side of a place the filter that changes the rate reads.
const REACH: i64 = 16;

/// How far below half the lower of the two rates the filter that changes the rate cuts.
const CUTOFF: f64 = 0.95;

/// The weight of each side of a mono sound made stereo, and of the left and the right in a mono
/// sound made of them: -3 dB.
const HALF_POWER: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The centre among the channels of a layout of four channels or more (4.0, 5.0, 5.1, 6.1, 7.1).
const CENTRE: usize = 2;

/// Why the sound of a file of camera raw could not be read when it was last read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unheard {
    /// The file, as it was given.
    pub path: PathBuf,
    /// What went wrong, for a program to read: `plugin` (its plugin failed: it could not be
    /// started, it ended, it did not answer in time), `unsupported` (its source reads no
    /// sound), or another reason of [`MediaError::reason`].
    pub reason: &'static str,
    /// The id of the plugin, where its plugin failed.
    pub plugin: Option<String>,
    /// What happened, in words.
    pub message: String,
}

/// Why the sound of each file could not be read, as it was last read.
fn noted() -> MutexGuard<'static, Vec<Unheard>> {
    static NOTED: OnceLock<Mutex<Vec<Unheard>>> = OnceLock::new();
    NOTED
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Why the sound of each file of camera raw could not be read when it was last read, by the
/// playback, an export, a waveform or an analysis; nothing of a file whose sound was then read.
#[must_use]
pub fn unheard() -> Vec<Unheard> {
    noted().clone()
}

/// Note whether the sound of a file was read, or why not; of a file that has no sound, nothing.
fn note(path: &Path, result: Result<(), &MediaError>) {
    let mut noted = noted();
    noted.retain(|old| old.path != path);
    if let Err(error) = result.or_else(|error| match error {
        MediaError::NoStreams => Ok(()),
        _ => Err(error),
    }) {
        let plugin = match error {
            MediaError::Plugin { plugin, .. } => Some(plugin.clone()),
            _ => None,
        };
        noted.push(Unheard {
            path: path.to_owned(),
            reason: error.reason(),
            plugin,
            message: error.to_string(),
        });
    }
}

/// The source of camera raw that reads the file at `path`, where one that can be used claims
/// it; none of a file of libav, and of one whose plugin cannot be used (which
/// the opening of a file by [`crate::probe()`] refuses by the name of that plugin).
pub(crate) fn source_of(path: &Path) -> Option<Arc<dyn RawSource>> {
    match raw::shared().route(path) {
        Route::Raw(source) => Some(source),
        Route::Libav | Route::Needs(..) => None,
    }
}

/// The streams of sound of a clip of camera raw, as [`crate::sounds`] lists those of a file of
/// libav: its one stream, numbered 0, where it has sound; none where it has not.
pub(crate) fn sounds_of(facts: &RawFacts) -> Sounds {
    let Some(sound) = facts.sound else {
        return Sounds::default();
    };
    let codec = facts
        .facts
        .audio
        .as_ref()
        .map_or_else(|| "pcm".to_owned(), |audio| audio.codec.clone());
    // The layout that the facts say (the WAV's, of `CinemaDNG`; none, of a plugin's sound).
    let layout = facts
        .facts
        .audio
        .as_ref()
        .and_then(|audio| audio.layout.clone());
    Sounds {
        best: Some(0),
        streams: vec![SoundStream {
            index: 0,
            channels: sound.channels,
            layout,
            rate: sound.rate,
            codec,
        }],
    }
}

/// The weights by which the channels `given` are made of the channels `of` of a clip: a row of
/// `of` weights for each channel given; none where they are the same channels.
fn weights(of: u16, given: u16) -> Option<Vec<f32>> {
    let (of, given) = (usize::from(of), usize::from(given));
    if of == given {
        return None;
    }
    let mut weights = vec![0.0_f32; of * given];
    match (of, given) {
        // Of mono, the left and the right; or, to mono, the left and the right of stereo.
        (1, 2 | 3) | (2, 1) => {
            weights[0] = HALF_POWER;
            weights[1] = HALF_POWER;
        }
        (1, _) => weights[CENTRE] = 1.0,
        _ => {
            for channel in 0..of.min(given) {
                weights[channel * of + channel] = 1.0;
            }
        }
    }
    Some(weights)
}

/// The weight of a sample of the clip `distance` samples from the place of a sample given, of
/// a filter that cuts at `cutoff` cycles a sample of the clip.
#[allow(
    clippy::cast_precision_loss,
    reason = "the reach of the filter is a few samples"
)]
fn tap(distance: f64, cutoff: f64) -> f64 {
    let reach = REACH as f64;
    if distance.abs() >= reach {
        return 0.0;
    }
    let x = 2.0 * cutoff * distance;
    let sinc = if x.abs() < f64::EPSILON {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    };
    let phase = PI * distance / reach;
    let window = 0.42 + 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos();
    2.0 * cutoff * sinc * window
}

/// The sound of a clip of camera raw, as an [`crate::AudioDecoder`] gives it.
pub(crate) struct RawDecoder {
    clip: Box<dyn RawClip>,
    /// The file, of a decoder that opened it: what is noted of it as it is read.
    path: Option<PathBuf>,
    sound: RawSound,
    format: AudioFormat,
    /// How the channels given are made of the clip's; none where they are the clip's.
    weights: Option<Vec<f32>>,
    /// The sample, at the rate given, that the next run starts at.
    next: i64,
    /// How many samples, at the rate given, the sound lasts.
    length: i64,
}

impl RawDecoder {
    /// The sound of the file at `path`, opened by `source`, as [`RawDecoder::open`] gives that
    /// of a clip; whether it could be, and why not, is noted of the file ([`unheard`]).
    ///
    /// # Errors
    /// The file cannot be opened by its source, or as [`RawDecoder::open`].
    pub(crate) fn of_file(
        source: &dyn RawSource,
        path: &Path,
        format: Option<AudioFormat>,
        unmixed: bool,
    ) -> Result<RawDecoder, MediaError> {
        let opened = source
            .open_sound(path)
            .and_then(|clip| RawDecoder::open(clip, format, unmixed));
        // A file that opens is not yet one whose sound is heard: what its samples did last stays
        // noted until samples are read (a plugin may open a file and die as its sound is read,
        // and be opened again for the next block while playing).
        if let Err(error) = &opened {
            note(path, Err(error));
        }
        let mut decoder = opened?;
        decoder.path = Some(path.to_owned());
        Ok(decoder)
    }

    /// The sound of a clip that is open, to be given in `format`, or as the clip has it where
    /// none is given; `unmixed`, with the channels of the clip whatever `format` says, only its
    /// rate converted.
    ///
    /// # Errors
    /// The clip has no sound ([`MediaError::NoStreams`]); its source reads none
    /// ([`MediaError::Unsupported`], saying so); its source failed; or `format` is of no rate
    /// or no channels.
    pub(crate) fn open(
        clip: Box<dyn RawClip>,
        format: Option<AudioFormat>,
        unmixed: bool,
    ) -> Result<RawDecoder, MediaError> {
        let sound = clip.facts().sound.ok_or(MediaError::NoStreams)?;
        // Asked for nothing, so that a source that reads no sound says so now, and not as the
        // sound plays.
        clip.audio(0, 0, None)?;
        let source = AudioFormat {
            rate: sound.rate,
            channels: sound.channels,
        };
        let mut format = format.unwrap_or(source);
        if unmixed {
            format.channels = source.channels;
        }
        if format.rate == 0 || format.channels == 0 || source.rate == 0 || source.channels == 0 {
            return Err(MediaError::Unsupported(
                "sound is given at a rate and with channels above 0".into(),
            ));
        }
        let length = (u128::from(sound.frames.unsigned_abs()) * u128::from(format.rate))
            .div_ceil(u128::from(source.rate));
        Ok(RawDecoder {
            weights: weights(source.channels, format.channels),
            clip,
            path: None,
            sound,
            format,
            next: 0,
            length: i64::try_from(length).unwrap_or(i64::MAX),
        })
    }

    /// The rate and channels that the samples are given in.
    pub(crate) fn format(&self) -> AudioFormat {
        self.format
    }

    /// The rate and channels of the clip's sound.
    pub(crate) fn source(&self) -> AudioFormat {
        AudioFormat {
            rate: self.sound.rate,
            channels: self.sound.channels,
        }
    }

    /// Go to sample `sample`, at the rate given: the next samples given start there, with
    /// silence before the first sample of the clip.
    pub(crate) fn seek(&mut self, sample: i64) {
        self.next = sample;
    }

    /// The next samples; none at the end of the sound.
    ///
    /// # Errors
    /// The source of the clip failed, or cannot read the samples.
    pub(crate) fn next(&mut self) -> Result<Option<Samples>, MediaError> {
        if self.next >= self.length {
            return Ok(None);
        }
        let start = self.next;
        let given = usize::from(self.format.channels);
        if start < 0 {
            let end = start.saturating_add(RUN).min(0);
            self.next = end;
            let frames = usize::try_from(end - start).unwrap_or(0);
            return Ok(Some(Samples {
                start,
                data: vec![0.0; frames * given],
            }));
        }
        let end = start.saturating_add(RUN).min(self.length);
        let frames = if self.format.rate == self.sound.rate {
            self.read(start, end)
        } else {
            self.resampled(start, end)
        };
        if let Some(path) = &self.path {
            note(path, frames.as_ref().map(|_| ()));
        }
        let frames = frames?;
        self.next = end;
        Ok(Some(Samples {
            start,
            data: self.mixed(frames),
        }))
    }

    /// The samples of the clip from `from` to `to`, in its channels: silence where it has none.
    fn read(&self, from: i64, to: i64) -> Result<Vec<f32>, MediaError> {
        let channels = usize::from(self.sound.channels);
        let frames = usize::try_from(to - from).unwrap_or(0);
        let mut samples = vec![0.0; frames * channels];
        let first = from.clamp(0, self.sound.frames);
        let last = to.clamp(0, self.sound.frames);
        if first < last {
            let count = u32::try_from(last - first)
                .map_err(|_| MediaError::Unsupported("too many samples at once".into()))?;
            let read = self.clip.audio(first, count, None)?;
            let at = usize::try_from(first - from).unwrap_or(0) * channels;
            let length = read.samples.len().min(samples.len() - at);
            samples[at..at + length].copy_from_slice(&read.samples[..length]);
        }
        Ok(samples)
    }

    /// The samples from `start` to `end` at the rate given, in the channels of the clip, each
    /// made of the samples of the clip about its place.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "samples are floats, and the places of samples are far within what a float holds"
    )]
    fn resampled(&self, start: i64, end: i64) -> Result<Vec<f32>, MediaError> {
        let (from, to) = (i128::from(self.sound.rate), i128::from(self.format.rate));
        // The sample of the clip at or before the place of sample `n` given, and how far past
        // it that place is, in samples of the clip.
        let place = |n: i64| {
            let over = i128::from(n) * from;
            let whole = i64::try_from(over.div_euclid(to)).unwrap_or(i64::MAX);
            (whole, over.rem_euclid(to) as f64 / to as f64)
        };
        let (first, _) = place(start);
        let (last, _) = place(end - 1);
        let begin = first - REACH + 1;
        let input = self.read(begin, last + REACH + 1)?;
        let channels = usize::from(self.sound.channels);
        // Half the lower rate, a little below, in cycles a sample of the clip.
        let cutoff = 0.5 * CUTOFF * (from.min(to) as f64 / from as f64);
        let frames = usize::try_from(end - start).unwrap_or(0);
        let mut samples = Vec::with_capacity(frames * channels);
        let mut sums = vec![0.0_f64; channels];
        for n in start..end {
            let (at, past) = place(n);
            sums.fill(0.0);
            for k in (at - REACH + 1)..=(at + REACH) {
                let weight = tap(past + (at - k) as f64, cutoff);
                let base = usize::try_from(k - begin).unwrap_or(0) * channels;
                for (channel, sum) in sums.iter_mut().enumerate() {
                    *sum += weight * f64::from(input[base + channel]);
                }
            }
            samples.extend(sums.iter().map(|&sum| sum as f32));
        }
        Ok(samples)
    }

    /// Samples in the channels of the clip made the channels given.
    fn mixed(&self, frames: Vec<f32>) -> Vec<f32> {
        let Some(weights) = &self.weights else {
            return frames;
        };
        let of = usize::from(self.sound.channels);
        let given = usize::from(self.format.channels);
        let mut out = Vec::with_capacity(frames.len() / of * given);
        for frame in frames.chunks_exact(of) {
            for row in weights.chunks_exact(of) {
                out.push(
                    frame
                        .iter()
                        .zip(row)
                        .map(|(sample, weight)| sample * weight)
                        .sum::<f32>(),
                );
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use columbina_model::{Facts, Time};

    use super::*;
    use crate::raw::{Cancel, RawAudio, RawFrame, RawPixels, RawRequest, RawSettings, Tier};

    /// The bounds of these tests, each a guess until it is first run: a constant made twice the
    /// rate, against itself.
    const CONSTANT: f32 = 2e-3;

    /// A clip whose sound is a ramp: its sample `at` of channel `channel` is `at / frames +
    /// channel`, at 48 kHz.
    struct Ramp {
        facts: RawFacts,
        channels: u16,
        frames: i64,
        /// What it gives of every sample, where it is a constant.
        constant: Option<f32>,
    }

    impl Ramp {
        fn new(channels: u16, frames: i64, constant: Option<f32>) -> Ramp {
            let facts = RawFacts {
                facts: Facts {
                    duration: Time {
                        ticks: frames,
                        scale: 48000,
                    },
                    video: None,
                    audio: None,
                    timecode: None,
                    reel: None,
                    time_reference: None,
                },
                source: "ramp".to_owned(),
                format: "ramp".to_owned(),
                frames: 1,
                sizes: vec![(Tier::Full, 8, 8)],
                pixels: vec![RawPixels::Rgba16],
                sound: Some(RawSound {
                    rate: 48000,
                    channels,
                    frames,
                }),
                metadata: BTreeMap::new(),
                settings: Vec::new(),
                camera: RawSettings::default(),
                sidecar: None,
                targets: Vec::new(),
            };
            Ramp {
                facts,
                channels,
                frames,
                constant,
            }
        }

        #[allow(clippy::cast_precision_loss, reason = "a few samples")]
        fn sample(&self, at: i64, channel: u16) -> f32 {
            self.constant
                .unwrap_or(at as f32 / self.frames as f32 + f32::from(channel))
        }
    }

    impl RawClip for Ramp {
        fn facts(&self) -> &RawFacts {
            &self.facts
        }

        fn frame(&self, _: &RawRequest<'_>) -> Result<RawFrame, MediaError> {
            Err(MediaError::NoVideo)
        }

        fn audio(
            &self,
            start: i64,
            frames: u32,
            _: Option<&Cancel>,
        ) -> Result<RawAudio, MediaError> {
            if start < 0 || start > self.frames {
                return Err(MediaError::OutOfRange {
                    frame: start,
                    last: Some(self.frames - 1),
                });
            }
            let end = (start + i64::from(frames)).min(self.frames);
            let samples = (start..end)
                .flat_map(|at| (0..self.channels).map(move |channel| (at, channel)))
                .map(|(at, channel)| self.sample(at, channel))
                .collect();
            Ok(RawAudio {
                start,
                rate: 48000,
                channels: self.channels,
                samples,
            })
        }
    }

    /// Every run that a decoder gives from where it is: where each starts, and all the floats.
    fn runs(decoder: &mut RawDecoder) -> (Vec<i64>, Vec<f32>) {
        let mut starts = Vec::new();
        let mut data = Vec::new();
        while let Some(run) = decoder.next().unwrap() {
            starts.push(run.start);
            data.extend(run.data);
        }
        (starts, data)
    }

    #[test]
    fn the_sound_of_a_clip_is_given_in_runs_from_where_it_is_sought_to_its_last_sample() {
        let ramp = Ramp::new(2, 10_000, None);
        let expected: Vec<u32> = (0..10_000)
            .flat_map(|at| [ramp.sample(at, 0), ramp.sample(at, 1)])
            .map(f32::to_bits)
            .collect();
        let mut decoder = RawDecoder::open(Box::new(ramp), None, false).unwrap();
        let (starts, data) = runs(&mut decoder);
        assert_eq!(starts, [0, 4096, 8192]);
        let bits: Vec<u32> = data.iter().copied().map(f32::to_bits).collect();
        assert_eq!(bits, expected);
        decoder.seek(9_990);
        let (starts, data) = runs(&mut decoder);
        assert_eq!((starts, data.len()), (vec![9_990], 20));
        // Made mono, the left and the right at -3 dB each.
        let ramp = Ramp::new(2, 100, None);
        let mean: Vec<f32> = (0..100)
            .map(|at| HALF_POWER * ramp.sample(at, 0) + HALF_POWER * ramp.sample(at, 1))
            .collect();
        let mono = AudioFormat {
            rate: 48000,
            channels: 1,
        };
        let mut decoder = RawDecoder::open(Box::new(ramp), Some(mono), false).unwrap();
        assert_eq!(runs(&mut decoder).1, mean);
        // Unmixed, the channels are the clip's whatever is asked.
        let ramp = Ramp::new(2, 100, None);
        let decoder = RawDecoder::open(Box::new(ramp), Some(mono), true).unwrap();
        assert_eq!(decoder.format().channels, 2);
    }

    #[test]
    fn a_constant_made_twice_the_rate_is_that_constant_and_lasts_as_long() {
        let ramp = Ramp::new(1, 4800, Some(0.25));
        let twice = AudioFormat {
            rate: 96000,
            channels: 1,
        };
        let mut decoder = RawDecoder::open(Box::new(ramp), Some(twice), false).unwrap();
        let (_, data) = runs(&mut decoder);
        assert_eq!(data.len(), 9600);
        // Away from its ends, where the filter reads past the clip.
        for (at, &sample) in data.iter().enumerate().skip(64).take(9600 - 128) {
            assert!((sample - 0.25).abs() <= CONSTANT, "{at}: {sample}");
        }
    }

    #[test]
    fn channels_are_made_of_those_of_a_clip_as_its_layout_has_them() {
        let half = HALF_POWER;
        assert_eq!(weights(2, 2), None);
        assert_eq!(weights(1, 2), Some(vec![half, half]));
        assert_eq!(weights(2, 1), Some(vec![half, half]));
        assert_eq!(
            weights(1, 6),
            Some(vec![0.0, 0.0, 1.0, 0.0, 0.0, 0.0]),
            "a mono sound is the centre of 5.1"
        );
        assert_eq!(
            weights(3, 2),
            Some(vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
            "the channels that both have, each on its own"
        );
    }

    #[test]
    fn the_filter_that_changes_the_rate_passes_what_is_on_a_sample_alone() {
        assert!((tap(0.0, 0.5) - 1.0).abs() < 1e-12);
        for distance in 1..16 {
            let distance = f64::from(distance);
            assert!(tap(distance, 0.5).abs() < 1e-12, "{distance}");
        }
        assert_eq!(tap(16.0, 0.4).to_bits(), 0.0_f64.to_bits());
    }
}
