//! The processing of the speech models, tried with fake runs and a fake decoder: no runtime and
//! no model file. Each fake checks the tensors that it is given and answers as its model would,
//! from what it is given; the vocabularies are written to files and read as the engine reads
//! them.
//!
//! The bounds of this file, each a guess until it is first run:
//!
//! | what | bound |
//! |---|---|
//! | the share of the language that Whisper detects, against the softmax of its two logits | 1e-5 |
//! | the mean log-probability of a decoding whose tokens lead the others by 30, against 0 | 1e-3 |
//! | a time of a word that DTW finds over a synthetic attention, against its band's | 1e-5 s |
//! | the probability of a word whose token's logit leads the others' by 20, at least | 0.999 |
//! | a value of a voice print made of length 1, and its length, against 0.6, 0.8 and 1 | 1e-6 |
//! | a time of a unit that the aligner gives, against its class × 80 ms | 1e-9 s |

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::{Range, RangeInclusive};

use super::campplus;
use super::qwen3_aligner::{self, AUDIO_END, AUDIO_PAD, AUDIO_START, TIMESTAMP};
use super::qwen3_asr::{self, Prompt, Recognised};
use super::silero::{self, VadOptions};
use super::whisper::{self, Decoded, Special, Timed};
use crate::decode::Step;
use crate::tensor::{Input, Output, OutputData};
use crate::text::bpe::{bytes_to_unicode, Vocabulary};
use crate::{Cancel, InferError};

/// What a run gives.
type Ran = Result<Vec<Output>, InferError>;

/// What a fake decoder answers to a step, of the inputs that it is given and of the length of
/// its cache before the step.
type Answer = Box<dyn FnMut(&[Input], i64) -> Vec<Output>>;

/// The tokens and logits that a fake language model of Whisper writes after a token at a
/// position (the token, then the position).
type Next = fn(i64, i64) -> Vec<(u32, f32)>;

/// A range of blocks of the VAD and the probability of each.
type Blocks = (RangeInclusive<usize>, f32);

/// An output of floats of `shape`.
fn output(shape: &[usize], data: Vec<f32>) -> Output {
    Output {
        name: String::new(),
        shape: shape.iter().map(|&dimension| dimension as i64).collect(),
        data: OutputData::F32(data),
    }
}

/// The shape and the values of a tensor of floats.
fn floats_of(input: &Input) -> (&[usize], &[f32]) {
    let Input::F32 { shape, data } = input else {
        panic!("a tensor of floats was given");
    };
    (shape.as_slice(), data.as_slice())
}

/// The shape and the values of a tensor of integers of 64 bits.
fn integers_of(input: &Input) -> (&[usize], &[i64]) {
    let Input::I64 { shape, data } = input else {
        panic!("a tensor of integers was given");
    };
    (shape.as_slice(), data.as_slice())
}

/// The shape and the values of a tensor of booleans.
fn booleans_of(input: &Input) -> (&[usize], &[bool]) {
    let Input::Bool { shape, data } = input else {
        panic!("a tensor of booleans was given");
    };
    (shape.as_slice(), data.as_slice())
}

/// A decoder that answers each step by its `answer`, keeping the inputs of every step, the length
/// of its cache (the positions given since it was last reset) and how many times it was reset.
struct Fake {
    answer: Answer,
    steps: Vec<Vec<Input>>,
    length: i64,
    resets: usize,
}

impl Fake {
    fn new(answer: impl FnMut(&[Input], i64) -> Vec<Output> + 'static) -> Fake {
        Fake {
            answer: Box::new(answer),
            steps: Vec::new(),
            length: 0,
            resets: 0,
        }
    }
}

impl Step for Fake {
    fn step(&mut self, inputs: Vec<Input>, cancel: &Cancel) -> Result<Vec<Output>, InferError> {
        if cancel.is_cancelled() {
            return Err(InferError::Cancelled);
        }
        let outputs = (self.answer)(&inputs, self.length);
        let positions = inputs
            .first()
            .and_then(|input| input.shape().get(1).copied())
            .unwrap_or(0);
        self.length += positions as i64;
        self.steps.push(inputs);
        Ok(outputs)
    }

    fn reset(&mut self) {
        self.length = 0;
        self.resets += 1;
    }

    fn length(&self) -> i64 {
        self.length
    }
}

/// The characters of a byte-level vocabulary (GPT-2's table) that stand for `bytes`.
fn written(bytes: &[u8]) -> String {
    let table = bytes_to_unicode();
    bytes.iter().map(|&byte| table[usize::from(byte)]).collect()
}

