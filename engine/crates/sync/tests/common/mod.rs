//! Sound made for the tests, the same each run: noise from a generator with a seed, shaped as
//! speech, as bursts and as chirps, and what a room, a distance and another clock make of it.

#![allow(
    dead_code,
    reason = "each file of tests uses the signals that it needs"
)]

use std::f64::consts::TAU;

/// The samples a second of the sound of the tests.
pub const RATE: u32 = 8000;

/// `SplitMix64`: numbers that look random, the same for the same seed.
pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Noise(seed)
    }

    /// The next 64 bits.
    pub fn word(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// The next number from 0 up to 1.
    pub fn unit(&mut self) -> f64 {
        (self.word() >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// `count` samples of white noise from −1 up to 1.
pub fn white(seed: u64, count: usize) -> Vec<f64> {
    let mut noise = Noise::new(seed);
    (0..count).map(|_| noise.unit() * 2.0 - 1.0).collect()
}

/// Noise shaped as speech: syllables of 60 to 300 ms, each swelling and dying away at a level
/// of its own, with pauses of 30 to 400 ms between them; the noise is smoothed over five
/// samples, so that most of it lies below 2 kHz.
pub fn speech(seed: u64, seconds: usize) -> Vec<f32> {
    let count = seconds * RATE as usize;
    let white = white(seed, count);
    let mut shape = Noise::new(seed ^ 0x5EED);
    let mut sound = vec![0.0_f32; count];
    let mut at = 0;
    while at < count {
        let on = ((0.06 + 0.24 * shape.unit()) * f64::from(RATE)) as usize;
        let off = ((0.03 + 0.37 * shape.unit()) * f64::from(RATE)) as usize;
        let level = 0.2 + 0.8 * shape.unit();
        for k in 0..on.min(count - at) {
            let sample = at + k;
            let smooth = white[sample.saturating_sub(4)..=sample].iter().sum::<f64>() / 5.0;
            let swell = 0.5 * (1.0 - (TAU * (k as f64 + 0.5) / on as f64).cos());
            sound[sample] = (smooth * level * swell) as f32;
        }
        at += on + off;
    }
    sound
}

/// Bursts of white noise of 10 to 80 ms, each at a level of its own, 0.1 to 1.5 s of silence
/// between them: claps, knocks, a door.
pub fn bursts(seed: u64, seconds: usize) -> Vec<f32> {
    let count = seconds * RATE as usize;
    let white = white(seed, count);
    let mut shape = Noise::new(seed ^ 0xB0057);
    let mut sound = vec![0.0_f32; count];
    let mut at = (shape.unit() * 0.5 * f64::from(RATE)) as usize;
    while at < count {
        let on = ((0.01 + 0.07 * shape.unit()) * f64::from(RATE)) as usize;
        let level = 0.1 + 0.7 * shape.unit();
        let gap = ((0.1 + 1.4 * shape.unit()) * f64::from(RATE)) as usize;
        let end = (at + on).min(count);
        for (sample, &noise) in sound[at..end].iter_mut().zip(&white[at..end]) {
            *sample = (noise * level) as f32;
        }
        at += on + gap;
    }
    sound
}

/// Chirps: tones that sweep from 300 Hz to 3000 Hz in 200 to 400 ms, each at a level of its
/// own and faded over 10 ms at its ends, 0.3 to 1.5 s of silence between them.
pub fn chirps(seed: u64, seconds: usize) -> Vec<f32> {
    let count = seconds * RATE as usize;
    let mut shape = Noise::new(seed ^ 0xC41F);
    let mut sound = vec![0.0_f32; count];
    let mut at = (shape.unit() * 0.3 * f64::from(RATE)) as usize;
    while at < count {
        let on = ((0.2 + 0.2 * shape.unit()) * f64::from(RATE)) as usize;
        let level = 0.2 + 0.4 * shape.unit();
        let gap = ((0.3 + 1.2 * shape.unit()) * f64::from(RATE)) as usize;
        let lasts = on as f64 / f64::from(RATE);
        for k in 0..on.min(count - at) {
            let time = k as f64 / f64::from(RATE);
            let phase = TAU * (300.0 * time + 0.5 * 2700.0 / lasts * time * time);
            let fade = (k as f64 / 80.0).min((on - 1 - k) as f64 / 80.0).min(1.0);
            sound[at + k] = (level * phase.sin() * fade) as f32;
        }
        at += on + gap;
    }
    sound
}

/// The sound at another level.
pub fn scaled(sound: &[f32], by: f64) -> Vec<f32> {
    sound
        .iter()
        .map(|&sample| (f64::from(sample) * by) as f32)
        .collect()
}

/// The sound without its high frequencies, as a small microphone at a distance hears it: the
/// weighted mean of `taps` samples about each, an odd number, which delays nothing.
pub fn low_passed(sound: &[f32], taps: usize) -> Vec<f32> {
    let weights: Vec<f64> = (0..taps)
        .map(|tap| 0.5 - 0.5 * (TAU * (tap + 1) as f64 / (taps + 1) as f64).cos())
        .collect();
    let whole: f64 = weights.iter().sum();
    let half = taps / 2;
    (0..sound.len())
        .map(|sample| {
            let mut sum = 0.0;
            for (tap, weight) in weights.iter().enumerate() {
                // The sample `tap − half` from this one, where the sound has it.
                if let Some(&near) = (sample + tap)
                    .checked_sub(half)
                    .and_then(|near| sound.get(near))
                {
                    sum += f64::from(near) * weight;
                }
            }
            (sum / whole) as f32
        })
        .collect()
}

/// The sound in a room that echoes: each sample comes back `delay` samples later at `feedback`
/// of its level, and that again.
pub fn reverberant(sound: &[f32], delay: usize, feedback: f64) -> Vec<f32> {
    let mut heard: Vec<f64> = sound.iter().map(|&sample| f64::from(sample)).collect();
    for sample in delay..heard.len() {
        heard[sample] += feedback * heard[sample - delay];
    }
    heard.iter().map(|&sample| sample as f32).collect()
}

/// The sound with white noise of its own added, `snr_db` dB below the mean power of the sound.
pub fn noisy(sound: &[f32], seed: u64, snr_db: f64) -> Vec<f32> {
    let power = sound
        .iter()
        .map(|&sample| f64::from(sample).powi(2))
        .sum::<f64>()
        / sound.len().max(1) as f64;
    // White noise from −1 up to 1 has a power of a third.
    let level = (power / 10.0_f64.powf(snr_db / 10.0) * 3.0).sqrt();
    sound
        .iter()
        .zip(white(seed, sound.len()))
        .map(|(&sample, noise)| (f64::from(sample) + noise * level) as f32)
        .collect()
}

/// `count` samples of the sound from `start` as a recorder hears them whose clock is `ppm`
/// parts in a million slow: its sample `n` is taken at `start + n · (1 + ppm / 1000000)` of the
/// sound, between the two samples there.
pub fn drifted(sound: &[f32], start: usize, count: usize, ppm: f64) -> Vec<f32> {
    (0..count)
        .map(|sample| {
            let place = start as f64 + sample as f64 * (1.0 + ppm * 1e-6);
            let before = place.floor() as usize;
            let part = place - place.floor();
            ((1.0 - part) * f64::from(sound[before]) + part * f64::from(sound[before + 1])) as f32
        })
        .collect()
}

/// `count` features as those of sound are: small ones, and here and there, one in twenty, a
/// tall one.
pub fn spiky(seed: u64, count: usize) -> Vec<f32> {
    let mut noise = Noise::new(seed);
    let small: Vec<f64> = (0..count).map(|_| 0.3 * noise.unit()).collect();
    let rises: Vec<bool> = (0..count).map(|_| noise.unit() < 0.05).collect();
    let mut height = Noise::new(seed ^ 0xF00D);
    small
        .iter()
        .zip(rises)
        .map(|(&small, rises)| {
            let tall = 8.0 * height.unit();
            (if rises { small + tall } else { small }) as f32
        })
        .collect()
}

/// `count` features of `features` from `start` as those of a recorder whose clock is `ppm`
/// parts in a million slow: the nearest feature to each place.
pub fn stretched(features: &[f32], start: usize, count: usize, ppm: f64) -> Vec<f32> {
    (0..count)
        .map(|feature| {
            let place = start as f64 + feature as f64 * (1.0 + ppm * 1e-6);
            features[(place + 0.5).floor() as usize]
        })
        .collect()
}
