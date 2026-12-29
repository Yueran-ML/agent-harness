//! Whisper large-v3 turbo (`whisper_large_v3_turbo`, §8.2 and §8.4 of the video spec): the encoder
//! over 30 s of mel, the language that the decoder's first step finds, greedy decoding with the
//! fallback of temperatures of openai/whisper (`decoding.py` and `transcribe.py`, MIT; read, not
//! copied), and the times of the words by dynamic time warping over the cross attentions of its
//! alignment heads, as its `timing.py` finds them.
//!
//! The encoder takes `input_features` [1, 128, 3000] and gives `last_hidden_state` [1, 1500, 1280].
//! The decoder, one merged graph run by a [`Step`], takes `input_ids` [1, n], the encoding
//! `encoder_hidden_states` [1, 1500, 1280] and `use_cache_branch` \[1\] (false at a first step,
//! which fills the cache of the cross attention, true after), and gives `logits` [1, n, 51866]
//! and the cross attentions of its four layers, `cross_attentions.{0..3}` [1, 20, n, 1500], found
//! by their sizes.
//!
//! Where this differs from openai/whisper:
//! - only text and the end of text may be sampled: every other special token is suppressed (its
//!   list of symbols that are not speech, which takes the vocabulary to make, is not);
//! - the compression ratio is that of the tokens, two bytes each, as `transformers` measures it,
//!   against its threshold for tokens, 1.35 (2.4 is the threshold of text, which `decode` has no
//!   vocabulary to make); the length that zlib would give is estimated, by DEFLATE's fixed codes
//!   over greedy matches, or a stored block where that is shorter;
//! - one sample at each temperature (`best_of` 1), drawn by a generator of a fixed seed, so that
//!   one decoding of one window is always the same.

use std::ops::Range;

use super::{argmax, ids, pieces, rows_of, softmax_at, Piece, MELS};
use crate::decode::Step;
use crate::models::{broken, floats, Run};
use crate::tensor::{Input, Output, OutputData};
use crate::text::bpe::Vocabulary;
use crate::{Cancel, InferError};

/// The samples of a window: 30 s at 16 kHz.
pub const SAMPLES: usize = 480_000;

/// The mel frames of a window (10 ms each).
pub const FRAMES: usize = 3000;

/// The samples of a frame of the mel.
pub const HOP: usize = 160;

/// The positions of the encoding, two frames each (20 ms).
pub const POSITIONS: usize = 1500;

/// The width of the encoding.
pub const WIDTH: usize = 1280;

/// The tokens that the decoder scores.
pub const VOCAB: usize = 51_866;

/// The layers of the decoder, and the heads of each.
pub const LAYERS: usize = 4;
pub const HEADS: usize = 20;

/// The heads (layer, head) whose cross attention follows the time of the tokens (those of
/// large-v3 turbo).
pub const ALIGNMENT_HEADS: [[usize; 2]; 6] = [[2, 4], [2, 11], [3, 3], [3, 6], [3, 11], [3, 14]];

/// The special tokens that the decoding uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Special {
    /// `<|startoftranscript|>`.
    pub sot: u32,
    /// `<|endoftext|>`: tokens below it are text, those above it special.
    pub eot: u32,
    /// `<|transcribe|>`.
    pub transcribe: u32,
    /// `<|notimestamps|>`.
    pub no_timestamps: u32,
    /// `<|nospeech|>`.
    pub no_speech: u32,
}

/// The special tokens of large-v3 (and turbo).
pub const SPECIAL: Special = Special {
    sot: 50_258,
    eot: 50_257,
    transcribe: 50_360,
    no_timestamps: 50_364,
    no_speech: 50_363,
};

impl Default for Special {
    fn default() -> Special {
        SPECIAL
    }
}

/// `<|translate|>`: the token after the languages, which follow the start of the transcript.
pub const TRANSLATE: u32 = 50_359;

/// The token of a space alone, which may not begin a text (`SuppressBlank`).
pub const BLANK: u32 = 220;

/// The temperatures that a window is decoded at, each where the one before was not kept.
pub const TEMPERATURES: [f32; 6] = [0.0, 0.2, 0.4, 0.6, 0.8, 1.0];

/// A decoding whose compression ratio of tokens is above this repeats itself.
pub const COMPRESSION_MOST: f32 = 1.35;