/// A vocabulary of the tokens `tokens` (each its bytes and its id) and of the added tokens
/// `added`, written to files and read as the engine reads them; with the merges that make each
/// token of its bytes, a character at a time from the left, where `merges` is asked.
fn vocabulary(tokens: &[(&[u8], u32)], added: &[(&str, u32)], merges: bool) -> Vocabulary {
    let folder = tempfile::tempdir().expect("a folder for the vocabulary");
    let vocab: BTreeMap<String, u32> = tokens
        .iter()
        .map(|&(bytes, id)| (written(bytes), id))
        .chain(added.iter().map(|&(token, id)| (token.to_owned(), id)))
        .collect();
    let added: BTreeMap<&str, u32> = added.iter().copied().collect();
    let mut lines = vec!["#version: 0.2".to_owned()];
    for &(bytes, _) in tokens {
        let characters: Vec<char> = written(bytes).chars().collect();
        for (split, character) in characters.iter().enumerate().skip(1) {
            let left: String = characters[..split].iter().collect();
            let line = format!("{left} {character}");
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    let vocab_path = folder.path().join("vocab.json");
    let added_path = folder.path().join("added_tokens.json");
    let merges_path = folder.path().join("merges.txt");
    std::fs::write(
        &vocab_path,
        serde_json::to_string(&vocab).expect("vocab.json"),
    )
    .expect("vocab.json is written");
    std::fs::write(
        &added_path,
        serde_json::to_string(&added).expect("added_tokens.json"),
    )
    .expect("added_tokens.json is written");
    std::fs::write(&merges_path, lines.join("\n")).expect("merges.txt is written");
    Vocabulary::read(
        &vocab_path,
        merges.then_some(merges_path.as_path()),
        Some(added_path.as_path()),
    )
    .expect("the vocabulary is read")
}

// Silero VAD.

/// Probabilities of `count` blocks: those of `speech` in its ranges of blocks, 0.1 elsewhere.
fn blocks_of(count: usize, speech: &[Blocks]) -> Vec<f32> {
    let mut probabilities = vec![0.1; count];
    for (range, probability) in speech {
        for block in range.clone() {
            probabilities[block] = *probability;
        }
    }
    probabilities
}

#[test]
fn silero_scores_each_block_after_the_context_and_with_the_state_of_the_one_before() {
    let samples: Vec<f32> = (0..1100).map(|at| at as f32 / 10_000.0).collect();
    let given: RefCell<Vec<Vec<Input>>> = RefCell::new(Vec::new());
    let run = |inputs: Vec<Input>| -> Ran {
        let calls = given.borrow().len();
        let (shape, state) = floats_of(&inputs[1]);
        assert_eq!(shape, [2, 1, 128]);
        assert_eq!(state, vec![calls as f32; 256]);
        assert_eq!(
            integers_of(&inputs[2]),
            ([].as_slice(), [16_000_i64].as_slice())
        );
        let next: Vec<f32> = state.iter().map(|value| value + 1.0).collect();
        given.borrow_mut().push(inputs);
        Ok(vec![
            output(&[1, 1], vec![calls as f32 / 10.0]),
            output(&[2, 1, 128], next),
        ])
    };
    let mut told = Vec::new();
    let mut tell = |share: f64| told.push(share);
    let probabilities = silero::probabilities(&samples, &run, &Cancel::new(), &mut tell)
        .expect("the probabilities");
    assert_eq!(probabilities, [0.0, 0.1, 0.2]);
    assert_eq!(told.last().copied(), Some(1.0));
    let given = given.into_inner();
    let inputs: Vec<&[f32]> = given.iter().map(|inputs| floats_of(&inputs[0]).1).collect();
    assert_eq!(inputs.len(), 3);
    // The first block after 64 zeros, each later one after the last 64 samples of the one
    // before, and the last padded with zeros.
    assert_eq!(inputs[0][..64], [0.0; 64]);
    assert_eq!(inputs[0][64..], samples[..512]);
    assert_eq!(inputs[1][..64], samples[448..512]);
    assert_eq!(inputs[1][64..], samples[512..1024]);
    assert_eq!(inputs[2][..64], samples[960..1024]);
    assert_eq!(inputs[2][64..140], samples[1024..1100]);
    assert_eq!(inputs[2][140..], [0.0; 436]);
}

#[test]
fn silero_scores_nothing_once_cancelled() {
    let run = |_: Vec<Input>| -> Ran { panic!("no block is scored") };
    let cancel = Cancel::new();
    cancel.cancel();
    assert_eq!(
        silero::probabilities(&[0.0; 1024], &run, &cancel, &mut |_| ()),
        Err(InferError::Cancelled)
    );
}

#[test]
fn vad_segments_at_the_defaults_leave_out_short_speech_bridge_short_silence_and_are_padded() {
    // Speech of 31 blocks; of 5 (160 ms, left out); of 51 with a silence of 2 blocks (64 ms) and
    // 3 blocks between the thresholds within it; and to the end of the sound.
    let probabilities = blocks_of(
        200,
        &[
            (10..=40, 0.9),
            (60..=64, 0.9),
            (80..=100, 0.9),
            (103..=130, 0.9),
            (131..=133, 0.4),
            (150..=199, 0.9),
        ],
    );
    let segments = silero::segments(&probabilities, &VadOptions::default(), 102_000);
    assert_eq!(segments, [4640..21_472, 40_480..69_088, 76_320..102_000]);
}

#[test]
fn vad_segments_nearer_than_twice_the_pad_are_widened_by_half_the_gap() {
    let options = VadOptions {
        pad_ms: 100,
        ..VadOptions::default()
    };
    let probabilities = blocks_of(30, &[(0..=9, 0.9), (15..=29, 0.9)]);
    assert_eq!(
        silero::segments(&probabilities, &options, 30 * 512),
        [0..6400, 6400..15_360]
    );
}

#[test]
fn chunks_of_30_seconds_are_cut_at_the_longest_pause_and_long_speech_in_equal_parts() {
    let most = 30 * 16_000;
    assert_eq!(
        silero::chunks(
            &[
                0..100_000,
                150_000..300_000,
                320_000..470_000,
                600_000..700_000
            ],
            most
        ),
        [0..470_000, 600_000..700_000]
    );
    assert_eq!(
        silero::chunks(std::slice::from_ref(&(0..1_000_000)), most),
        [0..333_333, 333_333..666_666, 666_666..1_000_000]
    );
    assert_eq!(
        silero::chunks(&[0..1000, 5000..9000], most),
        std::slice::from_ref(&(0..9000))
    );
    assert_eq!(silero::chunks(&[], most), [] as [Range<usize>; 0]);
}

// Whisper.

/// Whisper's special tokens, as its `added_tokens.json` names them.
const WHISPER_ADDED: [(&str, u32); 8] = [
    ("<|endoftext|>", 50_257),
    ("<|startoftranscript|>", 50_258),
    ("<|en|>", 50_259),
    ("<|zh|>", 50_260),
    ("<|translate|>", 50_359),
    ("<|transcribe|>", 50_360),
    ("<|nospeech|>", 50_363),
    ("<|notimestamps|>", 50_364),
];

/// A vocabulary of Whisper: ` Hello`, `,` and ` world`; `你好` cut between two tokens, `，` and
/// `世界`; and the special tokens.
fn whisper_vocabulary() -> Vocabulary {
    vocabulary(
        &[
            (b" Hello".as_slice(), 10),
            (b",".as_slice(), 11),
            (b" world".as_slice(), 12),
            ([0xE4_u8, 0xBD].as_slice(), 20),
            ([0xA0_u8, 0xE5, 0xA5, 0xBD].as_slice(), 21),
            ("，".as_bytes(), 22),
            ("世界".as_bytes(), 23),
        ],
        &WHISPER_ADDED,
        false,
    )
}

/// An encoding of Whisper of `positions` positions.
fn encoding(positions: usize) -> Vec<f32> {
    vec![0.5; positions * whisper::WIDTH]
}

/// Logits of Whisper, one row of its vocabulary for each of `peaks`: 0 but at the tokens of its
/// peak.
fn whisper_rows(peaks: impl Iterator<Item = Vec<(u32, f32)>>) -> Vec<f32> {
    let mut data = Vec::new();
    for peak in peaks {
        let mut row = vec![0.0; whisper::VOCAB];
        for (token, logit) in peak {
            row[token as usize] = logit;
        }
        data.extend(row);
    }
    data
}

/// A fake decoder of Whisper whose logits at each position given are those that `next` writes
/// after the token there.
fn speaking(next: Next) -> Fake {
    Fake::new(move |inputs, past| {
        let (shape, tokens) = integers_of(&inputs[0]);
        assert_eq!(shape, [1, tokens.len()]);
        let peaks = tokens
            .iter()
            .enumerate()
            .map(|(row, &token)| next(token, past + row as i64));
        vec![output(
            &[1, tokens.len(), whisper::VOCAB],
            whisper_rows(peaks),
        )]
    })
}

/// After the prompt: the end of text, a blank and `100`, in that order of logits; then `101`,
/// `102` and the end of text.
fn counting(token: i64, _: i64) -> Vec<(u32, f32)> {
    match token {
        50_364 => vec![(50_257, 50.0), (220, 40.0), (100, 30.0)],
        100 => vec![(101, 30.0)],
        101 => vec![(102, 30.0)],
        _ => vec![(50_257, 30.0)],
    }
}

/// `5` until the cache holds 43 positions, then the end of text: 40 tokens of `5`.
fn repeating(_: i64, at: i64) -> Vec<(u32, f32)> {
    if at < 43 {
        vec![(5, 60.0)]
    } else {
        vec![(50_257, 60.0)]
    }
}

/// The cross attentions of the four layers of Whisper's decoder over `rows` positions: in the
/// alignment heads, the row `first + k` attends to the columns `bands[k]..bands[k + 1]` alone;
/// every other row, and every row of the other heads, to the columns up to the last of `bands`
/// alike.
fn cross_attentions(rows: usize, first: usize, bands: &[usize]) -> Vec<Output> {
    let positions = bands.last().copied().unwrap_or(1);
    (0..whisper::LAYERS)
        .map(|layer| {
            let mut data = vec![0.0_f32; whisper::HEADS * rows * whisper::POSITIONS];
            for head in 0..whisper::HEADS {
                let aligned = whisper::ALIGNMENT_HEADS.contains(&[layer, head]);
                for row in 0..rows {
                    let start = (head * rows + row) * whisper::POSITIONS;
                    let band = row
                        .checked_sub(first)
                        .filter(|&k| aligned && k + 1 < bands.len());
                    let (from, to) = band.map_or((0, positions), |k| (bands[k], bands[k + 1]));
                    data[start + from..start + to].fill(1.0 / (to - from) as f32);
                }
            }
            output(&[1, whisper::HEADS, rows, whisper::POSITIONS], data)
        })
        .collect()
}

/// A fake decoder of Whisper for the times of `tokens` (a prompt of four, the text, the end of
/// text), given whole at one first step: at each position the logit of the token after it leads
/// by 20, and the alignment heads give the row of each token of text and of the end the columns
/// of its band ([`cross_attentions`]).
fn attending(tokens: &[u32], bands: &[usize]) -> Fake {
    let tokens = tokens.to_vec();
    let bands = bands.to_vec();
    Fake::new(move |inputs, _| {
        let (shape, given) = integers_of(&inputs[0]);
        let rows = given.len();
        assert_eq!(shape, [1, rows]);
        assert_eq!(booleans_of(&inputs[2]).1, [false]);
        let peaks = (0..rows).map(|row| {
            tokens
                .get(row + 1)
                .map_or_else(Vec::new, |&next| vec![(next, 20.0)])
        });
        let mut outputs = vec![output(&[1, rows, whisper::VOCAB], whisper_rows(peaks))];
        outputs.extend(cross_attentions(rows, 3, &bands));
        outputs
    })
}

/// Asserts that the times of `timed` are `expected`, each within the bound of the table.
fn assert_times(timed: &[Timed], expected: &[(f32, f32)]) {
    assert_eq!(timed.len(), expected.len(), "{timed:?}");
    for (word, &(start, end)) in timed.iter().zip(expected) {
        assert!(
            (word.start_s - start).abs() < 1e-5 && (word.end_s - end).abs() < 1e-5,
            "{word:?} against {start} to {end}"
        );
    }
}

#[test]
fn whisper_prompts_a_transcription_in_the_language_asked_without_timestamps() {
    let vocabulary = whisper_vocabulary();
    assert_eq!(
        whisper::SPECIAL,
        Special {
            sot: 50_258,
            eot: 50_257,
            transcribe: 50_360,
            no_timestamps: 50_364,
            no_speech: 50_363,
        }
    );
    assert_eq!(whisper::language_token("zh", &vocabulary), Some(50_260));
    assert_eq!(whisper::language_token("en", &vocabulary), Some(50_259));
    assert_eq!(whisper::language_token("xx", &vocabulary), None);
    // `<|transcribe|>` is a token of the vocabulary, but not of a language.
    assert_eq!(whisper::language_token("transcribe", &vocabulary), None);
    assert_eq!(whisper::prompt(50_260), [50_258, 50_260, 50_360, 50_364]);
}

#[test]
fn whisper_encodes_a_window_of_30_seconds_of_mel() {
    let mel = vec![0.25; 128 * whisper::FRAMES];
    let run = |inputs: Vec<Input>| -> Ran {
        assert_eq!(floats_of(&inputs[0]).0, [1, 128, whisper::FRAMES]);
        Ok(vec![output(
            &[1, whisper::POSITIONS, whisper::WIDTH],
            vec![1.0; whisper::POSITIONS * whisper::WIDTH],
        )])
    };
    let encoded = whisper::encode(&mel, &run).expect("an encoding");
    assert_eq!(encoded.len(), whisper::POSITIONS * whisper::WIDTH);
    assert!(matches!(
        whisper::encode(&mel[..128], &run),
        Err(InferError::Run(_))
    ));
}

#[test]
fn the_language_detected_is_the_likeliest_of_the_languages_alone() {
    let vocabulary = whisper_vocabulary();
    let mut fake = Fake::new(|inputs, _| {
        assert_eq!(
            integers_of(&inputs[0]),
            ([1_usize, 1].as_slice(), [50_258_i64].as_slice())
        );
        assert_eq!(floats_of(&inputs[1]).0, [1, 2, whisper::WIDTH]);
        assert_eq!(booleans_of(&inputs[2]).1, [false]);
        let peaks = vec![(50_259, 1.0), (50_260, 3.0), (7, 10.0)];
        vec![output(
            &[1, 1, whisper::VOCAB],
            whisper_rows(std::iter::once(peaks)),
        )]
    });
    let (language, share) =
        whisper::detect_language(&encoding(2), &mut fake, &vocabulary, &Cancel::new())
            .expect("a language");
    assert_eq!(language, "zh");
    let expected = 3.0_f32.exp() / (1.0_f32.exp() + 3.0_f32.exp());
    assert!(
        (share - expected).abs() < 1e-5,
        "{share} against {expected}"
    );
    assert_eq!(fake.steps.len(), 1);
    assert_eq!(fake.length(), 0);
}

#[test]
fn greedy_decoding_keeps_its_first_result_and_begins_with_neither_the_end_of_text_nor_a_blank() {
    let mut fake = speaking(counting);
    let prompt = whisper::prompt(50_259);
    let decoded =
        whisper::decode(&encoding(2), &prompt, &mut fake, &Cancel::new()).expect("a decoding");
    assert_eq!(decoded.text(), [100, 101, 102]);
    assert_eq!(
        decoded.tokens,
        [50_258, 50_259, 50_360, 50_364, 100, 101, 102, 50_257]
    );
    assert_eq!(decoded.temperature, 0.0);
    assert!(decoded.avg_logprob.abs() < 1e-3, "{}", decoded.avg_logprob);
    assert!(decoded.is_kept());
    assert_eq!(fake.resets, 1);
    // A first step over the prompt that fills the cache of the cross attention, then one step
    // a token from the cache.
    assert_eq!(fake.steps.len(), 4);
    assert_eq!(integers_of(&fake.steps[0][0]).0, [1, 4]);
    assert_eq!(floats_of(&fake.steps[0][1]).0, [1, 2, whisper::WIDTH]);
    assert_eq!(booleans_of(&fake.steps[0][2]).1, [false]);
    assert_eq!(integers_of(&fake.steps[1][0]).1, [100]);
    assert_eq!(booleans_of(&fake.steps[1][2]).1, [true]);
    assert_eq!(integers_of(&fake.steps[3][0]).1, [102]);
}

#[test]
fn a_decoding_that_repeats_itself_falls_back_through_every_temperature_the_same_each_time() {
    let decode = || {
        let mut fake = speaking(repeating);
        let decoded = whisper::decode(
            &encoding(2),
            &whisper::prompt(50_259),
            &mut fake,
            &Cancel::new(),
        )
        .expect("a decoding");
        (decoded, fake.resets)
    };
    let (first, resets) = decode();
    let (again, _) = decode();
    assert_eq!(first, again);
    assert_eq!(resets, whisper::TEMPERATURES.len());
    assert_eq!(first.temperature, 1.0);
    assert_eq!(first.text(), vec![5; 40]);
    assert!(
        first.compression > whisper::COMPRESSION_MOST,
        "{}",
        first.compression
    );
    assert!(!first.is_kept());
}

#[test]
fn a_decoding_is_kept_where_it_neither_repeats_itself_nor_is_unsure_or_where_it_hears_no_speech() {
    let decoded = |compression: f32, avg_logprob: f32, no_speech: f32| Decoded {
        tokens: Vec::new(),
        avg_logprob,
        compression,
        no_speech,
        temperature: 0.0,
    };
    assert!(decoded(1.0, -0.5, 0.1).is_kept());
    assert!(!decoded(2.0, -0.5, 0.1).is_kept());
    assert!(!decoded(1.0, -1.5, 0.1).is_kept());
    assert!(decoded(2.0, -1.5, 0.9).is_kept());
    assert!(!decoded(2.0, -0.5, 0.9).is_kept());
    assert!(decoded(1.0, -1.5, 0.9).is_silence());
    assert!(!decoded(1.0, -0.5, 0.9).is_silence());
}

#[test]
fn the_words_of_spaced_text_are_timed_by_dtw_over_the_alignment_heads_punctuation_joined() {
    let vocabulary = whisper_vocabulary();
    let tokens = [50_258, 50_259, 50_360, 50_364, 10, 11, 12, 50_257];
    // ` Hello` from 0 to 0.6 s, `,` to 0.8 s, ` world` to 1.4 s, the end to 2 s.
    let mut fake = attending(&tokens, &[0, 30, 40, 70, 100]);
    let timed = whisper::timings(
        &encoding(2),
        &tokens,
        200,
        &mut fake,
        &vocabulary,
        &Cancel::new(),
    )
    .expect("the times");
    let words: Vec<(&str, bool)> = timed
        .iter()
        .map(|word| (word.text.as_str(), word.joined))
        .collect();
    assert_eq!(words, [("Hello,", false), ("world", false)]);
    assert_times(&timed, &[(0.0, 0.6), (0.8, 1.4)]);
    for word in &timed {
        assert!(word.probability >= 0.999, "{word:?}");
    }
    assert_eq!(fake.steps.len(), 1);
    assert_eq!(integers_of(&fake.steps[0][0]).1, tokens.map(i64::from));
}

#[test]
fn cjk_words_are_split_by_character_and_a_character_cut_between_tokens_is_kept_whole() {
    let vocabulary = whisper_vocabulary();
    let tokens = [50_258, 50_260, 50_360, 50_364, 20, 21, 22, 23, 50_257];
    // `你` cut between 20 and 21 (from 0 and 0.2 s), `，` from 0.6 s, `世界` from 0.7 s to 1.5 s.
    let mut fake = attending(&tokens, &[0, 10, 30, 35, 75, 100]);
    let timed = whisper::timings(
        &encoding(2),
        &tokens,
        200,
        &mut fake,
        &vocabulary,
        &Cancel::new(),
    )
    .expect("the times");
    let words: Vec<(&str, bool)> = timed
        .iter()
        .map(|word| (word.text.as_str(), word.joined))
        .collect();
    assert_eq!(
        words,
        [("你", true), ("好，", true), ("世", true), ("界", true)]
    );
    assert_times(&timed, &[(0.0, 0.3), (0.3, 0.6), (0.7, 1.1), (1.1, 1.5)]);
}

#[test]
fn a_decoding_of_no_text_has_no_words_and_takes_no_step() {
    let vocabulary = whisper_vocabulary();
    let mut fake = Fake::new(|_, _| panic!("no step is taken"));
    let timed = whisper::timings(
        &encoding(2),
        &[50_258, 50_259, 50_360, 50_364, 50_257],
        200,
        &mut fake,
        &vocabulary,
        &Cancel::new(),
    )
    .expect("no times");
    assert_eq!(timed, [] as [Timed; 0]);
}

// Qwen3-ASR.

/// A `config.json` of Qwen3-ASR as the export of `OpenVoiceOS` writes it, with the ids of §8.4,
/// and keys that the engine does not read.
const QWEN_CONFIG: &str = r#"{
    "model_type": "speech-llm",
    "features_size": 128,
    "preprocessor": "whisper128",
    "hidden_size": 1024,
    "num_layers": 28,
    "num_key_value_heads": 8,
    "head_dim": 128,
    "n_window": 50,
    "n_window_infer": 800,
    "frames_per_chunk": 13,
    "eos_token_ids": [151643, 151645],
    "max_sequence_length": 512,
    "prompt_prefix_ids": [151644, 8948, 198, 151645, 198, 151644, 872, 198, 151669],
    "prompt_suffix_ids": [151670, 151645, 198, 151644, 77091, 198],
    "language_prompt_ids": {
        "": [151644, 8948, 198, 151645, 198, 151644, 872, 198, 151669],
        "Chinese": [151644, 8948, 198, 44923, 151645, 198, 151644, 872, 198, 151669],
        "English": [151644, 8948, 198, 22574, 151645, 198, 151644, 872, 198, 151669]
    },
    "source_model": "Qwen/Qwen3-ASR-0.6B-hf",
    "text_start_token_id": 151704
}"#;

/// The prefix of [`QWEN_CONFIG`] where no language is asked.
const PREFIX: [u32; 9] = [151_644, 8948, 198, 151_645, 198, 151_644, 872, 198, 151_669];

/// Its prefix where Chinese is asked.
const CHINESE: [u32; 10] = [
    151_644, 8948, 198, 44_923, 151_645, 198, 151_644, 872, 198, 151_669,
];

/// Its suffix.
const SUFFIX: [u32; 6] = [151_670, 151_645, 198, 151_644, 77_091, 198];

/// The prompt of [`QWEN_CONFIG`], at most `most` ids written.
fn qwen_prompt(most: usize) -> Prompt {
    Prompt {
        prefix: PREFIX.to_vec(),
        suffix: SUFFIX.to_vec(),
        languages: BTreeMap::from([("Chinese".to_owned(), CHINESE.to_vec())]),
        eos: vec![151_643, 151_645],
        text_start: 151_704,
        most,
    }
}

/// A vocabulary of Qwen3-ASR of the words that the fakes write, and its special tokens.
fn qwen_vocabulary() -> Vocabulary {
    vocabulary(
        &[
            (b"language".as_slice(), 11_528),
            (b" Chinese".as_slice(), 8453),
            (b" None".as_slice(), 2240),
            (b"Hi".as_slice(), 13_048),
            (b" there".as_slice(), 1052),
        ],
        &[
            ("<|endoftext|>", 151_643),
            ("<|im_end|>", 151_645),
            ("<asr_text>", 151_704),
        ],
        false,
    )
}

/// A fake embedding graph of Qwen3-ASR: each id's embedding is its id, all along; the ids of
/// each call kept in `calls`.
fn embedding_ids(calls: &RefCell<Vec<Vec<i64>>>) -> impl Fn(Vec<Input>) -> Ran + '_ {
    move |inputs: Vec<Input>| -> Ran {
        let (shape, ids) = integers_of(&inputs[0]);
        assert_eq!(shape, [1, ids.len()]);
        calls.borrow_mut().push(ids.to_vec());
        let data = ids
            .iter()
            .flat_map(|&id| std::iter::repeat_n(id as f32, qwen3_asr::HIDDEN))
            .collect();
        Ok(vec![output(&[1, ids.len(), qwen3_asr::HIDDEN], data)])
    }
}

