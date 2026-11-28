//! The Qwen3 forced aligner 0.6B (`qwen3_aligner_06b`, §8.2 and §8.4 of the video spec, D11): the
//! times of the words of a text in the sound that it was said in, as the official
//! `Qwen3ForcedAligner` finds them (Apache-2.0; read, not copied), with the units split by our
//! own rule (Japanese by character and Korean by spaces, where the official one runs `nagisa`
//! and `soynlp`).
//!
//! The graph (converted by the author) takes `input_ids` [1, n], `attention_mask` [1, n] (ones),
//! `input_features` [1, 128, frames] (Whisper's log-mel) and `feature_attention_mask` [1, frames]
//! (ones), and gives `logits` [1, n, classes]. The ids are `<|audio_start|>`, `<|audio_pad|>` as
//! many times as the audio encoder makes tokens of the frames ([`audio_tokens`]), `<|audio_end|>`,
//! then the ids of each unit followed by two `<timestamp>`: the largest logit at each
//! `<timestamp>` is the time of the unit's start (the first) or of its end (the second), in
//! steps of [`SEGMENT_MS`]. The times are then made to run forward by the longest run that does,
//! as `fix_timestamp` makes them.

use super::{argmax, convolved, ids, mel_columns, mel_cut, pieces, MELS, WINDOW_FRAMES};
use crate::models::{broken, Run};
use crate::tensor::{Input, Output, OutputData};
use crate::text::bpe::Vocabulary;
use crate::InferError;

/// `<timestamp>`: where the aligner gives a time.
pub const TIMESTAMP: u32 = 151_705;

/// `<|audio_start|>`, before the audio.
pub const AUDIO_START: u32 = 151_669;

/// `<|audio_end|>`, after the audio.
pub const AUDIO_END: u32 = 151_670;

/// `<|audio_pad|>`, which stands for each token of the audio.
pub const AUDIO_PAD: u32 = 151_676;

/// The milliseconds of a step of the aligner's times (`timestamp_segment_time` of its
/// `config.json`; checked when it is pinned).
pub const SEGMENT_MS: f64 = 80.0;

/// The languages that the aligner aligns, as short tags (BCP 47).
pub const LANGUAGES: [&str; 11] = [
    "zh", "en", "yue", "fr", "de", "it", "ja", "ko", "pt", "ru", "es",
];

/// The longest sound that the aligner takes at once.
pub const MOST_SECONDS: f64 = 300.0;

/// The frames of the mel a second (10 ms each).
const FRAMES_A_SECOND: f64 = 100.0;

/// The apostrophe that the units keep.
const APOSTROPHE: char = '\'';

/// The right single quote, which the units keep as an apostrophe.
const RIGHT_QUOTE: char = '\u{2019}';

/// The tokens that the audio encoder makes of `frames` frames of the mel: 13 for each full 100
/// and, of the r left, ((((r − 1) // 2 + 1) − 1) // 2) // 2 + 1 where r > 0 (Python's floor
/// division, which is Rust's for these, all at least 0): three convolutions of stride 2 over
/// each window of 100 frames.
#[must_use]
pub fn audio_tokens(frames: usize) -> usize {
    convolved(WINDOW_FRAMES) * (frames / WINDOW_FRAMES) + convolved(frames % WINDOW_FRAMES)
}

/// A unit of a text that the aligner times: a word, or a CJK character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// As written, its punctuation kept.
    pub text: String,
    /// What the aligner is given of it: its letters, digits and apostrophes (`’` written `'`);
    /// empty where it has none, and then it is not aligned but given the times of the unit before
    /// it (or, where it comes first, the start of the unit after it).
    pub aligned: String,
    /// Whether it is written joined to the unit before it, with no space: where no white space
    /// stands between them (CJK characters, and runs right after or before one), and every unit
    /// with nothing to align; the first unit of a text where it is a CJK character (a text of
    /// Chinese or Japanese is joined to the one before it).
    pub joined: bool,
}

