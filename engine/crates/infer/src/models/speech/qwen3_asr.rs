//! Qwen3-ASR 0.6B (`qwen3_asr_06b`, §8.2 and §8.4 of the video spec): its audio encoder over the
//! log-mel of a chunk, and the greedy decoding of its language model over the prompt that its
//! `config.json` gives, as the ONNX export of `OpenVoiceOS` runs them (three graphs: `encoder`,
//! `embed` and `decoder`) and as the official `parse_asr_output` reads what the model writes
//! (Apache-2.0; read, not copied).
//!
//! - The encoder takes `input_features` [1, 128, frames] (Whisper's mel of 128 bins, "whisper128")
//!   and gives `audio_embeds` [1, tokens, 1024]: the sound already in the embeddings of the
//!   language model, about 13 tokens a second.
//! - The embedding graph takes `input_ids` [1, n] and gives `inputs_embeds` [1, n, 1024].
//! - The decoder, run by a [`Step`] that keeps its cache of 28 layers, takes `inputs_embeds`
//!   [1, n, 1024], `attention_mask` [1, past + n] (ones) and `position_ids` [1, n] (counted on
//!   from the length of the cache), and gives `logits` [1, n, 151936].
//!
//! The model writes `language Chinese` (the name of the language that it hears, or `None` where
//! it hears none), then `<asr_text>` (the config's `text_start_token_id`), then the text, then
//! an end of text: [`recognise`] splits what it wrote at the first `<asr_text>`.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use super::{argmax, ids, mel_columns, mel_cut, rows_of, MELS};
use crate::decode::Step;
use crate::models::{broken, floats, Run};
use crate::tensor::{Input, Output};
use crate::text::bpe::Vocabulary;
use crate::{Cancel, InferError};

/// The width of an embedding of the language model (its hidden size).
pub const HIDDEN: usize = 1024;

/// The tokens that the decoder scores.
pub const VOCAB: usize = 151_936;

/// The most tokens that the model writes for one chunk, where its config does not say.
pub const MOST: usize = 512;

/// What the model writes before the name of the language that it hears, as `parse_asr_output`
/// reads it (in any case).
const LANGUAGE_SAID: &str = "language ";

/// What it writes where it hears no language, as `parse_asr_output` reads it (lower case).
const NO_LANGUAGE: &str = "language none";

/// The names of the languages that Qwen3-ASR knows (those of its `language_prompt_ids`, as its
/// `SUPPORTED_LANGUAGES` lists them) and their short tags (BCP 47).
const TAGS: [(&str, &str); 30] = [
    ("Arabic", "ar"),
    ("Cantonese", "yue"),
    ("Chinese", "zh"),
    ("Czech", "cs"),
    ("Danish", "da"),
    ("Dutch", "nl"),
    ("English", "en"),
    ("Filipino", "fil"),
    ("Finnish", "fi"),
    ("French", "fr"),
    ("German", "de"),
    ("Greek", "el"),
    ("Hindi", "hi"),
    ("Hungarian", "hu"),
    ("Indonesian", "id"),
    ("Italian", "it"),
    ("Japanese", "ja"),
    ("Korean", "ko"),
    ("Macedonian", "mk"),
    ("Malay", "ms"),
    ("Persian", "fa"),
    ("Polish", "pl"),
    ("Portuguese", "pt"),
    ("Romanian", "ro"),
    ("Russian", "ru"),
    ("Spanish", "es"),
    ("Swedish", "sv"),
    ("Thai", "th"),
    ("Turkish", "tr"),
    ("Vietnamese", "vi"),
];

/// The prompt of the model as its `config.json` gives it: the ids before the audio embeddings
/// and after them, the ids that end what it writes, the id after which its text comes, and the
/// most that it writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// The ids before the audio where no language is asked: the system's turn and the user's up
    /// to `<|audio_start|>` (`prompt_prefix_ids`).
    pub prefix: Vec<u32>,
    /// The ids after the audio: `<|audio_end|>`, the end of the user's turn and the start of the
    /// assistant's (`prompt_suffix_ids`).
    pub suffix: Vec<u32>,
    /// The ids before the audio where a language is asked, by the names of the config
    /// (`Chinese`); the config's default (its empty name) is [`Prompt::prefix`] and not here.
    pub languages: BTreeMap<String, Vec<u32>>,
    /// The ids that end what the model writes (`eos_token_ids`).
    pub eos: Vec<u32>,
    /// The id after which the text comes (`<asr_text>`, `text_start_token_id`, 151704).
    pub text_start: u32,
    /// The most ids that the model writes for one chunk (`max_sequence_length`).
    pub most: usize,
}