/// A fake decoder of Qwen3-ASR that writes `script`, an id a step: the logits of the last
/// position given at each step lead at its id.
fn writing(script: &[u32]) -> Fake {
    let script = script.to_vec();
    let mut step = 0;
    Fake::new(move |inputs, _| {
        let rows = floats_of(&inputs[0]).0[1];
        let mut data = vec![0.0; rows * qwen3_asr::VOCAB];
        data[(rows - 1) * qwen3_asr::VOCAB + script[step] as usize] = 1.0;
        step += 1;
        vec![output(&[1, rows, qwen3_asr::VOCAB], data)]
    })
}

#[test]
fn the_prompt_of_qwen3_asr_is_read_of_its_config() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("config.json");
    std::fs::write(&path, QWEN_CONFIG).expect("config.json is written");
    let prompt = Prompt::read(&path).expect("the prompt");
    assert_eq!(prompt.prefix, PREFIX);
    assert_eq!(prompt.suffix, SUFFIX);
    assert_eq!(prompt.eos, [151_643, 151_645]);
    assert_eq!(prompt.text_start, 151_704);
    assert_eq!(prompt.most, 512);
    let names: Vec<&str> = prompt.languages.keys().map(String::as_str).collect();
    assert_eq!(names, ["Chinese", "English"]);
    assert_eq!(prompt.languages["Chinese"], CHINESE);
}

