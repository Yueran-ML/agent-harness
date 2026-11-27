//! Transcripts made of what speech recognition heard (spec §12.1, step 4): the units of the
//! chunks of a media, each chunk recognised on its own and timed in media time, made the words of
//! one [`Transcript`] in the order said; each word joined to the one before where it is written so
//! (CJK and punctuation), an item of silence in every pause of at least half a second
//! ([`PAUSE_US`]), and the words cut into sentences at sentence-final punctuation (`。！？.!?`) and
//! at pauses of at least a second and a half ([`SENTENCE_PAUSE_US`]).
//!
//! Pure: no model runs here and nothing is read. The server's transcription
//! (`video_ai/speech/transcribe.rs`) recognises each chunk, keeps it as an item of its
//! `transcribe` series in the JSON of [`Chunk`], and gives the chunks of a media here once they
//! are all there. Where a chunk's speech could not be aligned (a language that the aligner does
//! not take), its units are given the times of their chunk spread by their characters
//! ([`spread`]).

use columbina_model::transcript::{Transcript, Word, TRANSCRIPT_VERSION};
use serde::{Deserialize, Serialize};

/// The least pause between two words that is an item of silence of its own (shown as "(...)"):
/// half a second.
pub const PAUSE_US: i64 = 500_000;

/// The least pause that ends a sentence where no punctuation does: a second and a half.
pub const SENTENCE_PAUSE_US: i64 = 1_500_000;

/// What ends a sentence at the end of a word (its closing quotes and brackets passed over).
const FINAL: [char; 6] = ['。', '！', '？', '.', '!', '?'];

/// Punctuation that closes what it follows: a word that begins with it is written with no space
/// before it.
const CLOSING: &str = ",.!?;:%)]}、。，．！？；：）］｝」』》〉】…’”";

/// Punctuation that opens what follows it: a word after one that ends with it is written with no
/// space before it.
const OPENING: &str = "([{（［｛「『《〈【‘“¿¡";

/// Closing quotes and brackets, passed over at the end of a word to find whether it ends a
/// sentence (`"Really?"`, `「はい。」`).
const CLOSERS: &str = "\"'”’」』）)]】》〉";

/// A chunk of speech as the transcription keeps it, an item of its `transcribe` series (§6.3):
/// the text recognised, the language found (a short BCP 47 tag, or empty where none was), and its
/// units in media time.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chunk {
    pub text: String,
    pub language: String,
    pub units: Vec<Unit>,
}

/// A unit of a chunk: a word, or a CJK character, as the aligner or Whisper's timings give it,
/// with its punctuation; when it is said, in microseconds of media time; and whether it is
/// written joined to the unit before it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    pub text: String,
    pub start_us: i64,
    pub end_us: i64,
    pub joined: bool,
}

/// The transcript of the media of identity `media_digest` made of its `chunks`, in their order,
/// as recognised in `language` by `engine` (spec §12.1, step 4).
///
/// The units become its words in the order given, their text trimmed, those of no text left out.
/// A word begins no earlier than the one before it ends (and not before the media's start) and
/// lasts at least a microsecond, so that words are in order, do not overlap and never last
/// nothing. A word is `joined` where its unit says so or where it is written so: it begins with
/// punctuation that closes, follows one that opens, or is a CJK character after one; never the
/// first word, nor a word after a silence. Each pause of at least [`PAUSE_US`] between two words
/// is an item of silence of its own. Its sentences end after a word whose text ends with `。`,
/// `！`, `？`, `.`, `!` or `?` (closing quotes and brackets passed over) and after a silence of at
/// least [`SENTENCE_PAUSE_US`]; a silence that follows the end of a sentence ends that sentence
/// (so that no sentence begins with a pause), and they cover the words in order.
#[must_use]
pub fn transcript(
    chunks: &[Chunk],
    media_digest: &str,
    language: &str,
    engine: &str,
) -> Transcript {
    let words = words_of(chunks);
    let sentences = sentences_of(&words);
    Transcript {
        version: TRANSCRIPT_VERSION,
        kind: "transcript".to_owned(),
        media: media_digest.to_owned(),
        language: language.to_owned(),
        engine: engine.to_owned(),
        words,
        sentences,
    }
}