/// What `config.json` holds of the prompt. Its other keys (the sizes of the model, the mel) are
/// not read, and are allowed: the file is the export's, not the engine's.
#[derive(Deserialize)]
struct Config {
    prompt_prefix_ids: Vec<u32>,
    prompt_suffix_ids: Vec<u32>,
    #[serde(default)]
    language_prompt_ids: BTreeMap<String, Vec<u32>>,
    eos_token_ids: Vec<u32>,
    text_start_token_id: u32,
    #[serde(default = "most_by_default")]
    max_sequence_length: usize,
}

/// [`MOST`], where the config does not say.
fn most_by_default() -> usize {
    MOST
}

impl Prompt {
    /// The prompt of the model's `config.json` at `config`.
    ///
    /// # Errors
    /// [`InferError::Io`] where the file cannot be read; [`InferError::Corrupt`] where it is not
    /// JSON, lacks one of the ids of the prompt, names no end of text or allows no token.
    pub fn read(config: &Path) -> Result<Prompt, InferError> {
        let text = std::fs::read_to_string(config)
            .map_err(|error| InferError::Io(format!("{}: {error}", config.display())))?;
        Prompt::parse(&text)
    }

    /// The prompt of the text of a `config.json`, as [`Prompt::read`] reads it.
    fn parse(text: &str) -> Result<Prompt, InferError> {
        let config: Config = serde_json::from_str(text).map_err(|error| corrupt(&error))?;
        if config.eos_token_ids.is_empty() {
            return Err(corrupt(&"it names no end of text"));
        }
        if config.max_sequence_length == 0 {
            return Err(corrupt(&"its max_sequence_length is 0"));
        }
        let mut languages = config.language_prompt_ids;
        languages.remove("");
        Ok(Prompt {
            prefix: config.prompt_prefix_ids,
            suffix: config.prompt_suffix_ids,
            languages,
            eos: config.eos_token_ids,
            text_start: config.text_start_token_id,
            most: config.max_sequence_length,
        })
    }
}

/// A `config.json` of Qwen3-ASR that does not hold what it should, and why.
fn corrupt(why: &dyn std::fmt::Display) -> InferError {
    InferError::Corrupt(format!("config.json of Qwen3-ASR ({why})"))
}

/// The short tag (BCP 47) of a language of Qwen3-ASR by its name in `language_prompt_ids`
/// (`Chinese` is `zh`, `Cantonese` is `yue`), in any case; a tag is its own (`zh` is `zh`).
#[must_use]
pub fn tag_of(name: &str) -> Option<&'static str> {
    let name = name.trim();
    TAGS.iter()
        .find(|(full, tag)| full.eq_ignore_ascii_case(name) || tag.eq_ignore_ascii_case(name))
        .map(|&(_, tag)| tag)
}

/// The audio embeddings of a chunk's mel (`[128][frames]` of Whisper's log-mel; a mel of more
/// columns is cut to `frames`): `[tokens][1024]`, and how many tokens.
///
/// # Errors
/// What the run gives; a failed run where the mel does not hold `frames` frames or the run gives
/// no embeddings.
pub fn encode(mel: &[f32], frames: usize, run: Run<'_>) -> Result<(Vec<f32>, usize), InferError> {
    let columns = mel_columns(mel, frames, "the encoder of Qwen3-ASR")?;
    let outputs = run(vec![Input::F32 {
        shape: vec![1, MELS, frames],
        data: mel_cut(mel, columns, frames),
    }])?;
    let embeddings = rows_of(&outputs, HIDDEN, "the audio embeddings of Qwen3-ASR")?;
    Ok((embeddings.to_vec(), embeddings.len() / HIDDEN))
}