/// A decoding whose mean log-probability is below this is not sure enough.
pub const LOGPROB_LEAST: f32 = -1.0;

/// A window whose share of no speech is above this holds none.
pub const NO_SPEECH: f32 = 0.6;

/// The most tokens after the standard four-token prompt, reserving the end marker.
pub const SAMPLE_LEN: usize = 448 - 4 - 1;

/// The positions of the encoding a second.
pub const POSITIONS_A_SECOND: f32 = 50.0;

/// The width of the median filter over the attentions.
pub const MEDIAN: usize = 7;

/// The seed of the samples drawn at the first temperature; each later one adds one.
const SEED: u64 = 2026;

/// What a decoding gave.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    /// The prompt, the tokens sampled, and the end of text after them (also where the most were
    /// sampled): what [`timings`] is given again.
    pub tokens: Vec<u32>,
    /// The mean log-probability of the tokens sampled and of the end of text.
    pub avg_logprob: f32,
    /// The compression ratio of the tokens sampled.
    pub compression: f32,
    /// The share of no speech at the start of the transcript.
    pub no_speech: f32,
    /// The temperature that it was sampled at.
    pub temperature: f32,
}

impl Decoded {
    /// The tokens of its text: those after the prompt, before the end of text.
    #[must_use]
    pub fn text(&self) -> &[u32] {
        text_of(&self.tokens)
    }

    /// Whether it is kept: it does not repeat itself and is sure enough, or the window holds no
    /// speech.
    #[must_use]
    pub fn is_kept(&self) -> bool {
        (self.compression <= COMPRESSION_MOST && self.avg_logprob >= LOGPROB_LEAST)
            || self.is_silence()
    }

    /// Whether the window holds no speech: its share of no speech is above [`NO_SPEECH`] and its
    /// text is not sure ([`LOGPROB_LEAST`]), where openai/whisper's `transcribe` skips a window.
    #[must_use]
    pub fn is_silence(&self) -> bool {
        self.no_speech > NO_SPEECH && self.avg_logprob < LOGPROB_LEAST
    }
}

/// A word that [`timings`] timed.
#[derive(Clone, Debug, PartialEq)]
pub struct Timed {
    /// As written, punctuation joined.
    pub text: String,
    /// Its start and its end, seconds from the start of the window.
    pub start_s: f32,
    pub end_s: f32,
    /// Written joined to the word before it, with no space (CJK).
    pub joined: bool,
    /// The mean probability of its tokens.
    pub probability: f32,
}

/// The prompt of a transcription in the language of the token `language`: the start of the
/// transcript, the language, `transcribe`, and no timestamps.
#[must_use]
pub fn prompt(language: u32) -> Vec<u32> {
    vec![
        SPECIAL.sot,
        language,
        SPECIAL.transcribe,
        SPECIAL.no_timestamps,
    ]
}

/// The frames of the mel that `samples` samples of 16 kHz make (10 ms each), at most a window's:
/// the frames of a window that hold its sound, which [`timings`] is given.
#[must_use]
pub fn frames_of(samples: usize) -> usize {
    (samples / HOP).min(FRAMES)
}

/// The token of the language `code` (`"zh"` is `<|zh|>`), where the vocabulary holds it among the
/// languages.
#[must_use]
pub fn language_token(code: &str, vocabulary: &Vocabulary) -> Option<u32> {
    let code = if code == "fil" { "tl" } else { code };
    vocabulary
        .id(&format!("<|{code}|>"))
        .filter(|&id| is_language(id))
}

/// Whether `id` is the token of a language: those between the start of the transcript and
/// `translate`.
fn is_language(id: u32) -> bool {
    (SPECIAL.sot + 1..TRANSLATE).contains(&id)
}

/// The code of a language of its token (`<|zh|>` is `"zh"`).
fn code_of(token: &str) -> Option<&str> {
    token.strip_prefix("<|")?.strip_suffix("|>")
}

/// The encoding of a window's mel ([`MELS`] × [`FRAMES`], laid out `[128][3000]`): [1, 1500, 1280].
///
/// # Errors
/// What the run gives; a failed run where the mel is not of a window or the run gives no encoding.
pub fn encode(mel: &[f32], run: Run<'_>) -> Result<Vec<f32>, InferError> {
    if mel.len() != MELS * FRAMES {
        return Err(broken(format!(
            "Whisper takes a mel of {MELS} × {FRAMES}, not of {} values",
            mel.len()
        )));
    }
    let outputs = run(vec![Input::F32 {
        shape: vec![1, MELS, FRAMES],
        data: mel.to_vec(),
    }])?;
    Ok(floats(&outputs, POSITIONS * WIDTH, "the encoding of Whisper")?.to_vec())
}

