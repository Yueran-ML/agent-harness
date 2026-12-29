//! The speech models of the video round (§8.4 of the video spec, for V1.1 and V1.2): Silero VAD
//! ([`silero`]), Whisper large-v3 turbo with the times of its words by dynamic time warping over
//! its cross attentions ([`whisper`]), Qwen3-ASR ([`qwen3_asr`]), the Qwen3 forced aligner
//! ([`qwen3_aligner`]) and the voice prints of CAM++ ([`campplus`]).
//!
//! As the photo models are, these are pure functions of what they are given: sound as `&[f32]`
//! mono at 16 kHz, the features that `crate::audio` makes of it (the log-mel of Whisper and of
//! Qwen3, laid out `[128][frames]`; Kaldi's fbank, laid out `[frames][80]`), graphs run through
//! `Run` closures and decoders through a `crate::decode::Step` (in the server a closure over
//! `Runtime::run` and a `Stepper` of the runtime, in the tests fakes), and the tokens read and
//! written by a `crate::text::bpe::Vocabulary`. Nothing here touches the runtime.
//!
//! What comes out is in the time of what went in: seconds or samples from the start of the sound
//! (or of the window) that was given; the server makes it media time.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::float_cmp,
    clippy::similar_names,
    reason = "the processing of the models counts samples, frames and tokens in floats and back, \
              names the rows and the columns of a matrix alike, and tells values that floats \
              hold exactly to the bit"
)]

pub mod campplus;
pub mod qwen3_aligner;
pub mod qwen3_asr;
pub mod silero;
pub mod whisper;

use crate::error::InferError;
use crate::models::broken;
use crate::tensor::{Output, OutputData};
use crate::text::bpe::is_cjk;

/// The bins of a frame of the log-mel that Whisper and Qwen3 take ("whisper128").
pub const MELS: usize = 128;

/// The frames of the mel that the audio encoder of Qwen3 (ASR and aligner) takes as one window
/// of its convolutions (`n_window` 50, twice).
pub const WINDOW_FRAMES: usize = 100;

/// A piece of a text as the speech models split it into words: one CJK character (Han, kana:
/// `is_cjk`), or a run of other characters that are not white space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    /// What it is written as.
    pub(crate) text: String,
    /// Whether white space comes before it in the text.
    pub(crate) spaced: bool,
    /// Whether it is a CJK character.
    pub(crate) cjk: bool,
}

/// What the last piece of [`pieces`] is to the next character that is neither white space nor
/// CJK.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// Nothing goes on it: it is a CJK character, white space came after it, or there is none.
    Closed,
    /// A run of other characters: every such character goes on it.
    Run,
    /// Marks written right after a CJK character (`。`, `」`): marks go on it, and a letter or a
    /// digit begins a run of its own.
    Marks,
}

/// The pieces of `text`, in order: each CJK character alone, each run of other characters that
/// are not white space together (a run ends at white space and at a CJK character); marks written
/// right after a CJK character (neither letters nor digits) are a piece of their own, so that
/// `好吧。Rock` is `好`, `吧`, `。` and `Rock`.
pub(crate) fn pieces(text: &str) -> Vec<Piece> {
    let mut found: Vec<Piece> = Vec::new();
    let mut spaced = false;
    let mut open = Open::Closed;
    for character in text.chars() {
        if character.is_whitespace() {
            spaced = true;
            open = Open::Closed;
            continue;
        }
        // A Thai/Lao vowel sign or tone mark stays with its base. A leading
        // vowel and its following consonant likewise form one timing unit.
        if !spaced {
            if let Some(last) = found.last_mut() {
                let sign = matches!(character, '\u{0E30}'..='\u{0E3A}' | '\u{0E45}'..='\u{0E4E}'
                    | '\u{0EB0}'..='\u{0EBD}' | '\u{0EC6}'..='\u{0ECD}');
                let vowel = last
                    .text
                    .ends_with(|c| matches!(c, '\u{0E40}'..='\u{0E44}' | '\u{0EC0}'..='\u{0EC4}'));
                if last.cjk && (sign || vowel) {
                    last.text.push(character);
                    continue;
                }
            }
        }
        let cjk = is_cjk(character);
        let mark = !cjk && !character.is_alphanumeric();
        let goes_on = match open {
            Open::Run => !cjk,
            Open::Marks => mark,
            Open::Closed => false,
        };
        if goes_on {
            if let Some(last) = found.last_mut() {
                last.text.push(character);
            }
            continue;
        }
        let after_cjk = !spaced && found.last().is_some_and(|last| last.cjk);
        open = if cjk {
            Open::Closed
        } else if mark && after_cjk {
            Open::Marks
        } else {
            Open::Run
        };
        found.push(Piece {
            text: character.to_string(),
            spaced,
            cjk,
        });
        spaced = false;
    }
    found
}