#[test]
fn a_config_without_the_start_of_the_text_or_an_end_of_text_or_a_file_is_refused() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("config.json");
    std::fs::write(
        &path,
        r#"{"prompt_prefix_ids": [1], "prompt_suffix_ids": [2], "eos_token_ids": [3]}"#,
    )
    .expect("config.json is written");
    assert!(matches!(Prompt::read(&path), Err(InferError::Corrupt(_))));
    std::fs::write(
        &path,
        r#"{"prompt_prefix_ids": [1], "prompt_suffix_ids": [2], "eos_token_ids": [],
            "text_start_token_id": 4}"#,
    )
    .expect("config.json is written");
    assert!(matches!(Prompt::read(&path), Err(InferError::Corrupt(_))));
    std::fs::write(
        &path,
        r#"{"prompt_prefix_ids": [1], "prompt_suffix_ids": [2], "eos_token_ids": [3],
            "text_start_token_id": 4}"#,
    )
    .expect("config.json is written");
    let least = Prompt::read(&path).expect("the prompt");
    assert_eq!((least.most, least.languages.len()), (qwen3_asr::MOST, 0));
    assert!(matches!(
        Prompt::read(&folder.path().join("none.json")),
        Err(InferError::Io(_))
    ));
}

#[test]
fn the_names_of_the_languages_of_qwen3_asr_have_their_tags() {
    assert_eq!(qwen3_asr::tag_of("Chinese"), Some("zh"));
    assert_eq!(qwen3_asr::tag_of("cantonese"), Some("yue"));
    assert_eq!(qwen3_asr::tag_of("English"), Some("en"));
    assert_eq!(qwen3_asr::tag_of("zh"), Some("zh"));
    assert_eq!(qwen3_asr::tag_of("Klingon"), None);
}