/// The language that a window is in, and its share: the decoder's first step over the start of
/// the transcript alone, its logits of the languages only (those that the vocabulary names), as
/// openai/whisper's `detect_language` reads them. The stepper is left reset.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set; what the step gives; a failed run where the
/// vocabulary names no language, the encoding is not of whole positions or the step gives no
/// logits.
pub fn detect_language(
    encoded: &[f32],
    stepper: &mut dyn Step,
    vocabulary: &Vocabulary,
    cancel: &Cancel,
) -> Result<(String, f32), InferError> {
    let languages: Vec<(usize, &str)> = (SPECIAL.sot + 1..TRANSLATE)
        .filter_map(|id| {
            vocabulary
                .token(id)
                .and_then(code_of)
                .map(|code| (id as usize, code))
        })
        .collect();
    let Some(&first) = languages.first() else {
        return Err(broken(
            "the vocabulary of Whisper names no language".to_owned(),
        ));
    };
    let outputs = first_step(&[SPECIAL.sot], encoded, stepper, cancel)?;
    stepper.reset();
    let row = logits(&outputs, 1)?;
    let mut best = first;
    for &language in &languages[1..] {
        if row[language.0] > row[best.0] {
            best = language;
        }
    }
    let scores: Vec<f32> = languages.iter().map(|&(id, _)| row[id]).collect();
    let place = languages
        .iter()
        .position(|&(id, _)| id == best.0)
        .unwrap_or(0);
    Ok((best.1.to_owned(), softmax_at(&scores, place)))
}

/// The tokens of a window decoded greedily after `prompt`, with openai/whisper's fallback: at the
/// temperatures 0, 0.2, …, 1.0 in turn, each where the one before was not kept
/// ([`Decoded::is_kept`]); the last where none is. At a temperature above 0 the tokens are drawn
/// from the softmax of the logits over the temperature by a generator of a fixed seed.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set before a step; what a step gives; a failed run
/// where the prompt is empty, the encoding is not of whole positions, or a step gives no logits
/// of the positions it was given.
pub fn decode(
    encoded: &[f32],
    prompt: &[u32],
    stepper: &mut dyn Step,
    cancel: &Cancel,
) -> Result<Decoded, InferError> {
    if prompt.is_empty() {
        return Err(broken("Whisper is given no prompt".to_owned()));
    }
    let mut decoded = sampled(encoded, prompt, 0, stepper, cancel)?;
    for attempt in 1..TEMPERATURES.len() {
        if decoded.is_kept() {
            break;
        }
        decoded = sampled(encoded, prompt, attempt, stepper, cancel)?;
    }
    Ok(decoded)
}

/// One decoding of a window after `prompt` at the temperature of `attempt`.
fn sampled(
    encoded: &[f32],
    prompt: &[u32],
    attempt: usize,
    stepper: &mut dyn Step,
    cancel: &Cancel,
) -> Result<Decoded, InferError> {
    let temperature = TEMPERATURES[attempt];
    let mut random = Random(SEED + attempt as u64);
    let outputs = first_step(prompt, encoded, stepper, cancel)?;
    let rows = logits(&outputs, prompt.len())?.as_chunks::<VOCAB>().0;
    let sot = prompt
        .iter()
        .position(|&token| token == SPECIAL.sot)
        .unwrap_or(0);
    let no_speech = softmax_at(&rows[sot], SPECIAL.no_speech as usize);
    let mut row = rows[prompt.len() - 1].to_vec();
    let mut said: Vec<u32> = Vec::new();
    let mut sum = 0.0_f64;
    loop {
        let scores = suppressed(&row, said.is_empty());
        let next = chosen(&scores, temperature, &mut random);
        sum += f64::from(log_probability(&scores, next));
        if next == SPECIAL.eot as usize {
            break;
        }
        let token = next as u32;
        said.push(token);
        if said.len() >= 447_usize.saturating_sub(prompt.len()) {
            break;
        }
        let outputs = next_step(token, encoded, stepper, cancel)?;
        row = logits(&outputs, 1)?.to_vec();
    }
    let avg_logprob = (sum / (said.len() + 1) as f64) as f32;
    let compression = compression_of(&said);
    let mut tokens = prompt.to_vec();
    tokens.extend_from_slice(&said);
    tokens.push(SPECIAL.eot);
    Ok(Decoded {
        tokens,
        avg_logprob,
        compression,
        no_speech,
        temperature,
    })
}