/// The place of the largest of `values`, the first of equals (as `argmax` of torch gives it); 0
/// for none.
pub(crate) fn argmax(values: &[f32]) -> usize {
    let mut best = 0;
    let mut largest = f32::NEG_INFINITY;
    for (index, &value) in values.iter().enumerate() {
        if value > largest {
            largest = value;
            best = index;
        }
    }
    best
}

/// The share of `values[index]` in the softmax of `values` (0 where there is no such value).
pub(crate) fn softmax_at(values: &[f32], index: usize) -> f32 {
    let top = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let total: f32 = values.iter().map(|&value| (value - top).exp()).sum();
    values
        .get(index)
        .map_or(0.0, |&value| (value - top).exp() / total)
}

/// The floats of the first output of `outputs` that holds one or more rows of `width` floats
/// (logits of one or more positions): `what` they are of.
pub(crate) fn rows_of<'a>(
    outputs: &'a [Output],
    width: usize,
    what: &str,
) -> Result<&'a [f32], InferError> {
    outputs
        .iter()
        .find_map(|output| match &output.data {
            OutputData::F32(values)
                if !values.is_empty() && width > 0 && values.len().is_multiple_of(width) =>
            {
                Some(values.as_slice())
            }
            _ => None,
        })
        .ok_or_else(|| broken(format!("{what}: no output of rows of {width} floats")))
}

/// The length of what three convolutions of kernel 3, stride 2 and padding 1 make of `frames`
/// frames (`(n − 1) // 2 + 1` three times, 0 of 0): what the audio encoder of Qwen3 makes of one
/// window of the mel.
pub(crate) fn convolved(frames: usize) -> usize {
    let mut length = frames;
    for _ in 0..3 {
        if length > 0 {
            length = (length - 1) / 2 + 1;
        }
    }
    length
}

/// Ids as the integers of a tensor.
pub(crate) fn ids(tokens: &[u32]) -> Vec<i64> {
    tokens.iter().copied().map(i64::from).collect()
}

/// The columns of a mel laid out `[MELS][columns]` that holds `frames` frames or more: refused
/// where it is not of whole rows of [`MELS`] or holds fewer than `frames` (or no frame is asked):
/// `what` is given it.
pub(crate) fn mel_columns(mel: &[f32], frames: usize, what: &str) -> Result<usize, InferError> {
    let columns = mel.len() / MELS;
    if frames == 0 || !mel.len().is_multiple_of(MELS) || columns < frames {
        return Err(broken(format!(
            "{what} is given a mel of {} values for {frames} frames of {MELS} bins",
            mel.len()
        )));
    }
    Ok(columns)
}

/// The first `frames` columns of each of the [`MELS`] rows of a mel laid out `[MELS][columns]`
/// (`columns` at least `frames`, as [`mel_columns`] finds them): `[MELS][frames]`.
pub(crate) fn mel_cut(mel: &[f32], columns: usize, frames: usize) -> Vec<f32> {
    if columns == frames {
        return mel.to_vec();
    }
    mel.chunks(columns.max(1))
        .take(MELS)
        .flat_map(|row| row[..frames.min(row.len())].iter().copied())
        .collect()
}

#[cfg(test)]
mod tests;
