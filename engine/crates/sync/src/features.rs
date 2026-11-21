//! What of the sound of a recording is laid against that of another: how sharply it rises, a
//! hundred times a second.
//!
//! # Why the rise, and not the level
//!
//! The microphone of a camera at the back of a room and a recorder on the table hear the same
//! event at other levels, through other responses, the one with the echo of the room and the
//! other without. Their levels differ, and so do the shapes of their waves; what they share is
//! when the sound rises: a word begins, hands clap, a door shuts. So a feature is the rise of
//! the energy from one hundredth of a second to the next, of its logarithm, so that a level
//! that is another by any factor gives the same feature; a fall counts as nothing, since the
//! tail of an echo is where the two differ most.
//!
//! # The two features
//!
//! - [`Feature::SpectralFlux`], the one that is used: the spectrum of each frame (a window of
//!   Hann of 32 ms at 8000 samples a second) is gathered into eight bands from 150 Hz to
//!   3800 Hz, spaced evenly in the logarithm of the frequency, and the feature is the sum over
//!   the bands of the rise of the logarithm of each. Each band is levelled by itself, so a
//!   microphone that loses the high frequencies, or one that booms, gives the feature of one
//!   that does not.
//! - [`Feature::EnergyFlux`]: the same of the energy of the whole frame, one band, without a
//!   transform. It costs less, and holds a lag less well where another sound is laid over the
//!   one sought (it is drawn to the louder of them). It is kept so that the two may be
//!   compared on real recordings: an [`Extractor`] is made with either.
//!
//! The logarithm of an energy is taken of the energy and a floor, a thousandth of what the band
//! holds on average in the whole recording: so silence, whose logarithm would be at the mercy
//! of its last bit, rises to nothing, and the floor follows the level of the recording.
//!
//! # Frames
//!
//! Frame `t` is of the samples from `t · hop` for the length of the window, where a hop is a
//! hundredth of a second: 80 samples at 8000 a second. So two recordings of the same rate that
//! are a whole number of hops apart have the same features, that many frames apart, but for
//! their floors; and a lag of `d` frames is one of `d · hop` samples.
//!
//! # What is kept
//!
//! [`Features`] is what the engine keeps of a media file from one run to the next: one number
//! for each hundredth of a second (1.4 MB for an hour, as [`Features::to_bytes`] writes them),
//! with what it was made from and how loud it was.

use serde::{Deserialize, Serialize};

use crate::fft::{Complex32, Fft};
use crate::SyncError;

/// How many features a second of sound has.
pub const FEATURE_RATE: u32 = 100;

/// The samples a second that the engine reads the sound of a recording at, mixed to one
/// channel, to make its features: what is laid against each other is below 4 kHz.
pub const ANALYSIS_RATE: u32 = 8000;

/// The fewest samples a second that features are made of.
pub const LOWEST_RATE: u32 = 1000;

/// The version of [`Features`] that this code makes: features of another are made anew.
pub const VERSION: u32 = 1;

/// The bands of [`Feature::SpectralFlux`].
const BANDS: usize = 8;

/// The lowest frequency of the bands, in Hz.
const LOWEST_HZ: f64 = 150.0;

/// The highest frequency of the bands, in Hz, where the rate of the sound reaches it.
const HIGHEST_HZ: f64 = 3800.0;

/// The floor of the energy of a band, as a part of what it holds on average.
const FLOOR: f64 = 1e-3;

/// What is added to a floor, so that the logarithm of a band that holds nothing is a number.
const LEAST: f64 = 1e-30;

/// The level below which a recording is taken as silent, in dB of the full scale.
const SILENT_DB: f32 = -70.0;

/// The level that is written for a recording of no sound at all, in dB of the full scale.
const NO_SOUND_DB: f32 = -200.0;

/// What starts the bytes of [`Features::to_bytes`].
const MAGIC: [u8; 4] = *b"CSYF";

/// The bytes before the values in [`Features::to_bytes`].
const HEAD: usize = 28;