/// The words of the text of `tokens` (a prompt, then text, then the end of text, as
/// [`Decoded::tokens`] holds them) and their times, as openai/whisper's `timing.py` finds them:
/// the whole sequence run once more as a first step (no cache); the cross attentions of the
/// [`ALIGNMENT_HEADS`] over the first `valid_frames` / 2 positions (the window's sound), each row
/// made to sum to 1 there, standardised over the tokens, median-filtered along the positions
/// ([`MEDIAN`]) and averaged; the path of dynamic time warping over their negative, from the row
/// that gives the first token of text to the one that gives the end; each token's start where the
/// path first reaches its row, 20 ms a position. Tokens are taken into runs that are whole
/// characters, runs into words: a run with white space before it begins a word, CJK characters
/// are words of their own (a run of several shares its time by characters), punctuation is joined
/// to the word before it (keeping that word's times), or to the one after it where it begins a
/// word. The stepper is left after a first step.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set; what the step gives; a failed run where the
/// tokens hold text but no prompt, the encoding is not of whole positions, or the step does not
/// give the logits and the cross attentions of the sequence.
pub fn timings(
    encoded: &[f32],
    tokens: &[u32],
    valid_frames: usize,
    stepper: &mut dyn Step,
    vocabulary: &Vocabulary,
    cancel: &Cancel,
) -> Result<Vec<Timed>, InferError> {
    let lead = tokens
        .iter()
        .take_while(|&&token| token >= SPECIAL.eot)
        .count();
    let text = text_of(tokens);
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if lead == 0 {
        return Err(broken(
            "the tokens that Whisper times begin with no prompt".to_owned(),
        ));
    }
    let mut sequence = tokens[..lead + text.len()].to_vec();
    sequence.push(SPECIAL.eot);
    let outputs = first_step(&sequence, encoded, stepper, cancel)?;
    let rows = sequence.len();
    let logits = logits(&outputs, rows)?.as_chunks::<VOCAB>().0;
    let layers = attentions(&outputs, rows)?;
    let positions = (valid_frames / 2).clamp(1, POSITIONS);
    let matrix = alignment(&layers, rows, positions);
    // The rows from the prompt's last (which gives the first token of text) to the text's last
    // (which gives the end of text).
    let first = lead - 1;
    let count = text.len() + 1;
    let path = warped(
        &matrix[first * positions..(first + count) * positions],
        count,
        positions,
    );
    let jumps = jump_times(&path, count);
    let probabilities: Vec<f32> = text
        .iter()
        .enumerate()
        .map(|(index, &token)| text_probability(&logits[first + index], token))
        .collect();
    Ok(words(text, &jumps, &probabilities, vocabulary))
}

/// The tokens of text of `tokens`: after the special tokens that lead (the prompt), up to the
/// first special one after them (the end of text).
fn text_of(tokens: &[u32]) -> &[u32] {
    let lead = tokens
        .iter()
        .take_while(|&&token| token >= SPECIAL.eot)
        .count();
    let rest = &tokens[lead..];
    let length = rest
        .iter()
        .take_while(|&&token| token < SPECIAL.eot)
        .count();
    &rest[..length]
}

/// The first step of the decoder over `tokens`, its cache forgotten first, the encoding given to
/// fill the cache of the cross attention.
fn first_step(
    tokens: &[u32],
    encoded: &[f32],
    stepper: &mut dyn Step,
    cancel: &Cancel,
) -> Result<Vec<Output>, InferError> {
    if encoded.is_empty() || !encoded.len().is_multiple_of(WIDTH) {
        return Err(broken(format!(
            "the encoding of Whisper is of {} values, not of whole positions of {WIDTH}",
            encoded.len()
        )));
    }
    if cancel.is_cancelled() {
        return Err(InferError::Cancelled);
    }
    stepper.reset();
    stepper.step(decoder_inputs(tokens, encoded, false), cancel)
}

