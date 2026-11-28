//! Silero VAD v5 (`silero_vad`, §8.2 and §8.4 of the video spec): the probability that each block
//! of 512 samples of 16 kHz mono (32 ms) is speech, the segments of speech that those
//! probabilities make as `get_speech_timestamps` of Silero's `utils_vad` makes them (MIT; read,
//! not copied), and the chunks of at most a length that the transcription runs on.
//!
//! The graph is given `input` [1, 576] (the last 64 samples of what the block before was given,
//! zeros before the first block, then the block's 512, the last block padded with zeros), `state`
//! [2, 1, 128] (zeros at first, then what the block before gave back) and `sr` [] (16000); it
//! gives `output` [1, 1] and `stateN` [2, 1, 128], found by their sizes.
//!
//! The segments are those of `get_speech_timestamps` with no longest speech (long segments are
//! cut by [`chunks`]): a block at or above the threshold starts speech; a block below the
//! negative threshold starts a silence, which ends the speech where it lasts `min_silence_ms`
//! (speech that comes back sooner goes on); speech of `min_speech_ms` or less is left out; each
//! segment is then widened by `pad_ms` on either side, or by half the gap where two are nearer
//! than twice that.

use std::ops::Range;

use crate::models::{floats, Run};
use crate::tensor::Input;
use crate::{Cancel, InferError};

/// The samples of a block that the model scores.
pub const CHUNK: usize = 512;

/// The samples of the block before that the model is given with each block.
pub const CONTEXT: usize = 64;

/// The rate of the sound that the model takes.
pub const RATE: u32 = 16_000;

/// The floats of the model's state, [2, 1, 128].
const STATE: usize = 2 * 128;

/// How many blocks are scored between two reports of progress.
const PROGRESS_EVERY: usize = 256;

/// How the probabilities of the blocks are read into segments: Silero's defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VadOptions {
    /// A block whose probability is at least this is speech.
    pub threshold: f32,
    /// A block whose probability is below this is silence; between the two, a block keeps what
    /// the one before it was.
    pub negative: f32,
    /// Speech of this or shorter is left out.
    pub min_speech_ms: u32,
    /// Silence shorter than this does not end the speech.
    pub min_silence_ms: u32,
    /// Each segment is widened by this on either side.
    pub pad_ms: u32,
}

impl Default for VadOptions {
    fn default() -> VadOptions {
        let threshold = 0.5;
        VadOptions {
            threshold,
            negative: threshold - 0.15,
            min_speech_ms: 250,
            min_silence_ms: 100,
            pad_ms: 30,
        }
    }
}

/// The probability that each block of [`CHUNK`] samples of `samples` (16 kHz mono) is speech, the
/// state of the model carried from block to block; `progress` told the share of the blocks done.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set before a block; what a run gives; a failed run
/// where a run gives no probability or no state.
pub fn probabilities(
    samples: &[f32],
    run: Run<'_>,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<f32>, InferError> {
    let blocks = samples.len().div_ceil(CHUNK);
    let mut found = Vec::with_capacity(blocks);
    let mut state = vec![0.0_f32; STATE];
    let mut context = [0.0_f32; CONTEXT];
    for (index, block) in samples.chunks(CHUNK).enumerate() {
        if cancel.is_cancelled() {
            return Err(InferError::Cancelled);
        }
        let mut input = Vec::with_capacity(CONTEXT + CHUNK);
        input.extend_from_slice(&context);
        input.extend_from_slice(block);
        input.resize(CONTEXT + CHUNK, 0.0);
        context.copy_from_slice(&input[CHUNK..]);
        let outputs = run(vec![
            Input::F32 {
                shape: vec![1, CONTEXT + CHUNK],
                data: input,
            },
            Input::F32 {
                shape: vec![2, 1, 128],
                data: state,
            },
            Input::I64 {
                shape: Vec::new(),
                data: vec![i64::from(RATE)],
            },
        ])?;
        found.push(floats(&outputs, 1, "the probability of Silero VAD")?[0]);
        state = floats(&outputs, STATE, "the state of Silero VAD")?.to_vec();
        let done = index + 1;
        if done.is_multiple_of(PROGRESS_EVERY) || done == blocks {
            progress(done as f64 / blocks as f64);
        }
    }
    Ok(found)
}