#[test]
fn qwen3_asr_encodes_the_frames_of_a_mel_cut_to_them() {
    let mel: Vec<f32> = (0..128 * 120)
        .map(|at| ((at / 120) * 1000 + at % 120) as f32)
        .collect();
    let run = |inputs: Vec<Input>| -> Ran {
        let (shape, data) = floats_of(&inputs[0]);
        assert_eq!(shape, [1, 128, 100]);
        assert_eq!(
            (data[100 * 5 + 7], data[100 * 127 + 99]),
            (5007.0, 127_099.0)
        );
        Ok(vec![output(
            &[1, 13, qwen3_asr::HIDDEN],
            vec![0.5; 13 * qwen3_asr::HIDDEN],
        )])
    };
    let (embeddings, tokens) = qwen3_asr::encode(&mel, 100, &run).expect("the embeddings");
    assert_eq!((embeddings.len(), tokens), (13 * qwen3_asr::HIDDEN, 13));
}

#[test]
fn qwen3_asr_prefills_the_prompt_about_the_audio_and_splits_the_language_from_the_text() {
    let vocabulary = qwen_vocabulary();
    let calls = RefCell::new(Vec::new());
    let embed = embedding_ids(&calls);
    // `language Chinese<asr_text>Hi there`, then the end.
    let mut fake = writing(&[11_528, 8453, 151_704, 13_048, 1052, 151_645]);
    let audio = vec![-1.0; 3 * qwen3_asr::HIDDEN];
    let recognised = qwen3_asr::recognise(
        &audio,
        3,
        None,
        &qwen_prompt(512),
        &vocabulary,
        &embed,
        &mut fake,
        &Cancel::new(),
    )
    .expect("recognised");
    assert_eq!(
        recognised,
        Recognised {
            language: Some("zh".to_owned()),
            text_ids: vec![13_048, 1052],
        }
    );
    // One first step over the prefix, the audio and the suffix, then a step a token written.
    assert_eq!(fake.steps.len(), 6);
    let (shape, embeds) = floats_of(&fake.steps[0][0]);
    assert_eq!(shape, [1, 18, qwen3_asr::HIDDEN]);
    let firsts: Vec<f32> = embeds.iter().step_by(qwen3_asr::HIDDEN).copied().collect();
    let expected: Vec<f32> = PREFIX
        .iter()
        .map(|&id| id as f32)
        .chain([-1.0; 3])
        .chain(SUFFIX.iter().map(|&id| id as f32))
        .collect();
    assert_eq!(firsts, expected);
    assert_eq!(
        integers_of(&fake.steps[0][1]),
        ([1_usize, 18].as_slice(), [1_i64; 18].as_slice())
    );
    assert_eq!(
        integers_of(&fake.steps[0][2]).1,
        (0..18).collect::<Vec<i64>>()
    );
    assert_eq!(floats_of(&fake.steps[1][0]).1[0], 11_528.0);
    assert_eq!(integers_of(&fake.steps[1][1]).0, [1, 19]);
    assert_eq!(integers_of(&fake.steps[1][2]).1, [18]);
    assert_eq!(integers_of(&fake.steps[5][2]).1, [22]);
    assert_eq!(calls.borrow()[0], PREFIX.map(i64::from));
    assert_eq!(calls.borrow()[1], SUFFIX.map(i64::from));
}