/// Which feature is made of the sound (see the module's doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    /// The rise of the logarithm of the energy of each of eight bands, summed.
    #[default]
    SpectralFlux,
    /// The rise of the logarithm of the energy of the whole frame.
    EnergyFlux,
}

impl Feature {
    /// How many bands a frame is gathered into.
    fn bands(self) -> usize {
        match self {
            Feature::SpectralFlux => BANDS,
            Feature::EnergyFlux => 1,
        }
    }

    /// The byte that says it in [`Features::to_bytes`].
    fn byte(self) -> u8 {
        match self {
            Feature::SpectralFlux => 0,
            Feature::EnergyFlux => 1,
        }
    }

    /// The feature that a byte of [`Features::to_bytes`] says.
    fn of_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Feature::SpectralFlux),
            1 => Some(Feature::EnergyFlux),
            _ => None,
        }
    }
}

/// The features of the sound of a recording (see the module's doc).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Features {
    version: u32,
    feature: Feature,
    rate: u32,
    samples: u64,
    level_db: f32,
    values: Vec<f32>,
}

impl Features {
    /// Features given as they are, one for each hundredth of a second, of a sound of `rate`
    /// samples a second that is not silent: for what was kept, and for tests.
    #[must_use]
    pub fn of_values(rate: u32, values: Vec<f32>) -> Self {
        let samples = values.len() as u64 * u64::from(rate / FEATURE_RATE);
        Features {
            version: VERSION,
            feature: Feature::default(),
            rate,
            samples,
            level_db: 0.0,
            values,
        }
    }

    /// The version of the code that made them.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    /// Which feature they are.
    #[must_use]
    pub fn feature(&self) -> Feature {
        self.feature
    }

    /// The samples a second of the sound that they were made of.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// How many samples that sound had.
    #[must_use]
    pub fn samples(&self) -> u64 {
        self.samples
    }

    /// How many samples of that sound lie from one feature to the next.
    #[must_use]
    pub fn hop(&self) -> usize {
        (self.rate / FEATURE_RATE) as usize
    }

    /// The mean power of that sound, in dB of the full scale.
    #[must_use]
    pub fn level_db(&self) -> f32 {
        self.level_db
    }

    /// The features, one for each hundredth of a second.
    #[must_use]
    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// How many features there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether there are none: the sound was shorter than a frame.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Whether the recording is silent: it has no frame, its mean power is below −70 dB of the
    /// full scale, or nothing in it rises at all. Such a recording cannot be laid against
    /// another by its sound.
    #[must_use]
    pub fn silent(&self) -> bool {
        self.values.is_empty()
            || self.level_db < SILENT_DB
            || self.values.iter().all(|&value| value <= 0.0)
    }

    /// Whether these and `other` can be laid against each other: the same feature, made by the
    /// same code, of sound of the same rate.
    #[must_use]
    pub fn alike(&self, other: &Features) -> bool {
        self.version == other.version && self.feature == other.feature && self.rate == other.rate
    }

    /// The features as bytes, to be kept in a file: `CSYF`, then, each with its low byte
    /// first, the version, the feature (4 bytes), the rate, the samples (8 bytes) and the
    /// level, then each value, 4 bytes.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEAD + 4 * self.values.len());
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&self.version.to_le_bytes());
        bytes.extend_from_slice(&u32::from(self.feature.byte()).to_le_bytes());
        bytes.extend_from_slice(&self.rate.to_le_bytes());
        bytes.extend_from_slice(&self.samples.to_le_bytes());
        bytes.extend_from_slice(&self.level_db.to_le_bytes());
        for value in &self.values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    /// The features that [`Features::to_bytes`] wrote. None where the bytes are not those of
    /// this version: of another, cut short, or with a value that is not a number.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (head, values) = bytes.split_at_checked(HEAD)?;
        let word = |at: usize| -> Option<[u8; 4]> { head.get(at..at + 4)?.try_into().ok() };
        if word(0)? != MAGIC || u32::from_le_bytes(word(4)?) != VERSION {
            return None;
        }
        let feature = Feature::of_byte(u8::try_from(u32::from_le_bytes(word(8)?)).ok()?)?;
        let rate = u32::from_le_bytes(word(12)?);
        let samples = u64::from_le_bytes(head.get(16..24)?.try_into().ok()?);
        let level_db = f32::from_le_bytes(word(24)?);
        let (whole, rest) = values.as_chunks::<4>();
        if !rest.is_empty() || !level_db.is_finite() {
            return None;
        }
        let values: Vec<f32> = whole.iter().map(|word| f32::from_le_bytes(*word)).collect();
        if values.iter().any(|value| !value.is_finite()) {
            return None;
        }
        Some(Features {
            version: VERSION,
            feature,
            rate,
            samples,
            level_db,
            values,
        })
    }
}