/// The units of a text: each CJK character (Han, kana) alone, each run of other characters that
/// are not white space together (Korean too); what each gives the aligner ([`Unit::aligned`]),
/// and whether it is written joined to the one before ([`Unit::joined`]).
#[must_use]
pub fn units(text: &str) -> Vec<Unit> {
    let mut made: Vec<Unit> = Vec::new();
    for piece in pieces(text) {
        let aligned = aligned_of(&piece.text);
        let joined = if made.is_empty() {
            piece.cjk
        } else {
            aligned.is_empty() || !piece.spaced
        };
        made.push(Unit {
            text: piece.text,
            aligned,
            joined,
        });
    }
    made
}

/// The letters, digits and apostrophes of `text`, the right single quote written as an
/// apostrophe.
fn aligned_of(text: &str) -> String {
    text.chars()
        .filter_map(|character| match character {
            APOSTROPHE | RIGHT_QUOTE => Some(APOSTROPHE),
            _ if character.is_alphanumeric() => Some(character),
            _ => None,
        })
        .collect()
}

/// The times of `units` in the sound of `mel` (`[128][frames]` of Whisper's log-mel, at most
/// [`MOST_SECONDS`]), seconds from its start: one (start, end) for each unit. The ids given are
/// [`AUDIO_START`], [`AUDIO_PAD`] × [`audio_tokens`], [`AUDIO_END`], then, of each unit with
/// something to align, the ids of its pieces (its aligned text split as Qwen's pre-tokenizer
/// splits it: contractions, letters, single digits) and two [`TIMESTAMP`]; each time is the
/// largest logit at its `TIMESTAMP` × [`SEGMENT_MS`], the times made to run forward as
/// `fix_timestamp` makes them, cut to whole milliseconds. A unit with nothing to align takes the
/// times of the one before it, or the start of the one after it where it comes first; where no
/// unit has anything to align, the model is not run and every unit is at 0.
///
/// # Errors
/// What the run gives; [`InferError::Missing`] or [`InferError::Corrupt`] where the vocabulary
/// cannot encode a unit (it was read without its merges, or lacks a token); a failed run where
/// the mel does not hold `frames` frames, holds more than the aligner takes, or the run gives no
/// logits of the ids.
pub fn align(
    mel: &[f32],
    frames: usize,
    units: &[Unit],
    vocabulary: &Vocabulary,
    run: Run<'_>,
) -> Result<Vec<(f64, f64)>, InferError> {
    let columns = mel_columns(mel, frames, "the aligner of Qwen3")?;
    if frames as f64 > MOST_SECONDS * FRAMES_A_SECOND {
        return Err(broken(format!(
            "the aligner of Qwen3 takes at most {MOST_SECONDS} s, not {frames} frames"
        )));
    }
    let aligned: Vec<usize> = (0..units.len())
        .filter(|&index| !units[index].aligned.is_empty())
        .collect();
    if aligned.is_empty() {
        return Ok(vec![(0.0, 0.0); units.len()]);
    }
    let input = input_ids(frames, units, &aligned, vocabulary)?;
    let length = input.len();
    let outputs = run(vec![
        Input::I64 {
            shape: vec![1, length],
            data: ids(&input),
        },
        Input::I64 {
            shape: vec![1, length],
            data: vec![1; length],
        },
        Input::F32 {
            shape: vec![1, MELS, frames],
            data: mel_cut(mel, columns, frames),
        },
        Input::I64 {
            shape: vec![1, frames],
            data: vec![1; frames],
        },
    ])?;
    let (logits, classes) = logits_of(&outputs, length)?;
    let stamps: Vec<f64> = input
        .iter()
        .enumerate()
        .filter(|&(_, &id)| id == TIMESTAMP)
        .map(|(at, _)| argmax(&logits[at * classes..(at + 1) * classes]) as f64 * SEGMENT_MS)
        .collect();
    let seconds: Vec<f64> = repaired(&stamps)
        .into_iter()
        .map(|ms| ms.trunc() / 1000.0)
        .collect();
    Ok(spread(units.len(), &aligned, &seconds))
}