/// A later step of the decoder over one token, the cache of the steps before kept.
fn next_step(
    token: u32,
    encoded: &[f32],
    stepper: &mut dyn Step,
    cancel: &Cancel,
) -> Result<Vec<Output>, InferError> {
    if cancel.is_cancelled() {
        return Err(InferError::Cancelled);
    }
    stepper.step(decoder_inputs(&[token], encoded, true), cancel)
}

/// The inputs of a step of the decoder that are not of its cache, in the registry's order.
fn decoder_inputs(tokens: &[u32], encoded: &[f32], cached: bool) -> Vec<Input> {
    vec![
        Input::I64 {
            shape: vec![1, tokens.len()],
            data: ids(tokens),
        },
        Input::F32 {
            shape: vec![1, encoded.len() / WIDTH, WIDTH],
            data: encoded.to_vec(),
        },
        Input::Bool {
            shape: vec![1],
            data: vec![cached],
        },
    ]
}

/// The logits that a step gave of the `rows` positions that it was given, `rows` × [`VOCAB`].
fn logits(outputs: &[Output], rows: usize) -> Result<&[f32], InferError> {
    let values = rows_of(outputs, VOCAB, "the logits of Whisper")?;
    if values.len() != rows * VOCAB {
        return Err(broken(format!(
            "the logits of Whisper are of {} positions, not of the {rows} given",
            values.len() / VOCAB
        )));
    }
    Ok(values)
}

/// The cross attentions of the decoder's layers, in order, each [`HEADS`] × `rows` ×
/// [`POSITIONS`].
fn attentions(outputs: &[Output], rows: usize) -> Result<Vec<&[f32]>, InferError> {
    let size = HEADS * rows * POSITIONS;
    let found: Vec<&[f32]> = outputs
        .iter()
        .filter_map(|output| match &output.data {
            OutputData::F32(values) if values.len() == size => Some(values.as_slice()),
            _ => None,
        })
        .collect();
    if found.len() < LAYERS {
        return Err(broken(format!(
            "the cross attentions of Whisper: {} outputs of {size} floats, not {LAYERS}",
            found.len()
        )));
    }
    Ok(found)
}

/// The logits of a step with what may not be sampled taken away: every special token but the end
/// of text, and at the first token of text the end of text and the blank too.
fn suppressed(row: &[f32], first: bool) -> Vec<f32> {
    let mut scores = row.to_vec();
    if let Some(special) = scores.get_mut(SPECIAL.eot as usize + 1..) {
        special.fill(f32::NEG_INFINITY);
    }
    if first {
        for token in [SPECIAL.eot, BLANK] {
            if let Some(score) = scores.get_mut(token as usize) {
                *score = f32::NEG_INFINITY;
            }
        }
    }
    scores
}

/// The token taken of `scores`: the largest at a temperature of 0, else one drawn from their
/// softmax over the temperature.
fn chosen(scores: &[f32], temperature: f32, random: &mut Random) -> usize {
    if temperature <= 0.0 {
        return argmax(scores);
    }
    let top = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let weights: Vec<f64> = scores
        .iter()
        .map(|&score| f64::from((score - top) / temperature).exp())
        .collect();
    let total: f64 = weights.iter().sum();
    let mut left = random.uniform() * total;
    for (index, &weight) in weights.iter().enumerate() {
        if left < weight {
            return index;
        }
        left -= weight;
    }
    argmax(scores)
}

/// The log of the softmax of `scores` at `index`.
fn log_probability(scores: &[f32], index: usize) -> f32 {
    let top = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let total: f32 = scores.iter().map(|&score| (score - top).exp()).sum();
    scores
        .get(index)
        .map_or(f32::NEG_INFINITY, |&score| score - top - total.ln())
}

/// The probability of the text token `token` in the softmax of a row's logits of text (below the
/// end of text).
fn text_probability(row: &[f32], token: u32) -> f32 {
    softmax_at(&row[..SPECIAL.eot as usize], token as usize)
}

/// A generator of numbers that look random, the same for the same seed (`SplitMix64`).
struct Random(u64);