/// Makes the features of a sound from its samples, given a part at a time in order, as a file
/// is read: it keeps the energies of the bands of each frame (32 bytes for a hundredth of a
/// second), never the samples.
pub struct Extractor {
    feature: Feature,
    rate: u32,
    hop: usize,
    /// The window of a frame: its length is that of a frame.
    window: Vec<f32>,
    /// The transform of a frame, for [`Feature::SpectralFlux`].
    fft: Option<Fft>,
    /// The first bin of each band, and the bin after the last.
    edges: Vec<usize>,
    /// The samples that no frame has been made of yet, from the start of the next frame.
    pending: Vec<f32>,
    frame: Vec<f32>,
    spectrum: Vec<Complex32>,
    /// The energy of each band of each frame, frame after frame.
    energies: Vec<f32>,
    samples: u64,
    power: f64,
}

impl std::fmt::Debug for Extractor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Extractor")
            .field("feature", &self.feature)
            .field("rate", &self.rate)
            .field("samples", &self.samples)
            .finish_non_exhaustive()
    }
}

impl Extractor {
    /// An extractor of `feature` from sound of one channel at `rate` samples a second.
    ///
    /// # Errors
    /// [`SyncError::Rate`] where the rate is below [`LOWEST_RATE`] or is not a whole number of
    /// hundreds, so that a hundredth of a second is not a whole number of samples (22050 is
    /// not; 8000, 16000, 44100 and 48000 are).
    pub fn new(rate: u32, feature: Feature) -> Result<Self, SyncError> {
        if rate < LOWEST_RATE || !rate.is_multiple_of(FEATURE_RATE) {
            return Err(SyncError::Rate(rate));
        }
        let hop = (rate / FEATURE_RATE) as usize;
        // 3.2 hops, or the power of two above that: 256 samples of 8000 a second.
        let size = (hop * 16 / 5).next_power_of_two();
        let window: Vec<f32> = (0..size)
            .map(|n| {
                let turn = std::f64::consts::TAU * n as f64 / size as f64;
                (0.5 - 0.5 * turn.cos()) as f32
            })
            .collect();
        let fft = (feature == Feature::SpectralFlux).then(|| Fft::new(size));
        let bins = size / 2 + 1;
        Ok(Extractor {
            feature,
            rate,
            hop,
            window,
            fft,
            edges: edges(rate, size),
            pending: Vec::with_capacity(2 * size),
            frame: vec![0.0; size],
            spectrum: vec![Complex32::default(); bins],
            energies: Vec::new(),
            samples: 0,
            power: 0.0,
        })
    }

    /// The next samples of the sound. A sample that is not a number is taken as 0.
    pub fn push(&mut self, samples: &[f32]) {
        self.samples += samples.len() as u64;
        self.power += samples
            .iter()
            .map(|&sample| f64::from(clean(sample)).powi(2))
            .sum::<f64>();
        self.pending.extend_from_slice(samples);
        let size = self.window.len();
        let mut start = 0;
        while self.pending.len() - start >= size {
            self.frame_at(start);
            start += self.hop;
        }
        self.pending.drain(..start);
    }