/// What the model wrote of a chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recognised {
    /// The language: the one asked where its prompt was given; else the one that the model
    /// named before `<asr_text>`, as its tag where [`tag_of`] knows the name (`zh`), else as
    /// the model wrote it (`Klingon`); none where it named none, or `None`.
    pub language: Option<String>,
    /// The ids of the text: those after the first `<asr_text>`, or all where the model wrote
    /// none; the end of text left out. Their text is the vocabulary's `decode` of them, with its
    /// white space at either end taken away.
    pub text_ids: Vec<u32>,
}

/// What Qwen3-ASR writes of a chunk's audio embeddings (`audio`, `tokens` of them, as
/// [`encode`] gives them): the prefix of the language asked (a name of `language_prompt_ids`,
/// or its tag: `Chinese` or `zh`; the default prefix where none is asked or the config has no
/// prompt of it), the audio and the suffix embedded and run as one first step, then greedy
/// steps of one token each until an id of [`Prompt::eos`] or [`Prompt::most`] ids; split into
/// the language and the text at the first [`Prompt::text_start`], as the official
/// `parse_asr_output` splits them (the language that the model names read of the ids before it
/// by `vocabulary`, the model's own).
///
/// Beside the arguments of §8.4 it takes the vocabulary of the model, without which the name of
/// the language written before `<asr_text>` cannot be read.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set before a step; what a run or a step gives; a
/// failed run where the audio does not hold `tokens` embeddings or a step gives no logits.
#[allow(
    clippy::too_many_arguments,
    reason = "the arguments of §8.4, and the vocabulary that reads the language the model names"
)]
pub fn recognise(
    audio: &[f32],
    tokens: usize,
    language: Option<&str>,
    prompt: &Prompt,
    vocabulary: &Vocabulary,
    embed: Run<'_>,
    stepper: &mut dyn Step,
    cancel: &Cancel,
) -> Result<Recognised, InferError> {
    recognise_chunk(
        audio, tokens, language, prompt, vocabulary, embed, stepper, cancel,
    )
    .map(|(heard, _)| heard)
}

/// Also indicate if the model hit its limit or generated a long, periodic tail.
/// Such chunks require review before they may be cached as transcripts.
///
/// # Errors
/// As for [`recognise`].
#[allow(clippy::too_many_arguments, reason = "same inputs as recognise")]
pub fn recognise_chunk(
    audio: &[f32],
    tokens: usize,
    language: Option<&str>,
    prompt: &Prompt,
    vocabulary: &Vocabulary,
    embed: Run<'_>,
    stepper: &mut dyn Step,
    cancel: &Cancel,
) -> Result<(Recognised, bool), InferError> {
    if tokens == 0 || audio.len() < tokens * HIDDEN {
        return Err(broken(format!(
            "Qwen3-ASR is given {} values of audio for {tokens} embeddings of {HIDDEN}",
            audio.len()
        )));
    }
    let (prefix, asked) = prefix_for(prompt, language);
    let mut embeds = embedded(prefix, embed)?;
    embeds.extend_from_slice(&audio[..tokens * HIDDEN]);
    embeds.extend(embedded(&prompt.suffix, embed)?);
    let length = embeds.len() / HIDDEN;
    if cancel.is_cancelled() {
        return Err(InferError::Cancelled);
    }
    stepper.reset();
    let mut next = next_of(&stepper.step(decoder_inputs(embeds, 0, length), cancel)?)?;
    let mut past = length;
    let mut written: Vec<u32> = Vec::new();
    while !prompt.eos.contains(&next) {
        written.push(next);
        if written.len() >= prompt.most {
            break;
        }
        if cancel.is_cancelled() {
            return Err(InferError::Cancelled);
        }
        let embedding = embedded(&[next], embed)?;
        next = next_of(&stepper.step(decoder_inputs(embedding, past, 1), cancel)?)?;
        past += 1;
    }
    let repeated = (1..=16).any(|period| {
        let count = (48_usize.div_ceil(period)).max(6);
        written.len() >= period * count
            && written[written.len() - period * count..]
                .chunks_exact(period)
                .all(|part| part == &written[written.len() - period..])
    });
    Ok((
        split(&written, prompt, asked, vocabulary),
        repeated || written.len() >= prompt.most,
    ))
}