/// The ids that the aligner is given for the units of `aligned` (their places in `units`).
fn input_ids(
    frames: usize,
    units: &[Unit],
    aligned: &[usize],
    vocabulary: &Vocabulary,
) -> Result<Vec<u32>, InferError> {
    let mut input = Vec::with_capacity(audio_tokens(frames) + 2 + 4 * aligned.len());
    input.push(AUDIO_START);
    input.extend(std::iter::repeat_n(AUDIO_PAD, audio_tokens(frames)));
    input.push(AUDIO_END);
    for &index in aligned {
        for piece in split_aligned(&units[index].aligned) {
            input.extend(vocabulary.encode_piece(piece)?);
        }
        input.extend([TIMESTAMP, TIMESTAMP]);
    }
    Ok(input)
}

/// The logits of the `length` ids that the aligner was given, and how many classes each has:
/// the first output of floats that holds a whole number of them for each id.
fn logits_of(outputs: &[Output], length: usize) -> Result<(&[f32], usize), InferError> {
    outputs
        .iter()
        .find_map(|output| match &output.data {
            OutputData::F32(values)
                if length > 0 && !values.is_empty() && values.len().is_multiple_of(length) =>
            {
                Some((values.as_slice(), values.len() / length))
            }
            _ => None,
        })
        .ok_or_else(|| {
            broken(format!(
                "the aligner of Qwen3 gives no logits of {length} ids"
            ))
        })
}

/// The times of every unit of `count`: those of `aligned` (their places, in order) from the pairs
/// of `seconds`, the others as [`align`] says.
fn spread(count: usize, aligned: &[usize], seconds: &[f64]) -> Vec<(f64, f64)> {
    let mut times: Vec<Option<(f64, f64)>> = vec![None; count];
    for (pair, &index) in aligned.iter().enumerate() {
        let start = seconds.get(2 * pair).copied().unwrap_or(0.0);
        let end = seconds.get(2 * pair + 1).copied().unwrap_or(start);
        times[index] = Some((start, end));
    }
    let mut before: Option<(f64, f64)> = None;
    let mut made = Vec::with_capacity(count);
    for (index, time) in times.iter().enumerate() {
        let time = time.or(before).unwrap_or_else(|| {
            let after = times[index..].iter().flatten().next();
            after.map_or((0.0, 0.0), |&(start, _)| (start, start))
        });
        before = Some(time);
        made.push(time);
    }
    made
}

/// The pieces that Qwen's pre-tokenizer splits an aligned text (letters, digits and apostrophes)
/// into, in order: an apostrophe and a contraction (`'s`, `'t`, `'re`, `'ve`, `'m`, `'ll`, `'d`,
/// in any case); a run of letters, with the apostrophe before it where there is one; a digit
/// alone; a run of apostrophes.
fn split_aligned(aligned: &str) -> Vec<&str> {
    let characters: Vec<(usize, char)> = aligned.char_indices().collect();
    let byte_at = |at: usize| characters.get(at).map_or(aligned.len(), |&(byte, _)| byte);
    let mut found = Vec::new();
    let mut at = 0;
    while at < characters.len() {
        let rest: Vec<char> = characters[at..].iter().map(|&(_, c)| c).collect();
        let length = contraction(&rest)
            .or_else(|| letters(&rest))
            .unwrap_or_else(|| others(&rest));
        found.push(&aligned[byte_at(at)..byte_at(at + length)]);
        at += length;
    }
    found
}

/// Whether `c` is a letter as Qwen's pre-tokenizer reads one (and not a number).
fn is_letter(c: char) -> bool {
    c.is_alphabetic() && !c.is_numeric()
}