/// Units of `pieces` (each a text, and whether it is written joined to the one before) given the
/// time from `start_us` to `end_us` spread over them by their characters: each piece lasts its
/// share of the time as its characters are of all of them (one at least for each), and the next
/// begins where it ends. What a chunk whose speech could not be aligned is given (`engine` then
/// ends `+even`, §12.1).
#[must_use]
pub fn spread(pieces: &[(String, bool)], start_us: i64, end_us: i64) -> Vec<Unit> {
    let weights: Vec<i128> = pieces
        .iter()
        .map(|(text, _)| i128::try_from(text.chars().count().max(1)).unwrap_or(1))
        .collect();
    let total = weights.iter().sum::<i128>().max(1);
    let span = i128::from(end_us.max(start_us) - start_us);
    let at = |before: i128| start_us + i64::try_from(span * before / total).unwrap_or(0);
    let mut before = 0_i128;
    pieces
        .iter()
        .zip(&weights)
        .map(|((text, joined), weight)| {
            let from = at(before);
            before += weight;
            Unit {
                text: text.clone(),
                start_us: from,
                end_us: at(before),
                joined: *joined,
            }
        })
        .collect()
}

/// The language most said in `chunks`: of the languages that they were found in, the one whose
/// chunks hold the most characters (spaces aside), the first found of those that hold as many;
/// empty where no chunk names one.
#[must_use]
pub fn language_of(chunks: &[Chunk]) -> String {
    let mut said: Vec<(&str, usize)> = Vec::new();
    for chunk in chunks.iter().filter(|chunk| !chunk.language.is_empty()) {
        let characters = chunk
            .text
            .chars()
            .filter(|character| !character.is_whitespace())
            .count();
        if let Some((_, count)) = said
            .iter_mut()
            .find(|(language, _)| *language == chunk.language)
        {
            *count += characters;
        } else {
            said.push((chunk.language.as_str(), characters));
        }
    }
    let mut most: Option<(&str, usize)> = None;
    for (language, count) in said {
        if most.is_none_or(|(_, before)| count > before) {
            most = Some((language, count));
        }
    }
    most.map(|(language, _)| language.to_owned())
        .unwrap_or_default()
}

/// The words of the units of `chunks`, with their silences (see [`transcript`]).
fn words_of(chunks: &[Chunk]) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    // Where the last word ends, and its text.
    let mut end = 0_i64;
    let mut said: Option<&str> = None;
    for unit in chunks.iter().flat_map(|chunk| &chunk.units) {
        let text = unit.text.trim();
        if text.is_empty() {
            continue;
        }
        let start = unit.start_us.max(end);
        let finish = unit.end_us.max(start.saturating_add(1));
        let mut joined = false;
        if let Some(before) = said {
            if start - end >= PAUSE_US {
                words.push(silence(end, start));
            } else {
                joined = unit.joined || attaches(before, text);
            }
        }
        words.push(word(start, finish, text, joined));
        end = finish;
        said = Some(text);
    }
    words
}

/// A word said from `start_us` to `end_us`, of `text`, joined to the one before or not.
fn word(start_us: i64, end_us: i64, text: &str, joined: bool) -> Word {
    Word {
        start_us,
        end_us,
        text: text.to_owned(),
        confidence: 1.0,
        joined,
        silence: false,
        deleted: false,
        speaker: None,
    }
}

/// The silence of a pause from `start_us` to `end_us`.
fn silence(start_us: i64, end_us: i64) -> Word {
    Word {
        silence: true,
        ..word(start_us, end_us, "", false)
    }
}

/// Whether `word` is written joined to `before`, the word before it: it begins with punctuation
/// that closes, `before` ends with punctuation that opens, or both are CJK where they meet.
fn attaches(before: &str, word: &str) -> bool {
    let (Some(last), Some(first)) = (before.chars().next_back(), word.chars().next()) else {
        return false;
    };
    CLOSING.contains(first) || OPENING.contains(last) || (is_cjk(last) && is_cjk(first))
}

/// Whether `character` is written without spaces about it: Han (with its extensions and its
/// compatibility ideographs), Hiragana and Katakana (halfwidth too). Hangul is not: Korean is
/// written with spaces between its words.
fn is_cjk(character: char) -> bool {
    matches!(
        character,
        '\u{3040}'..='\u{30FF}'
            | '\u{31F0}'..='\u{31FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FF66}'..='\u{FF9F}'
            | '\u{20000}'..='\u{2FA1F}'
    )
}

/// Whether a word of `text` ends a sentence: its last character, closing quotes and brackets
/// passed over, is one of [`FINAL`].
fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(|character: char| {
        character.is_whitespace() || CLOSERS.contains(character)
    })
    .ends_with(FINAL.as_slice())
}

/// The sentences of `words` (see [`transcript`]): `[first, end)` of each, in order, covering them.
fn sentences_of(words: &[Word]) -> Vec<[u32; 2]> {
    let mut sentences: Vec<[u32; 2]> = Vec::new();
    let mut start = 0_u32;
    for (index, word) in (0_u32..).zip(words) {
        let next = index + 1;
        if word.silence && index == start {
            if let Some(last) = sentences.last_mut() {
                last[1] = next;
                start = next;
                continue;
            }
        }
        let ends = if word.silence {
            word.end_us - word.start_us >= SENTENCE_PAUSE_US
        } else {
            ends_sentence(&word.text)
        };
        if ends {
            sentences.push([start, next]);
            start = next;
        }
    }
    let count = u32::try_from(words.len()).unwrap_or(u32::MAX);
    if start < count {
        sentences.push([start, count]);
    }
    sentences
}