#[test]
fn a_language_asked_by_its_tag_gives_its_prompt_and_is_the_language_recognised() {
    let vocabulary = qwen_vocabulary();
    let calls = RefCell::new(Vec::new());
    let embed = embedding_ids(&calls);
    let mut fake = writing(&[13_048, 151_643]);
    let recognised = qwen3_asr::recognise(
        &[0.0; qwen3_asr::HIDDEN],
        1,
        Some("zh"),
        &qwen_prompt(512),
        &vocabulary,
        &embed,
        &mut fake,
        &Cancel::new(),
    )
    .expect("recognised");
    assert_eq!(
        recognised,
        Recognised {
            language: Some("zh".to_owned()),
            text_ids: vec![13_048],
        }
    );
    assert_eq!(calls.borrow()[0], CHINESE.map(i64::from));
}

#[test]
fn no_language_is_recognised_where_the_model_names_none_and_the_most_ids_end_what_it_writes() {
    let vocabulary = qwen_vocabulary();
    let calls = RefCell::new(Vec::new());
    let embed = embedding_ids(&calls);
    let audio = [0.0; qwen3_asr::HIDDEN];
    // `language None<asr_text>`, then the end.
    let mut silent = writing(&[11_528, 2240, 151_704, 151_645]);
    let recognised = qwen3_asr::recognise(
        &audio,
        1,
        None,
        &qwen_prompt(512),
        &vocabulary,
        &embed,
        &mut silent,
        &Cancel::new(),
    )
    .expect("recognised");
    assert_eq!(
        recognised,
        Recognised {
            language: None,
            text_ids: Vec::new(),
        }
    );
    // No `<asr_text>` and no end: the text is all that it wrote, up to the most.
    let mut endless = writing(&[13_048, 1052, 13_048, 1052]);
    let recognised = qwen3_asr::recognise(
        &audio,
        1,
        None,
        &qwen_prompt(2),
        &vocabulary,
        &embed,
        &mut endless,
        &Cancel::new(),
    )
    .expect("recognised");
    assert_eq!(
        recognised,
        Recognised {
            language: None,
            text_ids: vec![13_048, 1052],
        }
    );
    assert_eq!(endless.steps.len(), 2);
}