/// The length of the contraction that `rest` begins with, if it begins with one.
fn contraction(rest: &[char]) -> Option<usize> {
    if rest.first() != Some(&APOSTROPHE) {
        return None;
    }
    let after: String = rest[1..]
        .iter()
        .take(2)
        .copied()
        .flat_map(char::to_lowercase)
        .collect();
    let first = after.chars().next()?;
    if matches!(first, 's' | 't' | 'm' | 'd') {
        return Some(2);
    }
    ["re", "ve", "ll"]
        .iter()
        .any(|&two| after.starts_with(two))
        .then_some(3)
}

/// The length of the run of letters that `rest` begins with, the one character before them
/// that is not a letter or a digit (an apostrophe) counted in, if it begins with one.
fn letters(rest: &[char]) -> Option<usize> {
    let lead = usize::from(
        rest.first()
            .is_some_and(|&c| !is_letter(c) && !c.is_numeric()),
    );
    let run = rest[lead..].iter().take_while(|&&c| is_letter(c)).count();
    (run > 0).then_some(lead + run)
}

/// The length of the piece of what `rest` begins with that is not a contraction or letters: a
/// digit alone, or the run of characters that are neither letters nor digits (at least one).
fn others(rest: &[char]) -> usize {
    if rest.first().is_some_and(|c| c.is_numeric()) {
        return 1;
    }
    rest.iter()
        .take_while(|&&c| !is_letter(c) && !c.is_numeric())
        .count()
        .max(1)
}

/// `values` made to run forward as `fix_timestamp` makes them: the longest subsequence that does
/// not fall (the first of the longest, each value after the first of the values before it that
/// gives it its length) is kept; every other value is in a run of them between kept ones, and
/// takes, in a run of at most 2, the value of the nearer kept neighbour (the one before where
/// both are as near, or the only one), and in a longer run the line between its two kept
/// neighbours (or the value of the only one).
#[must_use]
pub(crate) fn repaired(values: &[f64]) -> Vec<f64> {
    let count = values.len();
    if count == 0 {
        return Vec::new();
    }
    let mut length = vec![1_usize; count];
    let mut parent: Vec<Option<usize>> = vec![None; count];
    for index in 0..count {
        for earlier in 0..index {
            if values[earlier] <= values[index] && length[earlier] + 1 > length[index] {
                length[index] = length[earlier] + 1;
                parent[index] = Some(earlier);
            }
        }
    }
    let longest = length.iter().copied().max().unwrap_or(1);
    let mut kept = vec![false; count];
    let mut at = length.iter().position(|&each| each == longest);
    while let Some(index) = at {
        kept[index] = true;
        at = parent[index];
    }
    let mut made = values.to_vec();
    let mut start = 0;
    while start < count {
        if kept[start] {
            start += 1;
            continue;
        }
        let end = (start..count).find(|&index| kept[index]).unwrap_or(count);
        let left = start.checked_sub(1).map(|index| (index, values[index]));
        let right = (end < count).then(|| (end, values[end]));
        for (index, value) in made.iter_mut().enumerate().take(end).skip(start) {
            *value = between(index, left, right, end - start);
        }
        start = end;
    }
    made
}

/// The value that the place `index` of a run of `run` values not kept takes, between its kept
/// neighbours `left` and `right` (their places and values), as [`repaired`] says.
fn between(
    index: usize,
    left: Option<(usize, f64)>,
    right: Option<(usize, f64)>,
    run: usize,
) -> f64 {
    match (left, right) {
        (Some((before, low)), Some((after, high))) => {
            if run <= 2 {
                if index - before <= after - index {
                    low
                } else {
                    high
                }
            } else {
                low + (high - low) * (index - before) as f64 / (after - before) as f64
            }
        }
        (Some((_, value)), None) | (None, Some((_, value))) => value,
        (None, None) => 0.0,
    }
}