    /// The energies of the bands of the frame that starts at `start` of the pending samples.
    fn frame_at(&mut self, start: usize) {
        let samples = &self.pending[start..start + self.window.len()];
        if let Some(fft) = &mut self.fft {
            for ((weighted, &sample), &weight) in
                self.frame.iter_mut().zip(samples).zip(&self.window)
            {
                *weighted = clean(sample) * weight;
            }
            fft.forward(&mut self.frame, &mut self.spectrum);
            for band in self.edges.windows(2) {
                let energy: f32 = self.spectrum[band[0]..band[1]]
                    .iter()
                    .map(Complex32::norm_sqr)
                    .sum();
                self.energies.push(energy);
            }
        } else {
            let energy: f32 = samples.iter().map(|&sample| clean(sample).powi(2)).sum();
            self.energies.push(energy);
        }
    }

    /// The features of the sound that was given. What is left of it after its last whole frame
    /// makes no feature.
    #[must_use]
    pub fn finish(self) -> Features {
        let bands = self.feature.bands();
        let frames = self.energies.len() / bands;
        let mut floors = vec![0.0_f64; bands];
        for frame in self.energies.chunks_exact(bands) {
            for (floor, &energy) in floors.iter_mut().zip(frame) {
                *floor += f64::from(energy);
            }
        }
        for floor in &mut floors {
            *floor = *floor / frames.max(1) as f64 * FLOOR + LEAST;
        }
        let mut values = Vec::with_capacity(frames);
        let mut logs = vec![0.0_f64; bands];
        for (at, frame) in self.energies.chunks_exact(bands).enumerate() {
            let mut rise = 0.0_f64;
            for ((before, &energy), &floor) in logs.iter_mut().zip(frame).zip(&floors) {
                let log = (f64::from(energy) + floor).ln();
                if at > 0 {
                    rise += (log - *before).max(0.0);
                }
                *before = log;
            }
            values.push(rise as f32);
        }
        let level_db = if self.samples == 0 || self.power <= 0.0 {
            NO_SOUND_DB
        } else {
            let level = 10.0 * (self.power / self.samples as f64).log10();
            (level as f32).max(NO_SOUND_DB)
        };
        Features {
            version: VERSION,
            feature: self.feature,
            rate: self.rate,
            samples: self.samples,
            level_db,
            values,
        }
    }
}

/// A sample, or 0 where it is not a number.
fn clean(sample: f32) -> f32 {
    if sample.is_finite() {
        sample
    } else {
        0.0
    }
}

/// The first bin of each of the bands of a transform of `size` samples of sound at `rate`, and
/// the bin after the last: spaced evenly in the logarithm of the frequency, each of one bin at
/// least, none beyond half the rate.
fn edges(rate: u32, size: usize) -> Vec<usize> {
    let highest = HIGHEST_HZ.min(0.475 * f64::from(rate));
    let most = size / 2;
    let mut edges = Vec::with_capacity(BANDS + 1);
    for band in 0..=BANDS {
        let frequency = LOWEST_HZ * (highest / LOWEST_HZ).powf(band as f64 / BANDS as f64);
        let bin = (frequency * size as f64 / f64::from(rate)).round() as usize;
        let after = edges.last().map_or(1, |&last: &usize| last + 1);
        edges.push(bin.max(after).min(most));
    }
    edges
}

