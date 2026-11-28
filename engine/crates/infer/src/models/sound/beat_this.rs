//! Beat This! (`beat_this`, §8.2 of the video AI spec, CPJKU's `final0` as musetric exported it):
//! the beats and the downbeats of a piece of music, what the Beat Detector and the Music Editor
//! read (§13.5).
//!
//! The model takes `spect` `[1, 1500, 128]`, 30 s of the log-mel spectrogram that
//! [`crate::audio::mel::beat_this`] makes (22.05 kHz, 50 frames a second, `[frames][128]`), and
//! gives `beat` and `downbeat` `[1, 1500]`, a logit for each frame. As CPJKU's `inference.py`
//! does (read, not copied): a whole spectrogram is cut into chunks of [`CHUNK`] frames that
//! overlap by twice [`BORDER`] ([`chunk_starts`]), the first beginning [`BORDER`] frames before
//! the spectrogram, the last moved back to end where it ends; each chunk is padded with zeros
//! where it lies outside the spectrogram (a chunk of a short piece is padded to the model's
//! 1500); the [`BORDER`] frames at either end of each chunk's logits are left out, and where two
//! chunks give a frame, the first one's is kept (`keep_first`).
//!
//! As its `postprocessor.py` does in its minimal mode ([`peaks`]): a frame is a beat where its
//! logit is above 0 (a probability above one half) and the largest of the seven frames about
//! it; peaks within one frame of each other are one, at the mean of their frames; and each
//! downbeat is moved to the beat nearest it, two downbeats on one beat counting once.

use super::{checked, named_floats};
use crate::error::InferError;
use crate::models::{broken, Run};
use crate::tensor::Input;
use crate::Cancel;

/// The frames of the spectrogram a second.
pub const FPS: f64 = 50.0;

/// The frames that the model takes at a time.
pub const CHUNK: usize = 1500;

/// The frames at either end of a chunk whose logits are left out.
pub const BORDER: usize = 6;

/// The mel bins of a frame of the spectrogram.
pub const BINS: usize = 128;

/// The rate of the sound that the spectrogram is made of.
pub const RATE: u32 = 22_050;

/// The frames on either side of a frame that a peak is the largest of (a max-pool of 7).
pub const POOL: usize = 3;

/// The logit of a frame that no chunk gave (never, as the chunks cover every frame): as low as
/// `inference.py` fills its arrays with.
const UNSEEN: f32 = -1000.0;

/// Where each chunk of a spectrogram of `frames` begins (before the first frame where negative):
/// every [`CHUNK`] − 2 × [`BORDER`] frames from −[`BORDER`], the last moved to end at the last
/// frame where the piece is longer than one step; none for no frames.
#[must_use]
pub fn chunk_starts(frames: usize) -> Vec<isize> {
    let step = CHUNK - 2 * BORDER;
    let border = BORDER as isize;
    let mut starts: Vec<isize> = (0..frames.div_ceil(step))
        .map(|chunk| (chunk * step) as isize - border)
        .collect();
    if frames > step {
        if let Some(last) = starts.last_mut() {
            *last = frames as isize - (CHUNK - BORDER) as isize;
        }
    }
    starts
}

