//! A byte-level BPE vocabulary as GPT-2 made it and Whisper and Qwen3 keep it (§8.3 of the video
//! AI spec, D12): each of the 256 bytes is one character ([`bytes_to_unicode`]), a token is a
//! string of those characters, and a piece of text is encoded by merging its characters pair by
//! pair, the pair whose merge comes first in `merges.txt` first, until no pair merges.
//!
//! What a tokenizer splits text into before its merges (its pre-tokenizer, a regular expression
//! with lookahead) is not done here: the caller gives pieces already split by its own splitter, a
//! word with its leading space or a CJK character ([`is_cjk`]). Added tokens (`<|endoftext|>`,
//! `<|zh|>`) are never merged: a piece that is one is its id.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::error::InferError;

/// A byte-level BPE vocabulary: its tokens by id and its ids by token, the ranks of its merges
/// where they were read, and which of its tokens were added.
#[derive(Clone)]
pub struct Vocabulary {
    tokens: HashMap<u32, String>,
    ids: HashMap<String, u32>,
    /// The rank of each merge by its line of `merges.txt` (`Ġ t`); none where none were read.
    ranks: Option<HashMap<String, u32>>,
    /// The ids of the tokens of `added_tokens.json`.
    added: HashSet<u32>,
}

impl std::fmt::Debug for Vocabulary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vocabulary")
            .field("tokens", &self.tokens.len())
            .field("merges", &self.ranks.as_ref().map(HashMap::len))
            .field("added", &self.added.len())
            .finish_non_exhaustive()
    }
}

impl Vocabulary {
    /// Reads `vocab.json` (an object of each token's id), `merges.txt` where encoding is wanted
    /// (a merge of two tokens a line, the first merged first, after a `#version` line where
    /// there is one), and `added_tokens.json` where there is one (an object of each added
    /// token's id).
    ///
    /// # Errors
    ///
    /// [`InferError::Io`] where a file cannot be read; [`InferError::Corrupt`] where one does not
    /// hold what it should (see [`Vocabulary::parse`]).
    pub fn read(
        vocab: &Path,
        merges: Option<&Path>,
        added: Option<&Path>,
    ) -> Result<Vocabulary, InferError> {
        let vocab = text_of(vocab)?;
        let merges = merges.map(text_of).transpose()?;
        let added = added.map(text_of).transpose()?;
        Vocabulary::parse(&vocab, merges.as_deref(), added.as_deref())
    }

    /// The vocabulary of the texts of its files, as [`Vocabulary::read`] reads them.
    ///
    /// # Errors
    ///
    /// [`InferError::Corrupt`] where `vocab` or `added` is not a JSON object of ids, or a line
    /// of `merges` is not two tokens.
    pub fn parse(
        vocab: &str,
        merges: Option<&str>,
        added: Option<&str>,
    ) -> Result<Vocabulary, InferError> {
        let table: HashMap<String, u32> =
            serde_json::from_str(vocab).map_err(|error| corrupt("vocab.json", &error))?;
        let mut vocabulary = Vocabulary {
            tokens: HashMap::with_capacity(table.len()),
            ids: HashMap::with_capacity(table.len()),
            ranks: None,
            added: HashSet::new(),
        };
        for (token, id) in table {
            vocabulary.insert(token, id);
        }
        if let Some(text) = added {
            let table: HashMap<String, u32> =
                serde_json::from_str(text).map_err(|error| corrupt("added_tokens.json", &error))?;
            for (token, id) in table {
                vocabulary.insert(token, id);
                vocabulary.added.insert(id);
            }
        }
        vocabulary.ranks = merges.map(ranks_of).transpose()?;
        Ok(vocabulary)
    }