#[cfg(test)]
mod tests {
    //! Nothing here is a guessed bound: the times are whole microseconds, made and compared
    //! exactly.

    use super::*;

    /// A word as the tests compare it: its text, its times, whether it is joined and whether it
    /// is a silence.
    type Said = (String, i64, i64, bool, bool);

    /// A unit of `text` from `start_us` to `end_us`, not joined.
    fn unit(text: &str, start_us: i64, end_us: i64) -> Unit {
        Unit {
            text: text.to_owned(),
            start_us,
            end_us,
            joined: false,
        }
    }

    /// A chunk of `units` in `language`, its text theirs joined by spaces.
    fn chunk(language: &str, units: Vec<Unit>) -> Chunk {
        let text = units
            .iter()
            .map(|unit| unit.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Chunk {
            text,
            language: language.to_owned(),
            units,
        }
    }

    /// The text, times and flags of each word: what the tests compare.
    fn said(transcript: &Transcript) -> Vec<Said> {
        transcript
            .words
            .iter()
            .map(|word| {
                (
                    word.text.clone(),
                    word.start_us,
                    word.end_us,
                    word.joined,
                    word.silence,
                )
            })
            .collect()
    }

    /// A word as [`said`] writes it.
    fn spoken(text: &str, start_us: i64, end_us: i64, joined: bool) -> Said {
        (text.to_owned(), start_us, end_us, joined, false)
    }

    /// A silence as [`said`] writes it.
    fn paused(start_us: i64, end_us: i64) -> Said {
        (String::new(), start_us, end_us, false, true)
    }

    #[test]
    fn words_are_in_the_order_said_with_a_silence_in_each_pause_of_half_a_second() {
        let chunks = [
            chunk(
                "en",
                vec![
                    unit(" Hello", 1_000_000, 1_400_000),
                    unit("there,", 1_450_000, 1_900_000),
                ],
            ),
            chunk(
                "en",
                vec![
                    unit("friend", 2_400_000, 2_800_000),
                    unit("again", 3_200_000, 3_600_000),
                ],
            ),
        ];
        let made = transcript(&chunks, &"a".repeat(64), "en", "whisper_large_v3_turbo/1");
        assert_eq!(
            said(&made),
            vec![
                spoken("Hello", 1_000_000, 1_400_000, false),
                spoken("there,", 1_450_000, 1_900_000, false),
                paused(1_900_000, 2_400_000),
                spoken("friend", 2_400_000, 2_800_000, false),
                spoken("again", 3_200_000, 3_600_000, false),
            ]
        );
        assert_eq!(made.version, TRANSCRIPT_VERSION);
        assert_eq!(
            (made.kind.as_str(), made.media.len(), made.language.as_str()),
            ("transcript", 64, "en")
        );
        assert_eq!(made.engine, "whisper_large_v3_turbo/1");
        // A word of no text is no word, and a transcript of nothing has no sentence.
        let empty = transcript(&[chunk("", vec![unit("  ", 0, 10)])], "", "", "e");
        assert_eq!(empty.words, [] as [Word; 0]);
        assert_eq!(empty.sentences, [] as [[u32; 2]; 0]);
    }

    #[test]
    fn cjk_characters_and_punctuation_are_joined_to_the_word_before() {
        let units = vec![
            unit("你", 0, 100_000),
            unit("好", 100_000, 200_000),
            unit("，", 200_000, 250_000),
            unit("Python", 250_000, 600_000),
            unit("（", 650_000, 700_000),
            unit("三", 700_000, 800_000),
            unit("）。", 800_000, 900_000),
        ];
        let mut spoken_on = chunk("zh", units);
        // Whatever a unit says of itself is kept.
        spoken_on.units[3].joined = true;
        let made = transcript(&[spoken_on], "", "zh", "e");
        let joined: Vec<bool> = made.words.iter().map(|word| word.joined).collect();
        assert_eq!(joined, [false, true, true, true, false, true, true]);
        // After a silence nothing is joined, whatever the unit says.
        let mut after = chunk(
            "zh",
            vec![unit("你", 0, 100_000), unit("好", 900_000, 1_000_000)],
        );
        after.units[1].joined = true;
        let made = transcript(&[after], "", "zh", "e");
        assert_eq!(
            said(&made),
            vec![
                spoken("你", 0, 100_000, false),
                paused(100_000, 900_000),
                spoken("好", 900_000, 1_000_000, false),
            ]
        );
        // Korean is written with spaces; Hiragana and Katakana are not.
        assert!(!attaches("안녕", "하세요"));
        assert!(attaches("こん", "ニチ"));
        assert!(attaches("word", "?"));
        assert!(attaches("“", "word"));
        assert!(!attaches("", "word"));
    }

    #[test]
    fn sentences_end_at_final_punctuation_and_at_long_pauses() {
        let units = vec![
            unit("One.", 0, 500_000),
            unit("Two", 600_000, 900_000),
            // A pause of 1.6 s ends a sentence; it is its last item.
            unit("three", 2_500_000, 2_900_000),
            unit("「はい。」", 3_000_000, 3_400_000),
            // A pause after the end of a sentence ends that sentence too.
            unit("Four?", 4_000_000, 4_400_000),
            unit("five", 4_500_000, 4_900_000),
        ];
        let made = transcript(&[chunk("en", units)], "", "en", "e");
        let texts: Vec<&str> = made.words.iter().map(|word| word.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "One.",
                "Two",
                "",
                "three",
                "「はい。」",
                "",
                "Four?",
                "five"
            ]
        );
        assert_eq!(made.sentences, [[0, 1], [1, 3], [3, 6], [6, 7], [7, 8]]);
        // A short pause within a sentence stays in it.
        let short = vec![unit("a", 0, 100_000), unit("b.", 700_000, 800_000)];
        let made = transcript(&[chunk("en", short)], "", "en", "e");
        assert_eq!(made.sentences, [[0, 3]]);
        assert!(ends_sentence("'U.S.'"));
        assert!(!ends_sentence("hello,"));
    }