/// The segments of speech (in samples, the ends left out) of the probabilities of the blocks of a
/// sound of `samples` samples, as `get_speech_timestamps` makes them (with no longest speech).
#[must_use]
pub fn segments(probabilities: &[f32], options: &VadOptions, samples: usize) -> Vec<Range<usize>> {
    let per_ms = RATE as usize / 1000;
    let min_speech = per_ms * options.min_speech_ms as usize;
    let min_silence = per_ms * options.min_silence_ms as usize;
    let mut found: Vec<Range<usize>> = Vec::new();
    // Where the speech that runs began, and where the silence within it began.
    let mut start: Option<usize> = None;
    let mut silent_from: Option<usize> = None;
    for (index, &probability) in probabilities.iter().enumerate() {
        let at = index * CHUNK;
        if probability >= options.threshold {
            silent_from = None;
            if start.is_none() {
                start = Some(at);
                continue;
            }
        }
        let Some(begun) = start else {
            continue;
        };
        if probability < options.negative {
            let from = *silent_from.get_or_insert(at);
            if at - from >= min_silence {
                if from - begun > min_speech {
                    found.push(begun..from);
                }
                start = None;
                silent_from = None;
            }
        }
    }
    if let Some(begun) = start {
        if samples.saturating_sub(begun) > min_speech {
            found.push(begun..samples);
        }
    }
    padded(&mut found, per_ms * options.pad_ms as usize, samples);
    found
}

/// `segments` widened by `pad` samples on either side within a sound of `samples`, or by half
/// the gap between two that are nearer than twice `pad`.
fn padded(segments: &mut [Range<usize>], pad: usize, samples: usize) {
    if let Some(first) = segments.first_mut() {
        first.start = first.start.saturating_sub(pad);
    }
    for index in 0..segments.len() {
        let Some(next_start) = segments.get(index + 1).map(|next| next.start) else {
            segments[index].end = (segments[index].end + pad).min(samples);
            continue;
        };
        let gap = next_start.saturating_sub(segments[index].end);
        let (after, before) = if gap < 2 * pad {
            (gap / 2, gap / 2)
        } else {
            (pad, pad)
        };
        segments[index].end = (segments[index].end + after).min(samples);
        segments[index + 1].start = next_start.saturating_sub(before);
    }
}

/// Segments merged into chunks of at most `most` samples, in order: segments are taken into a
/// chunk while it stays within `most`; a run of them that does not is cut in its longest pause
/// (of those after half of `most`, where there are any, the later of equals), and what follows
/// the cut begins the next chunk. A segment longer than `most` alone, whose pauses the
/// probabilities no longer tell, is first cut into equal parts of at most `most`. A chunk runs
/// from the start of its first segment to the end of its last; chunks are a function of the
/// segments alone.
#[must_use]
pub fn chunks(segments: &[Range<usize>], most: usize) -> Vec<Range<usize>> {
    let most = most.max(1);
    let mut made = Vec::new();
    let mut group: Vec<Range<usize>> = Vec::new();
    for piece in split_long(segments, most) {
        group.push(piece);
        while span(&group) > most {
            let cut = cut_at(&group, most);
            made.push(group[0].start..group[cut - 1].end);
            group = group.split_off(cut);
        }
    }
    if let (Some(first), Some(last)) = (group.first(), group.last()) {
        made.push(first.start..last.end);
    }
    made
}

/// The samples from the start of the first of `group` to the end of its last.
fn span(group: &[Range<usize>]) -> usize {
    match (group.first(), group.last()) {
        (Some(first), Some(last)) => last.end.saturating_sub(first.start),
        _ => 0,
    }
}

/// Where a group longer than `most` is cut: the number of its segments that go before the cut,
/// whose span is within `most`, at the longest pause after half of `most` (or anywhere where none
/// is), the later of equals.
fn cut_at(group: &[Range<usize>], most: usize) -> usize {
    let start = group[0].start;
    let first_part = |cut: usize| group[cut - 1].end - start;
    let fitting: Vec<usize> = (1..group.len())
        .filter(|&cut| first_part(cut) <= most)
        .collect();
    let late: Vec<usize> = fitting
        .iter()
        .copied()
        .filter(|&cut| 2 * first_part(cut) >= most)
        .collect();
    let pool = if late.is_empty() { &fitting } else { &late };
    pool.iter()
        .copied()
        .max_by_key(|&cut| (group[cut].start.saturating_sub(group[cut - 1].end), cut))
        .unwrap_or(1)
}

/// `segments` with each one longer than `most` cut into as few equal parts of at most `most` as
/// it takes; empty ones left out.
fn split_long(segments: &[Range<usize>], most: usize) -> Vec<Range<usize>> {
    let mut pieces = Vec::with_capacity(segments.len());
    for segment in segments {
        let length = segment.end.saturating_sub(segment.start);
        if length == 0 {
            continue;
        }
        let parts = length.div_ceil(most);
        for part in 0..parts {
            let from = segment.start + length * part / parts;
            let to = segment.start + length * (part + 1) / parts;
            pieces.push(from..to);
        }
    }
    pieces
}