    /// The text of `ids`: the bytes of each token joined and read as UTF-8, the replacement
    /// character standing where a sequence is cut; the added tokens (and the tokens written
    /// `<|…|>`, as the special tokens of Whisper and Qwen are) left out where `skip_special`
    /// says, else written as they are; ids that the vocabulary does not hold left out.
    #[must_use]
    pub fn decode(&self, ids: &[u32], skip_special: bool) -> String {
        let mut bytes = Vec::new();
        for id in ids {
            let Some(token) = self.tokens.get(id) else {
                continue;
            };
            if self.is_special(*id, token) {
                if !skip_special {
                    bytes.extend_from_slice(token.as_bytes());
                }
            } else {
                push_bytes(token, &mut bytes);
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// The ids of one piece of text already split (a word, with its leading space where it has
    /// one, or a CJK character): an added token is its own id; any other piece is its bytes made
    /// characters ([`bytes_to_unicode`]), merged pair by pair, the pair of the lowest rank first
    /// (wherever it stands, from the left), until no pair merges, then the id of each token
    /// left. The empty piece has no ids.
    ///
    /// # Errors
    ///
    /// [`InferError::Missing`] where the vocabulary was read without its merges;
    /// [`InferError::Corrupt`] where a token that the merges leave is not in the vocabulary.
    pub fn encode_piece(&self, piece: &str) -> Result<Vec<u32>, InferError> {
        if piece.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(&id) = self.ids.get(piece).filter(|id| self.added.contains(*id)) {
            return Ok(vec![id]);
        }
        let Some(ranks) = &self.ranks else {
            return Err(InferError::Missing(
                "merges.txt of the vocabulary".to_owned(),
            ));
        };
        let table = bytes_to_unicode();
        let mut symbols: Vec<String> = piece
            .bytes()
            .map(|byte| table[usize::from(byte)].to_string())
            .collect();
        while let Some((first, second)) = lowest(&symbols, ranks) {
            symbols = merged(symbols, &first, &second);
        }
        symbols
            .iter()
            .map(|symbol| {
                self.ids.get(symbol).copied().ok_or_else(|| {
                    InferError::Corrupt(format!("the vocabulary (it has no token {symbol})"))
                })
            })
            .collect()
    }

    /// The id of `token` (written in the vocabulary's own characters: `Ġhello`), if it has one.
    #[must_use]
    pub fn id(&self, token: &str) -> Option<u32> {
        self.ids.get(token).copied()
    }

    /// The token of `id`, in the vocabulary's own characters, if there is one.
    #[must_use]
    pub fn token(&self, id: u32) -> Option<&str> {
        self.tokens.get(&id).map(String::as_str)
    }

    /// `token` given `id` (a later one of either replacing an earlier one).
    fn insert(&mut self, token: String, id: u32) {
        self.tokens.insert(id, token.clone());
        self.ids.insert(token, id);
    }

    /// Whether the token `token` of `id` is special: added, or written `<|…|>`.
    fn is_special(&self, id: u32, token: &str) -> bool {
        self.added.contains(&id)
            || (token.len() > 4 && token.starts_with("<|") && token.ends_with("|>"))
    }
}

/// The character of each byte, as GPT-2's `bytes_to_unicode` makes them: the bytes that print
/// (`!` to `~`, `¡` to `¬`, `®` to `ÿ`) are their own Latin-1 characters; the others, in their
/// order, are U+0100 and those after it (the space is `Ġ`, the line feed `Ċ`).
#[must_use]
pub fn bytes_to_unicode() -> [char; 256] {
    let mut chars = ['\0'; 256];
    let mut next = 0x100_u32;
    for (byte, slot) in (0_u8..=255).zip(chars.iter_mut()) {
        *slot = if prints(byte) {
            char::from(byte)
        } else {
            let made = char::from_u32(next).unwrap_or(char::REPLACEMENT_CHARACTER);
            next += 1;
            made
        };
    }
    chars
}

/// Whether `c` is written without spaces between it and the characters about it: Han, Hiragana
/// and Katakana are (Chinese and Japanese, split by character); Hangul is not (Korean is split
/// by spaces), nor are the punctuation and the letters of full width.
#[must_use]
pub fn is_cjk(c: char) -> bool {
    let code = u32::from(c);
    matches!(code, 0x0E01..=0x0E2E | 0x0E40..=0x0E44 | 0x0E81..=0x0EAE | 0x0EC0..=0x0EC4)
        || CJK
            .iter()
            .any(|&(first, last)| (first..=last).contains(&code))
}

/// The blocks of characters that [`is_cjk`] says are written without spaces.
const CJK: [(u32, u32); 14] = [
    // CJK radicals and Kangxi radicals.
    (0x2E80, 0x2FDF),
    // The iteration mark and the ideographic zero of the CJK symbols.
    (0x3005, 0x3005),
    (0x3007, 0x3007),
    // The Hangzhou numerals and the vertical iteration marks.
    (0x3021, 0x3029),
    (0x3038, 0x303B),
    // Hiragana and Katakana, with their marks (the prolonged sound mark among them).
    (0x3040, 0x30FF),
    // The phonetic extensions of Katakana.
    (0x31F0, 0x31FF),
    // CJK extension A.
    (0x3400, 0x4DBF),
    // The CJK unified ideographs.
    (0x4E00, 0x9FFF),
    // The CJK compatibility ideographs.
    (0xF900, 0xFAFF),
    // Katakana of half width.
    (0xFF66, 0xFF9F),
    // The supplement and the extensions of Kana.
    (0x1B000, 0x1B16F),
    // CJK extensions B to F, and the supplement of the compatibility ideographs.
    (0x20000, 0x2FA1F),
    // CJK extensions G and H.
    (0x30000, 0x323AF),
];

/// Whether `byte` is one that GPT-2's table keeps as its own character.
fn prints(byte: u8) -> bool {
    matches!(byte, b'!'..=b'~' | 0xA1..=0xAC | 0xAE..=0xFF)
}

/// The byte of a character of [`bytes_to_unicode`], if `c` is one.
fn byte_of(c: char) -> Option<u8> {
    let code = u32::from(c);
    if let Some(byte) = u8::try_from(code).ok().filter(|&byte| prints(byte)) {
        return Some(byte);
    }
    // The bytes that do not print, in order: 0 to 32, 127 to 160, 173.
    match code.checked_sub(0x100)? {
        n @ 0..=32 => u8::try_from(n).ok(),
        n @ 33..=66 => u8::try_from(n - 33 + 127).ok(),
        67 => Some(0xAD),
        _ => None,
    }
}

/// The bytes of `token` (in the vocabulary's own characters) after `bytes`; a character that is
/// none of [`bytes_to_unicode`]'s as its own UTF-8.
fn push_bytes(token: &str, bytes: &mut Vec<u8>) {
    for c in token.chars() {
        if let Some(byte) = byte_of(c) {
            bytes.push(byte);
        } else {
            let mut buffer = [0_u8; 4];
            bytes.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes());
        }
    }
}

/// The two neighbours of `symbols` whose merge has the lowest rank, if any pair merges.
fn lowest(symbols: &[String], ranks: &HashMap<String, u32>) -> Option<(String, String)> {
    let mut best: Option<(u32, usize)> = None;
    for (index, pair) in symbols.windows(2).enumerate() {
        let Some(&rank) = ranks.get(&format!("{} {}", pair[0], pair[1])) else {
            continue;
        };
        if best.is_none_or(|(top, _)| rank < top) {
            best = Some((rank, index));
        }
    }
    best.map(|(_, index)| (symbols[index].clone(), symbols[index + 1].clone()))
}

/// `symbols` with every `first` followed by `second` made one, from the left.
fn merged(symbols: Vec<String>, first: &str, second: &str) -> Vec<String> {
    let mut merged = Vec::with_capacity(symbols.len());
    let mut rest = symbols.into_iter().peekable();
    while let Some(symbol) = rest.next() {
        if symbol == first && rest.peek().is_some_and(|next| next == second) {
            rest.next();
            merged.push(format!("{first}{second}"));
        } else {
            merged.push(symbol);
        }
    }
    merged
}

/// The rank of each merge of the text of `merges.txt`: its place among the merges, from 0. A
/// first line `#version …` and empty lines are no merges; a merge given twice keeps its first
/// rank.
fn ranks_of(text: &str) -> Result<HashMap<String, u32>, InferError> {
    let mut ranks = HashMap::new();
    let mut rank = 0_u32;
    for (number, line) in text.lines().enumerate() {
        if line.is_empty() || (number == 0 && line.starts_with("#version")) {
            continue;
        }
        if line.split(' ').count() != 2 || line.split(' ').any(str::is_empty) {
            return Err(InferError::Corrupt(format!(
                "merges.txt of the vocabulary (line {} is not two tokens)",
                number + 1
            )));
        }
        ranks.entry(line.to_owned()).or_insert(rank);
        rank += 1;
    }
    Ok(ranks)
}

/// The text of the file at `path`.
fn text_of(path: &Path) -> Result<String, InferError> {
    std::fs::read_to_string(path)
        .map_err(|error| InferError::Io(format!("{}: {error}", path.display())))
}

/// A file of a vocabulary, `what`, that does not hold what it should, and why.
fn corrupt(what: &str, why: &dyn std::fmt::Display) -> InferError {
    InferError::Corrupt(format!("{what} of the vocabulary ({why})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vocabulary of a few tokens: the letters of "hello world", and their merges.
    const VOCAB: &str = r#"{"h": 0, "e": 1, "l": 2, "o": 3, "Ġ": 4, "w": 5, "r": 6,
        "d": 7, "he": 8, "ll": 9, "llo": 10, "hello": 11, "Ġw": 12, "or": 13,
        "Ġwor": 14, "ld": 15, "Ġworld": 16, "Ã": 17, "©": 18}"#;

    /// The merges of [`VOCAB`], the first merged first.
    const MERGES: &str =
        "#version: 0.2\nh e\nl l\nll o\nhe llo\n\u{120} w\no r\n\u{120}w or\nl d\n\u{120}wor ld\n";

    /// Two added tokens.
    const ADDED: &str = r#"{"<|endoftext|>": 19, "<|zh|>": 20}"#;

    fn tiny() -> Vocabulary {
        Vocabulary::parse(VOCAB, Some(MERGES), Some(ADDED)).expect("the tiny vocabulary")
    }

    #[test]
    fn bytes_to_unicode_gives_256_distinct_characters_that_map_back_to_their_bytes() {
        let table = bytes_to_unicode();
        let distinct: HashSet<char> = table.iter().copied().collect();
        assert_eq!(distinct.len(), 256);
        assert_eq!(
            (
                table[usize::from(b'a')],
                table[usize::from(b' ')],
                table[usize::from(b'\n')]
            ),
            ('a', '\u{120}', '\u{10a}')
        );
        assert_eq!(
            (table[0x7F], table[0xA0], table[0xAD]),
            ('\u{121}', '\u{142}', '\u{143}')
        );
        for (byte, &c) in (0_u8..=255).zip(&table) {
            assert_eq!(byte_of(c), Some(byte), "{c}");
        }
        assert_eq!(byte_of('中'), None);
    }

    #[test]
    fn a_piece_is_merged_by_the_ranks_of_its_merges() {
        let vocabulary = tiny();
        assert_eq!(vocabulary.encode_piece("hello"), Ok(vec![11]));
        assert_eq!(vocabulary.encode_piece(" world"), Ok(vec![16]));
        assert_eq!(vocabulary.encode_piece("hell"), Ok(vec![8, 9]));
        assert_eq!(vocabulary.encode_piece("lol"), Ok(vec![2, 3, 2]));
        assert_eq!(vocabulary.encode_piece(""), Ok(Vec::new()));
        assert_eq!(vocabulary.encode_piece("<|zh|>"), Ok(vec![20]));
    }

    #[test]
    fn the_merge_of_the_lower_rank_is_made_first() {
        let vocab = r#"{"a": 0, "b": 1, "c": 2, "ab": 3, "bc": 4}"#;
        let bc_first = Vocabulary::parse(vocab, Some("b c\na b\n"), None).expect("b c first");
        assert_eq!(bc_first.encode_piece("abc"), Ok(vec![0, 4]));
        let ab_first = Vocabulary::parse(vocab, Some("a b\nb c\n"), None).expect("a b first");
        assert_eq!(ab_first.encode_piece("abc"), Ok(vec![3, 2]));
        // A pair that stands twice is merged in both places.
        assert_eq!(ab_first.encode_piece("abab"), Ok(vec![3, 3]));
    }

    #[test]
    fn a_vocabulary_without_merges_cannot_encode_and_a_token_it_lacks_is_told() {
        let without = Vocabulary::parse(VOCAB, None, None).expect("no merges");
        assert!(matches!(
            without.encode_piece("hello"),
            Err(InferError::Missing(_))
        ));
        assert!(matches!(
            tiny().encode_piece("z"),
            Err(InferError::Corrupt(_))
        ));
    }

    #[test]
    fn ids_decode_to_their_text_with_the_special_tokens_left_out_where_asked() {
        let vocabulary = tiny();
        assert_eq!(vocabulary.decode(&[11, 16], true), "hello world");
        assert_eq!(vocabulary.decode(&[19, 11, 20], true), "hello");
        assert_eq!(
            vocabulary.decode(&[19, 11, 20], false),
            "<|endoftext|>hello<|zh|>"
        );
        // é is two bytes, each a token; one alone is a sequence cut.
        assert_eq!(vocabulary.decode(&[17, 18], true), "é");
        assert_eq!(vocabulary.decode(&[11, 17], true), "hello\u{fffd}");
        assert_eq!(vocabulary.decode(&[11, 999], true), "hello");
        assert_eq!(vocabulary.decode(&[], true), "");
    }

    #[test]
    fn a_token_written_as_a_special_one_is_left_out_without_an_added_file() {
        let vocabulary =
            Vocabulary::parse(r#"{"hi": 0, "<|endoftext|>": 1, "<||>": 2}"#, None, None)
                .expect("the vocabulary");
        assert_eq!(vocabulary.decode(&[0, 1, 2], true), "hi<||>");
        assert_eq!(vocabulary.decode(&[0, 1], false), "hi<|endoftext|>");
    }

    #[test]
    fn tokens_and_ids_are_found_both_ways() {
        let vocabulary = tiny();
        assert_eq!(vocabulary.id("hello"), Some(11));
        assert_eq!(vocabulary.id("<|zh|>"), Some(20));
        assert_eq!(vocabulary.id("nothing"), None);
        assert_eq!(vocabulary.token(16), Some("\u{120}world"));
        assert_eq!(vocabulary.token(19), Some("<|endoftext|>"));
        assert_eq!(vocabulary.token(999), None);
    }

    #[test]
    fn a_vocabulary_is_read_from_its_files_and_their_faults_are_told() {
        let dir = tempfile::tempdir().expect("a folder");
        let (vocab, merges, added) = (
            dir.path().join("vocab.json"),
            dir.path().join("merges.txt"),
            dir.path().join("added_tokens.json"),
        );
        std::fs::write(&vocab, VOCAB).expect("vocab.json");
        std::fs::write(&merges, MERGES).expect("merges.txt");
        std::fs::write(&added, ADDED).expect("added_tokens.json");
        let vocabulary = Vocabulary::read(&vocab, Some(merges.as_path()), Some(added.as_path()))
            .expect("the vocabulary");
        assert_eq!(vocabulary.encode_piece(" world"), Ok(vec![16]));
        assert_eq!(vocabulary.decode(&[19, 11, 16], true), "hello world");

        let missing = dir.path().join("none.json");
        assert!(matches!(
            Vocabulary::read(&missing, None, None),
            Err(InferError::Io(_))
        ));
        let broken = dir.path().join("broken.json");
        std::fs::write(&broken, "[1, 2]").expect("broken.json");
        assert!(matches!(
            Vocabulary::read(&broken, None, None),
            Err(InferError::Corrupt(_))
        ));
        let bad_merges = dir.path().join("bad.txt");
        std::fs::write(&bad_merges, "#version: 0.2\nh e\nhel\n").expect("bad.txt");
        assert!(matches!(
            Vocabulary::read(&vocab, Some(bad_merges.as_path()), None),
            Err(InferError::Corrupt(_))
        ));
    }

    #[test]
    fn han_and_kana_are_written_without_spaces_and_hangul_is_not() {
        for c in ['中', '文', 'あ', 'カ', 'ー', '々', 'ｶ', '\u{20000}'] {
            assert!(is_cjk(c), "{c}");
        }
        for c in ['한', 'ㄱ', 'a', 'Z', '1', ' ', '，', '。', 'é'] {
            assert!(!is_cjk(c), "{c}");
        }
    }
}