// The Qwen3 forced aligner.

#[test]
fn the_audio_tokens_of_the_aligner_are_13_a_window_and_those_of_the_rest() {
    let counted: Vec<usize> = [0, 1, 50, 99, 100, 150, 1000]
        .into_iter()
        .map(qwen3_aligner::audio_tokens)
        .collect();
    assert_eq!(counted, [0, 1, 7, 13, 13, 20, 130]);
}

/// The text, the aligned text and the joining of each of `units`.
fn seen(units: &[qwen3_aligner::Unit]) -> Vec<(&str, &str, bool)> {
    units
        .iter()
        .map(|unit| (unit.text.as_str(), unit.aligned.as_str(), unit.joined))
        .collect()
}

#[test]
fn units_split_chinese_by_character_and_english_by_spaces_keeping_apostrophes_and_punctuation() {
    let mixed = qwen3_aligner::units("我说 I don’t know，好吧。Rock'n'roll!");
    assert_eq!(
        seen(&mixed),
        [
            ("我", "我", true),
            ("说", "说", true),
            ("I", "I", false),
            ("don’t", "don't", false),
            ("know，", "know", false),
            ("好", "好", true),
            ("吧", "吧", true),
            ("。", "", true),
            ("Rock'n'roll!", "Rock'n'roll", true),
        ]
    );
    let korean = qwen3_aligner::units("안녕하세요, 여러분!");
    assert_eq!(
        seen(&korean),
        [
            ("안녕하세요,", "안녕하세요", false),
            ("여러분!", "여러분", false)
        ]
    );
    let japanese = qwen3_aligner::units("東京タワーへ。");
    assert_eq!(
        seen(&japanese),
        [
            ("東", "東", true),
            ("京", "京", true),
            ("タ", "タ", true),
            ("ワ", "ワ", true),
            ("ー", "ー", true),
            ("へ", "へ", true),
            ("。", "", true),
        ]
    );
    let french = qwen3_aligner::units("« Bonjour »");
    assert_eq!(
        seen(&french),
        [
            ("«", "", false),
            ("Bonjour", "Bonjour", false),
            ("»", "", false)
        ]
    );
}