/// The beat and the downbeat logits of each frame of the spectrogram `spect` (`frames` frames of
/// [`BINS`], frame after frame), by chunks ([`chunk_starts`]), the first chunk's kept where
/// chunks overlap.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set before a chunk; what a run gives; a failed
/// run where the spectrogram holds fewer values than its frames, or a run does not give the two
/// outputs of 1500 floats.
pub fn logits(
    spect: &[f32],
    frames: usize,
    run: Run<'_>,
    cancel: &Cancel,
) -> Result<(Vec<f32>, Vec<f32>), InferError> {
    if spect.len() < frames.saturating_mul(BINS) {
        return Err(broken(format!(
            "a spectrogram of {frames} frames holds {} values",
            spect.len()
        )));
    }
    let mut beat = vec![UNSEEN; frames];
    let mut downbeat = vec![UNSEEN; frames];
    let mut taken = vec![false; frames];
    for start in chunk_starts(frames) {
        checked(cancel)?;
        let outputs = run(vec![chunk_of(spect, frames, start)])?;
        let given_beat = named_floats(&outputs, "beat", 0, CHUNK, "the beats of Beat This")?;
        let given_downbeat =
            named_floats(&outputs, "downbeat", 1, CHUNK, "the downbeats of Beat This")?;
        for at in BORDER..CHUNK - BORDER {
            let Some(frame) = usize::try_from(start + at as isize)
                .ok()
                .filter(|&frame| frame < frames)
            else {
                continue;
            };
            if !taken[frame] {
                taken[frame] = true;
                beat[frame] = given_beat[at];
                downbeat[frame] = given_downbeat[at];
            }
        }
    }
    Ok((beat, downbeat))
}

/// The chunk of `spect` (of `frames` frames) that begins at frame `start`, as the model takes
/// it: [`CHUNK`] frames, zeros where they lie outside the spectrogram.
fn chunk_of(spect: &[f32], frames: usize, start: isize) -> Input {
    let mut data = vec![0.0; CHUNK * BINS];
    let first = usize::try_from(start).unwrap_or(0);
    let end = usize::try_from(start + CHUNK as isize)
        .unwrap_or(0)
        .min(frames);
    if first < end {
        let offset = (first as isize - start) as usize;
        data[offset * BINS..(offset + end - first) * BINS]
            .copy_from_slice(&spect[first * BINS..end * BINS]);
    }
    Input::F32 {
        shape: vec![1, CHUNK, BINS],
        data,
    }
}

/// The beats of the logits `beat` and `downbeat` (one a frame): the time of each beat in
/// seconds, and of the downbeats the index of the beat that each is on, in order, each once. No
/// beats, no downbeats.
#[must_use]
pub fn peaks(beat: &[f32], downbeat: &[f32]) -> (Vec<f64>, Vec<usize>) {
    let beats: Vec<f64> = merged(&maxima(beat))
        .into_iter()
        .map(|frame| frame / FPS)
        .collect();
    if beats.is_empty() {
        return (beats, Vec::new());
    }
    let mut downbeats: Vec<usize> = merged(&maxima(downbeat))
        .into_iter()
        .map(|frame| nearest(&beats, frame / FPS))
        .collect();
    downbeats.sort_unstable();
    downbeats.dedup();
    (beats, downbeats)
}

/// The frames whose logit is above 0 and the largest of the frames within [`POOL`] of it (as a
/// max-pool of 7 with padding finds them).
fn maxima(logits: &[f32]) -> Vec<usize> {
    (0..logits.len())
        .filter(|&frame| {
            let value = logits[frame];
            let about = &logits[frame.saturating_sub(POOL)..(frame + POOL + 1).min(logits.len())];
            value > 0.0 && about.iter().all(|&other| other <= value)
        })
        .collect()
}

/// Peaks (frames, in order) within one frame of the mean of the run before them made one, at
/// the mean of their frames.
fn merged(frames: &[usize]) -> Vec<f64> {
    let mut merged = Vec::new();
    let mut run: Option<(f64, f64)> = None;
    for &frame in frames {
        let frame = frame as f64;
        run = Some(match run {
            Some((mean, count)) if frame - mean <= 1.0 => {
                (mean + (frame - mean) / (count + 1.0), count + 1.0)
            }
            Some((mean, _)) => {
                merged.push(mean);
                (frame, 1.0)
            }
            None => (frame, 1.0),
        });
    }
    if let Some((mean, _)) = run {
        merged.push(mean);
    }
    merged
}

/// The index of the beat (of `beats`, in seconds) nearest `time`: the first of two as near.
fn nearest(beats: &[f64], time: f64) -> usize {
    let mut best = 0;
    for (index, beat) in beats.iter().enumerate() {
        if (beat - time).abs() < (beats[best] - time).abs() {
            best = index;
        }
    }
    best
}