/// The features of a whole sound of one channel at `rate` samples a second.
///
/// # Errors
/// As [`Extractor::new`].
pub fn features(samples: &[f32], rate: u32, feature: Feature) -> Result<Features, SyncError> {
    let mut extractor = Extractor::new(rate, feature)?;
    extractor.push(samples);
    Ok(extractor.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bands_of_8000_samples_a_second_run_from_150_hz_to_3800_hz() {
        // Bin k of 256 is k · 31.25 Hz.
        assert_eq!(edges(8000, 256), [5, 7, 11, 16, 24, 36, 54, 81, 122]);
    }

    #[test]
    fn the_bands_of_any_rate_are_each_of_a_bin_and_within_half_the_rate() {
        for rate in [1000, 4000, 8000, 16000, 44100, 48000, 96000] {
            let extractor = Extractor::new(rate, Feature::SpectralFlux).unwrap();
            let size = extractor.window.len();
            assert!(
                extractor.edges.iter().all(|&edge| edge <= size / 2),
                "{rate}"
            );
            assert_eq!(extractor.edges.len(), BANDS + 1);
            assert!(
                extractor.edges.windows(2).all(|band| band[0] <= band[1]),
                "{rate}"
            );
        }
    }

    #[test]
    fn a_rate_that_a_hundredth_of_a_second_does_not_divide_is_refused() {
        for rate in [0, 999, 22050, 11025, 8001] {
            assert_eq!(
                Extractor::new(rate, Feature::SpectralFlux).err(),
                Some(SyncError::Rate(rate))
            );
        }
        assert!(Extractor::new(44100, Feature::EnergyFlux).is_ok());
    }

    #[test]
    fn a_frame_is_made_for_each_hundredth_of_a_second_that_a_whole_window_fits() {
        // 256 samples make the first frame, and each 80 more another.
        for (samples, frames) in [(0, 0), (255, 0), (256, 1), (335, 1), (336, 2), (8000, 97)] {
            let sound = vec![0.25; samples];
            for feature in [Feature::SpectralFlux, Feature::EnergyFlux] {
                let made = features(&sound, 8000, feature).unwrap();
                assert_eq!(made.len(), frames, "{samples} samples");
                assert_eq!(made.samples(), samples as u64);
                assert_eq!(made.hop(), 80);
            }
        }
    }

    #[test]
    fn no_sound_and_sound_that_never_rises_are_silent() {
        let nothing = features(&[0.0; 4000], 8000, Feature::SpectralFlux).unwrap();
        assert!(nothing.silent());
        assert!(nothing.level_db() <= NO_SOUND_DB);
        let short = features(&[0.5; 100], 8000, Feature::SpectralFlux).unwrap();
        assert!(short.is_empty() && short.silent());
        // A whisper of noise far below anything recorded.
        let faint: Vec<f32> = (0..8000_u16)
            .map(|n| if n.is_multiple_of(2) { 1e-5 } else { -1e-5 })
            .collect();
        assert!(features(&faint, 8000, Feature::SpectralFlux)
            .unwrap()
            .silent());
        // A step from quiet to loud rises once, and is not silent.
        let mut step = vec![0.001_f32; 4000];
        step.extend((0..4000_u16).map(|n| if n.is_multiple_of(3) { 0.5 } else { -0.25 }));
        let made = features(&step, 8000, Feature::SpectralFlux).unwrap();
        assert!(!made.silent());
        assert!(made.values().iter().any(|&value| value > 1.0));
    }

    #[test]
    fn a_sample_that_is_not_a_number_is_taken_as_nothing() {
        let mut sound = vec![0.1_f32; 2000];
        sound[700] = f32::NAN;
        sound[900] = f32::INFINITY;
        let made = features(&sound, 8000, Feature::SpectralFlux).unwrap();
        assert!(made.values().iter().all(|value| value.is_finite()));
        assert!(made.level_db().is_finite());
    }

    #[test]
    fn features_are_read_back_from_their_bytes_as_they_were() {
        let made = Features {
            version: VERSION,
            feature: Feature::EnergyFlux,
            rate: 48000,
            samples: 123_456_789_012,
            level_db: -23.5,
            values: vec![0.0, 1.5, 0.25, 7.0],
        };
        let bytes = made.to_bytes();
        assert_eq!(bytes.len(), HEAD + 16);
        assert_eq!(Features::from_bytes(&bytes), Some(made.clone()));
        // Cut short, of another version, or not features at all.
        assert_eq!(Features::from_bytes(&bytes[..bytes.len() - 1]), None);
        assert_eq!(Features::from_bytes(&bytes[..HEAD - 1]), None);
        let mut other = bytes.clone();
        other[4] = 2;
        assert_eq!(Features::from_bytes(&other), None);
        let mut wrong = bytes.clone();
        wrong[0] = b'X';
        assert_eq!(Features::from_bytes(&wrong), None);
        let mut not_a_number = bytes;
        not_a_number[HEAD..HEAD + 4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(Features::from_bytes(&not_a_number), None);
        // And as JSON.
        let text = serde_json::to_string(&made).unwrap();
        assert_eq!(serde_json::from_str::<Features>(&text).unwrap(), made);
    }
}