#[test]
fn the_aligner_times_each_unit_by_its_timestamps_and_repairs_a_time_that_runs_back() {
    let vocabulary = vocabulary(
        &[
            ("你".as_bytes(), 1),
            ("好".as_bytes(), 2),
            (b"don".as_slice(), 3),
            (b"'t".as_slice(), 4),
            (b"stop".as_slice(), 5),
        ],
        &[],
        true,
    );
    let units = qwen3_aligner::units("你好, don't stop");
    let mel = vec![0.0; 128 * 150];
    // The class at each timestamp in turn: 你 2 to 5, 好 5 to 9, don't 12 to 8 (back), stop 14
    // to 20.
    let classes = [2, 5, 5, 9, 12, 8, 14, 20];
    let given: RefCell<Vec<Vec<i64>>> = RefCell::new(Vec::new());
    let run = |inputs: Vec<Input>| -> Ran {
        let (shape, ids) = integers_of(&inputs[0]);
        let length = ids.len();
        assert_eq!(shape, [1, length]);
        assert_eq!(integers_of(&inputs[1]).1, vec![1; length]);
        assert_eq!(floats_of(&inputs[2]).0, [1, 128, 150]);
        assert_eq!(
            integers_of(&inputs[3]),
            ([1_usize, 150].as_slice(), [1_i64; 150].as_slice())
        );
        let mut logits = vec![0.0; length * 64];
        let stamps = ids
            .iter()
            .enumerate()
            .filter(|&(_, &id)| id == i64::from(TIMESTAMP));
        for ((at, _), &class) in stamps.zip(&classes) {
            logits[at * 64 + class] = 1.0;
        }
        given.borrow_mut().push(ids.to_vec());
        Ok(vec![output(&[1, length, 64], logits)])
    };
    let times = qwen3_aligner::align(&mel, 150, &units, &vocabulary, &run).expect("the times");
    let stamp = i64::from(TIMESTAMP);
    let mut expected_ids = vec![i64::from(AUDIO_START)];
    expected_ids.extend([i64::from(AUDIO_PAD); 20]);
    expected_ids.push(i64::from(AUDIO_END));
    // 你, 好, don and 't, stop: each unit's ids and two timestamps; `,` is not given.
    expected_ids.extend([
        1, stamp, stamp, 2, stamp, stamp, 3, 4, stamp, stamp, 5, stamp, stamp,
    ]);
    assert_eq!(given.borrow()[0], expected_ids);
    // `,` has nothing to align and takes the times of `好`; don't's end, before its start, is
    // its start.
    let expected = [
        (0.16, 0.40),
        (0.40, 0.72),
        (0.40, 0.72),
        (0.96, 0.96),
        (1.12, 1.60),
    ];
    assert_eq!(times.len(), expected.len());
    for (&(start, end), &(want_start, want_end)) in times.iter().zip(&expected) {
        assert!(
            (start - want_start).abs() < 1e-9 && (end - want_end).abs() < 1e-9,
            "{times:?}"
        );
    }
}

#[test]
fn a_time_that_runs_back_takes_its_nearer_neighbour_or_the_line_between_them() {
    // One alone: the one before, as near as the one after.
    assert_eq!(
        qwen3_aligner::repaired(&[100.0, 200.0, 900.0, 300.0, 400.0]),
        [100.0, 200.0, 200.0, 300.0, 400.0]
    );
    // Two: each its nearer.
    assert_eq!(
        qwen3_aligner::repaired(&[100.0, 900.0, 950.0, 200.0, 300.0, 400.0]),
        [100.0, 100.0, 200.0, 200.0, 300.0, 400.0]
    );
    // Three: the line between the two about them.
    assert_eq!(
        qwen3_aligner::repaired(&[100.0, 200.0, 300.0, 10.0, 20.0, 30.0, 400.0, 500.0, 600.0]),
        [100.0, 200.0, 300.0, 325.0, 350.0, 375.0, 400.0, 500.0, 600.0]
    );
    // At the start: the only neighbour.
    assert_eq!(
        qwen3_aligner::repaired(&[500.0, 100.0, 200.0]),
        [100.0, 100.0, 200.0]
    );
    assert_eq!(qwen3_aligner::repaired(&[]), [] as [f64; 0]);
}

// CAM++.

#[test]
fn a_voice_print_of_cam_plus_plus_is_made_of_length_1() {
    let fbank = vec![0.5; 150 * 80 + 80];
    let run = |inputs: Vec<Input>| -> Ran {
        assert_eq!(floats_of(&inputs[0]).0, [1, 150, 80]);
        let mut print = vec![0.0; 192];
        print[0] = 3.0;
        print[1] = 4.0;
        Ok(vec![output(&[1, 192], print)])
    };
    let print = campplus::embedding(&fbank, 150, &run).expect("a voice print");
    assert_eq!(print.len(), campplus::DIMENSION);
    assert!((print[0] - 0.6).abs() < 1e-6 && (print[1] - 0.8).abs() < 1e-6);
    let length = print.iter().map(|value| value * value).sum::<f32>().sqrt();
    assert!((length - 1.0).abs() < 1e-6, "{length}");
    let silent = |_: Vec<Input>| -> Ran { Ok(vec![output(&[1, 192], vec![0.0; 192])]) };
    assert!(matches!(
        campplus::embedding(&fbank, 150, &silent),
        Err(InferError::Run(_))
    ));
    assert!(matches!(
        campplus::embedding(&fbank, 0, &run),
        Err(InferError::Run(_))
    ));
}