impl Random {
    /// A number of [0, 1).
    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^= mixed >> 31;
        (mixed >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// The compression ratio of the tokens sampled as `transformers`' `_retrieve_compression_ratio`
/// measures it: their bytes (each token two, little-endian) over the length that zlib gives them
/// ([`deflated`]); 0 of none.
fn compression_of(tokens: &[u32]) -> f32 {
    let bytes: Vec<u8> = tokens
        .iter()
        .flat_map(|&token| (token as u16).to_le_bytes())
        .collect();
    if bytes.is_empty() {
        return 0.0;
    }
    bytes.len() as f32 / deflated(&bytes) as f32
}

/// An estimate of the length of `bytes` compressed by zlib: its header and checksum (6 bytes)
/// about one block of DEFLATE, of fixed codes over greedy matches of at least 3 bytes within
/// 32 KiB, or stored where that is shorter.
fn deflated(bytes: &[u8]) -> usize {
    // The header of the block and its end.
    let mut bits = 3 + 7;
    let mut at = 0;
    while at < bytes.len() {
        let (length, distance) = longest_match(bytes, at);
        if length >= 3 {
            bits += length_bits(length) + distance_bits(distance);
            at += length;
        } else {
            bits += if bytes[at] < 144 { 8 } else { 9 };
            at += 1;
        }
    }
    let fixed = bits.div_ceil(8);
    let stored = bytes.len() + 5;
    2 + fixed.min(stored) + 4
}

/// The longest match of what begins at `at` among the 32 KiB before it (at most 258 bytes), and
/// its distance, the nearest of equals; (0, 0) where there is none.
fn longest_match(bytes: &[u8], at: usize) -> (usize, usize) {
    let most = (bytes.len() - at).min(258);
    let mut best = (0, 0);
    for from in at.saturating_sub(32_768)..at {
        let length = (0..most)
            .take_while(|&offset| bytes[from + offset] == bytes[at + offset])
            .count();
        if length > 0 && length >= best.0 {
            best = (length, at - from);
        }
    }
    best
}

/// The bits of a length of a match in DEFLATE's fixed codes: its code (7 bits below 115, else 8)
/// and its extra bits.
fn length_bits(length: usize) -> usize {
    let code = if length < 115 { 7 } else { 8 };
    let extra = match length {
        0..=10 | 258.. => 0,
        _ => (length - 3).ilog2() as usize - 2,
    };
    code + extra
}

/// The bits of a distance of a match in DEFLATE's fixed codes: its code of 5 bits and its extra
/// bits.
fn distance_bits(distance: usize) -> usize {
    let extra = if distance <= 4 {
        0
    } else {
        (distance - 1).ilog2() as usize - 1
    };
    5 + extra
}

/// The mean over the [`ALIGNMENT_HEADS`] of their attentions over the first `positions`, each row
/// made to sum to 1 there, standardised over the `rows` and median-filtered along the positions:
/// `rows` × `positions`.
fn alignment(layers: &[&[f32]], rows: usize, positions: usize) -> Vec<f32> {
    let mut matrix = vec![0.0_f32; rows * positions];
    let share = 1.0 / ALIGNMENT_HEADS.len() as f32;
    for [layer, head] in ALIGNMENT_HEADS {
        let mut weights = head_weights(layers[layer], head, rows, positions);
        standardise(&mut weights, rows, positions);
        let filtered = median_filtered(&weights, positions);
        for (value, weight) in matrix.iter_mut().zip(&filtered) {
            *value += weight * share;
        }
    }
    matrix
}

/// The attention of `head` of a layer's cross attentions ([`HEADS`] × `rows` × [`POSITIONS`])
/// over the first `positions`, each row made to sum to 1 there (the softmax over the window's
/// sound that openai/whisper takes of the scores): `rows` × `positions`.
fn head_weights(attention: &[f32], head: usize, rows: usize, positions: usize) -> Vec<f32> {
    let all = attention.as_chunks::<POSITIONS>().0;
    let mut weights = Vec::with_capacity(rows * positions);
    for row in &all[head * rows..(head + 1) * rows] {
        let kept = &row[..positions];
        let total: f32 = kept.iter().sum();
        weights.extend(
            kept.iter()
                .map(|&weight| if total > 0.0 { weight / total } else { 0.0 }),
        );
    }
    weights
}

/// Each column of `weights` (`rows` × `positions`) less its mean over the rows, over its standard
/// deviation (of the population); 0 where it does not vary.
fn standardise(weights: &mut [f32], rows: usize, positions: usize) {
    for column in 0..positions {
        let mean = (0..rows)
            .map(|row| weights[row * positions + column])
            .sum::<f32>()
            / rows as f32;
        let variance = (0..rows)
            .map(|row| (weights[row * positions + column] - mean).powi(2))
            .sum::<f32>()
            / rows as f32;
        let deviation = variance.sqrt();
        for row in 0..rows {
            let value = &mut weights[row * positions + column];
            *value = if deviation > 0.0 {
                (*value - mean) / deviation
            } else {
                0.0
            };
        }
    }
}

/// Each row of `weights` (rows of `positions`) median-filtered along it, [`MEDIAN`] wide,
/// reflected at its ends (as `torch`'s `reflect` pads); rows of no more than half of it as they
/// are.
fn median_filtered(weights: &[f32], positions: usize) -> Vec<f32> {
    let half = MEDIAN / 2;
    if positions <= half {
        return weights.to_vec();
    }
    let mut filtered = Vec::with_capacity(weights.len());
    let mut window = Vec::with_capacity(MEDIAN);
    for row in weights.chunks(positions) {
        for at in 0..positions {
            window.clear();
            window.extend((0..MEDIAN).map(|offset| row[reflected(at + offset, half, positions)]));
            window.sort_unstable_by(f32::total_cmp);
            filtered.push(window[half]);
        }
    }
    filtered
}

/// The place of `shifted` − `half` in a row of `length`, reflected at its ends without repeating
/// them (−1 is 1, `length` is `length` − 2); `half` is below `length`.
fn reflected(shifted: usize, half: usize, length: usize) -> usize {
    let last = length - 1;
    if shifted < half {
        half - shifted
    } else if shifted - half > last {
        2 * last - (shifted - half)
    } else {
        shifted - half
    }
}

/// The path of dynamic time warping through the negative of `alignment` (`rows` × `columns`), as
/// `dtw` of `timing.py` walks it: from the first cell to the last, each step down, right, or both,
/// a tie going right; the cells of the path in order.
fn warped(alignment: &[f32], rows: usize, columns: usize) -> Vec<(usize, usize)> {
    let width = columns + 1;
    let mut total = vec![f32::INFINITY; (rows + 1) * width];
    let mut came = vec![2_u8; (rows + 1) * width];
    total[0] = 0.0;
    for column in 1..=columns {
        for row in 1..=rows {
            let diagonal = total[(row - 1) * width + column - 1];
            let above = total[(row - 1) * width + column];
            let before = total[row * width + column - 1];
            let (least, step) = if diagonal < above && diagonal < before {
                (diagonal, 0)
            } else if above < diagonal && above < before {
                (above, 1)
            } else {
                (before, 2)
            };
            total[row * width + column] = least - alignment[(row - 1) * columns + column - 1];
            came[row * width + column] = step;
        }
    }
    let (mut row, mut column) = (rows, columns);
    let mut path = Vec::with_capacity(rows + columns);
    while row > 0 && column > 0 {
        path.push((row - 1, column - 1));
        match came[row * width + column] {
            0 => {
                row -= 1;
                column -= 1;
            }
            1 => row -= 1,
            _ => column -= 1,
        }
    }
    path.reverse();
    path
}

/// The time at which `path` first reaches each of its `rows` rows, seconds from the start of the
/// window: where each token begins (and, for the last row, where the text ends). A row that the
/// path does not reach takes the time of the one before it.
fn jump_times(path: &[(usize, usize)], rows: usize) -> Vec<f32> {
    let mut times: Vec<Option<f32>> = vec![None; rows];
    for &(row, column) in path {
        if let Some(time) = times.get_mut(row) {
            if time.is_none() {
                *time = Some(column as f32 / POSITIONS_A_SECOND);
            }
        }
    }
    let mut last = 0.0;
    times
        .into_iter()
        .map(|time| {
            let time = time.unwrap_or(last);
            last = time;
            time
        })
        .collect()
}

/// The runs of `text` that are whole characters (a character cut between two tokens is the run of
/// both), as openai/whisper's `split_tokens_on_unicode` finds them: each run's text and its tokens.
fn subwords(text: &[u32], vocabulary: &Vocabulary) -> Vec<(String, Range<usize>)> {
    const CUT: char = '\u{fffd}';
    let full: Vec<char> = vocabulary.decode(text, false).chars().collect();
    let mut found = Vec::new();
    let mut begun = 0;
    let mut offset = 0;
    for end in 1..=text.len() {
        let written = vocabulary.decode(&text[begun..end], false);
        let whole = written
            .chars()
            .position(|character| character == CUT)
            .is_none_or(|at| full.get(offset + at) == Some(&CUT));
        if whole {
            offset += written.chars().count();
            found.push((written, begun..end));
            begun = end;
        }
    }
    if begun < text.len() {
        found.push((vocabulary.decode(&text[begun..], false), begun..text.len()));
    }
    found
}

/// A word that [`words`] makes of pieces.
struct Word {
    text: String,
    start: f32,
    end: f32,
    joined: bool,
    cjk: bool,
    /// Whether it holds a letter or a digit (else it is punctuation alone).
    letters: bool,
    /// The sum of the probabilities of its tokens, and how many tokens (shares of a run's).
    sum: f32,
    count: f32,
}

impl Word {
    fn timed(self) -> Timed {
        Timed {
            text: self.text,
            start_s: self.start,
            end_s: self.end,
            joined: self.joined,
            probability: if self.count > 0.0 {
                self.sum / self.count
            } else {
                0.0
            },
        }
    }
}

/// The words of the tokens of `text`, timed by `jumps` (one more than the tokens) and weighed by
/// the tokens' `probabilities`.
fn words(
    text: &[u32],
    jumps: &[f32],
    probabilities: &[f32],
    vocabulary: &Vocabulary,
) -> Vec<Timed> {
    let mut made: Vec<Word> = Vec::new();
    for (written, tokens) in subwords(text, vocabulary) {
        let (start, end) = (jumps[tokens.start], jumps[tokens.end]);
        let sum: f32 = probabilities[tokens.clone()].iter().sum();
        let count = tokens.len() as f32;
        let parts = pieces(&written);
        let characters = parts
            .iter()
            .map(|piece| piece.text.chars().count())
            .sum::<usize>()
            .max(1) as f32;
        let mut before = 0.0_f32;
        for piece in parts {
            let length = piece.text.chars().count() as f32;
            let span = [
                start + (end - start) * before / characters,
                start + (end - start) * (before + length) / characters,
            ];
            before += length;
            let share = length / characters;
            add(&mut made, piece, span, [sum * share, count * share]);
        }
    }
    finished(made)
}

/// `piece` (of the times `span`, of the probabilities `weight`, their sum and their count) taken
/// into the words: punctuation with no space before it joined to the word before, keeping its
/// times; a run that is not CJK and has no space before it going on the word before where that is
/// not CJK; anything else a word of its own.
fn add(words: &mut Vec<Word>, piece: Piece, span: [f32; 2], weight: [f32; 2]) {
    let letters = piece.text.chars().any(char::is_alphanumeric);
    if let Some(last) = words.last_mut() {
        if !piece.spaced && !letters {
            last.text.push_str(&piece.text);
            return;
        }
        if !piece.spaced && !piece.cjk && !last.cjk {
            last.text.push_str(&piece.text);
            if last.letters {
                last.end = last.end.max(span[1]);
                last.sum += weight[0];
                last.count += weight[1];
            } else {
                // Punctuation before the letters: the word takes the letters' times.
                last.start = span[0];
                last.end = span[1];
                last.sum = weight[0];
                last.count = weight[1];
                last.letters = true;
            }
            return;
        }
    }
    let joined = !piece.spaced && (piece.cjk || !words.is_empty());
    words.push(Word {
        text: piece.text,
        start: span[0],
        end: span[1],
        joined,
        cjk: piece.cjk,
        letters,
        sum: weight[0],
        count: weight[1],
    });
}

/// The words made timed, punctuation alone joined to the word before it (a space between where it
/// had one), or to the one after it where it comes first; all of them as they are where none holds
/// a letter.
fn finished(words: Vec<Word>) -> Vec<Timed> {
    if words.iter().all(|word| !word.letters) {
        return words.into_iter().map(Word::timed).collect();
    }
    let mut timed: Vec<Timed> = Vec::with_capacity(words.len());
    let mut leading = String::new();
    for word in words {
        let gap = if word.joined { "" } else { " " };
        if word.letters {
            let mut made = word.timed();
            if !leading.is_empty() {
                made.text = format!("{leading}{gap}{}", made.text);
                leading.clear();
            }
            timed.push(made);
        } else if let Some(last) = timed.last_mut() {
            last.text.push_str(gap);
            last.text.push_str(&word.text);
        } else {
            if !leading.is_empty() {
                leading.push_str(gap);
            }
            leading.push_str(&word.text);
        }
    }
    timed
}