    #[test]
    fn units_that_overlap_or_last_nothing_are_made_words_that_follow_one_another() {
        let units = vec![
            unit("early", -50_000, 100_000),
            unit("over", 80_000, 300_000),
            unit("nothing", 300_000, 300_000),
            unit("back", 200_000, 250_000),
        ];
        let made = transcript(&[chunk("en", units)], "", "en", "e");
        assert_eq!(
            said(&made),
            vec![
                spoken("early", 0, 100_000, false),
                spoken("over", 100_000, 300_000, false),
                spoken("nothing", 300_000, 300_001, false),
                spoken("back", 300_001, 300_002, false),
            ]
        );
    }

    #[test]
    fn units_spread_by_their_characters_cover_their_chunk() {
        let pieces = [
            ("ab".to_owned(), false),
            ("c".to_owned(), false),
            (String::new(), true),
        ];
        let units = spread(&pieces, 1_000_000, 1_400_000);
        let times: Vec<(i64, i64, bool)> = units
            .iter()
            .map(|unit| (unit.start_us, unit.end_us, unit.joined))
            .collect();
        assert_eq!(
            times,
            [
                (1_000_000, 1_200_000, false),
                (1_200_000, 1_300_000, false),
                (1_300_000, 1_400_000, true)
            ]
        );
        assert_eq!(spread(&[], 0, 10), [] as [Unit; 0]);
        // A chunk that ends before it starts spreads nothing over nothing.
        let none = spread(&pieces[..1], 5, 2);
        assert_eq!((none[0].start_us, none[0].end_us), (5, 5));
    }

    #[test]
    fn the_language_most_said_is_the_one_of_most_characters() {
        let chunks = [
            chunk("en", vec![unit("hello", 0, 1)]),
            chunk("zh", vec![unit("你好世界", 1, 2)]),
            chunk("", vec![unit("unknownwords", 2, 3)]),
            chunk("zh", vec![unit("好", 3, 4)]),
        ];
        assert_eq!(language_of(&chunks), "en");
        assert_eq!(language_of(&chunks[1..]), "zh");
        assert_eq!(language_of(&chunks[2..3]), "");
        assert_eq!(language_of(&[]), "");
    }

    #[test]
    fn a_chunk_is_kept_as_the_json_of_its_text_language_and_units() {
        let kept = chunk("en", vec![unit("Hi", 0, 320_000)]);
        let written = serde_json::to_value(&kept).expect("written");
        assert_eq!(
            written,
            serde_json::json!({
                "text": "Hi",
                "language": "en",
                "units": [{"text": "Hi", "start_us": 0, "end_us": 320_000, "joined": false}],
            })
        );
        let read: Chunk = serde_json::from_value(written).expect("read");
        assert_eq!(read, kept);
        assert!(serde_json::from_str::<Chunk>(
            r#"{"text": "", "language": "", "units": [], "x": 1}"#
        )
        .is_err());
    }
}