/// The ids before the audio for the language asked, and its tag where its prompt is given: the
/// prompt of the config whose name is the one asked (in any case) or whose tag is; the default
/// prefix where none is asked or the config has no prompt of it.
fn prefix_for<'a>(prompt: &'a Prompt, language: Option<&str>) -> (&'a [u32], Option<&'static str>) {
    let Some(asked) = language.map(str::trim).filter(|asked| !asked.is_empty()) else {
        return (prompt.prefix.as_slice(), None);
    };
    let tag = tag_of(asked);
    prompt
        .languages
        .iter()
        .find(|(name, _)| {
            name.eq_ignore_ascii_case(asked) || (tag.is_some() && tag_of(name) == tag)
        })
        .map_or((prompt.prefix.as_slice(), None), |(name, ids)| {
            (ids.as_slice(), tag_of(name).or(tag))
        })
}

/// The embeddings of `tokens` by the embedding graph: `[tokens][1024]`; none of none.
fn embedded(tokens: &[u32], embed: Run<'_>) -> Result<Vec<f32>, InferError> {
    if tokens.is_empty() {
        return Ok(Vec::new());
    }
    let outputs = embed(vec![Input::I64 {
        shape: vec![1, tokens.len()],
        data: ids(tokens),
    }])?;
    Ok(floats(
        &outputs,
        tokens.len() * HIDDEN,
        "the embeddings of the tokens of Qwen3-ASR",
    )?
    .to_vec())
}

/// The inputs of a step of the decoder that are not of its cache, in the registry's order:
/// `count` embeddings, the mask of the cache's `past` positions and theirs (ones), and their
/// positions, from `past` on.
fn decoder_inputs(embeds: Vec<f32>, past: usize, count: usize) -> Vec<Input> {
    vec![
        Input::F32 {
            shape: vec![1, count, HIDDEN],
            data: embeds,
        },
        Input::I64 {
            shape: vec![1, past + count],
            data: vec![1; past + count],
        },
        Input::I64 {
            shape: vec![1, count],
            data: (past..past + count)
                .map(|position| position as i64)
                .collect(),
        },
    ]
}

/// The id that a step chooses: the largest of the logits of the last position that it was
/// given.
fn next_of(outputs: &[Output]) -> Result<u32, InferError> {
    let logits = rows_of(outputs, VOCAB, "the logits of Qwen3-ASR")?;
    Ok(argmax(&logits[logits.len() - VOCAB..]) as u32)
}

/// What the model `written` split into its language and its text at the first
/// [`Prompt::text_start`]: the language asked where there is one, else the one named before it.
fn split(
    written: &[u32],
    prompt: &Prompt,
    asked: Option<&'static str>,
    vocabulary: &Vocabulary,
) -> Recognised {
    let Some(at) = written.iter().position(|&id| id == prompt.text_start) else {
        return Recognised {
            language: asked.map(str::to_owned),
            text_ids: written.to_vec(),
        };
    };
    let named = || language_named(&vocabulary.decode(&written[..at], true));
    Recognised {
        language: asked.map(str::to_owned).or_else(named),
        text_ids: written[at + 1..].to_vec(),
    }
}

/// The language that the model named in what it wrote before `<asr_text>`, as
/// `parse_asr_output` reads it: none where it says `language None`; else the rest of its first
/// line that begins with `language ` (in any case), its first letter made upper case and the
/// others lower, given as its tag where [`tag_of`] knows it; none where no line names one.
fn language_named(meta: &str) -> Option<String> {
    if meta.to_lowercase().contains(NO_LANGUAGE) {
        return None;
    }
    let named = meta.lines().map(str::trim).find_map(|line| {
        line.get(..LANGUAGE_SAID.len())
            .filter(|head| head.eq_ignore_ascii_case(LANGUAGE_SAID))
            .map(|_| line[LANGUAGE_SAID.len()..].trim())
    })?;
    let mut characters = named.chars();
    let first = characters.next()?;
    let name: String = first
        .to_uppercase()
        .chain(characters.flat_map(char::to_lowercase))
        .collect();
    Some(tag_of(&name).map_or(name, str::to_owned))
}
