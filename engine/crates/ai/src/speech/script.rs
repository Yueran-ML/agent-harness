//! `IntelliScript` (video spec §12.6, Reference Manual 20, pp. 856–857): the sentences of a
//! script found among what media say, so that the best take of each is laid on a new timeline
//! in the order of the script, and the other takes under it on tracks that are off.
//!
//! # Sentences and units
//!
//! A script is the plain text of what is said. Its sentences end at a full stop, a question mark
//! or an exclamation mark, Latin or CJK (`。.!?！？`), and at a blank line: a run of such marks,
//! and the closing quotes and brackets after them, stay with their sentence, and a full stop
//! between two digits is a decimal point. A sentence that says nothing is dropped.
//!
//! Text is matched by its units: in lower case, its full-width forms folded to their half-width
//! ones, its punctuation taken away. A character of Han or of kana is a unit of its own; any
//! other run of letters and digits between spaces or punctuation is one, an apostrophe or a
//! hyphen within it joining it (`don't` is `dont`). Korean is so matched by its words. The words
//! of a transcript are made units the same way, each unit keeping the place of its word; a
//! silence, and a word struck out of the transcript, have none.
//!
//! # Takes
//!
//! A sentence is found in a transcript by local alignment of their units (Smith–Waterman: a unit
//! that matches scores [`MATCH`], one that does not [`MISMATCH`], a unit of either left out
//! [`GAP`]): the stretch of what is said that scores best, which begins and ends with a unit that
//! matches. Its score is the mean of the share that the alignment scores of the most that the
//! sentence could, and of the Jaccard index of the units of the sentence and of the stretch: a
//! take that says the sentence word for word scores 1, one that leaves a word out or says
//! another in its place less, and one that says something else nothing at all.
//!
//! Each transcript gives a sentence its best stretch, its take there, where it scores [`LEAST`]
//! or more. The best take of a sentence is the one that scores most (of two that score the same,
//! the one of the transcript given first, then the one said first); the others that score
//! [`ALTERNATE`] of it or more are its alternatives, best first.

use std::collections::HashSet;

use clavilux_model::transcript::Transcript;

/// What a unit of a sentence that matches a unit said scores.
pub const MATCH: i32 = 2;

/// What a unit of a sentence aligned with another unit said scores.
pub const MISMATCH: i32 = -1;

/// What a unit of either left out of an alignment scores.
pub const GAP: i32 = -1;

/// The share of the score of the best take of a sentence that another take scores at least to
/// be laid as an alternative.
pub const ALTERNATE: f64 = 0.5;

/// The least that a take of a sentence scores: below it, what was said is not the sentence. A
/// guess, until scripts of the author's are tried.
pub const LEAST: f64 = 0.3;

/// The marks that end a sentence of a script.
const ENDS: [char; 6] = ['。', '.', '!', '?', '！', '？'];

/// The quotes and brackets that close what a sentence says, and stay with it after its end.
const CLOSING: [char; 12] = [
    '"', '\'', '”', '’', ')', '）', ']', '」', '』', '】', '》', '〉',
];

/// The marks within a word that join it rather than part it: apostrophes and hyphens.
const JOINERS: [char; 6] = ['\'', '’', '‘', '-', '‐', '‑'];

/// A sentence of a script: as it is written, and its units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sentence {
    /// As written, its spaces and line breaks made single spaces.
    pub text: String,
    /// Its units (see the module).
    pub units: Vec<String>,
}

/// The sentences of `script`, in its order (see the module).
#[must_use]
pub fn sentences(script: &str) -> Vec<Sentence> {
    let mut found = Vec::new();
    for paragraph in paragraphs(script) {
        for text in cut(&paragraph) {
            let units = units(&text);
            if !units.is_empty() {
                found.push(Sentence { text, units });
            }
        }
    }
    found
}

/// The paragraphs of `script`: its lines between blank lines, joined by line breaks.
fn paragraphs(script: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut paragraph = String::new();
    for line in script.lines() {
        if line.trim().is_empty() {
            if !paragraph.is_empty() {
                found.push(std::mem::take(&mut paragraph));
            }
            continue;
        }
        if !paragraph.is_empty() {
            paragraph.push('\n');
        }
        paragraph.push_str(line);
    }
    if !paragraph.is_empty() {
        found.push(paragraph);
    }
    found
}

/// The sentences of a paragraph, as written.
fn cut(paragraph: &str) -> Vec<String> {
    let chars: Vec<char> = paragraph.chars().collect();
    let mut found = Vec::new();
    let mut current = String::new();
    let mut at = 0;
    while at < chars.len() {
        current.push(chars[at]);
        at += 1;
        if !ends_at(&chars, at - 1) {
            continue;
        }
        while at < chars.len() && (ENDS.contains(&chars[at]) || CLOSING.contains(&chars[at])) {
            current.push(chars[at]);
            at += 1;
        }
        push_sentence(&mut found, &current);
        current.clear();
    }
    push_sentence(&mut found, &current);
    found
}

/// Whether the character at `at` ends a sentence: a mark of [`ENDS`], but a full stop between
/// two digits.
fn ends_at(chars: &[char], at: usize) -> bool {
    let Some(&mark) = chars.get(at) else {
        return false;
    };
    if !ENDS.contains(&mark) {
        return false;
    }
    if mark != '.' {
        return true;
    }
    if chars
        .get(at + 1)
        .is_some_and(|c| !c.is_whitespace() && !CLOSING.contains(c) && !ENDS.contains(c))
    {
        return false;
    }
    let beginning = chars[..at]
        .iter()
        .rposition(|c| !(c.is_ascii_alphabetic() || *c == '.'))
        .map_or(0, |i| i + 1);
    !abbreviation(&chars[beginning..=at].iter().collect::<String>())
}

pub(super) fn abbreviation(word: &str) -> bool {
    let Some(bare) = word
        .trim_start_matches(['"', '\'', '‘', '“', '('])
        .strip_suffix('.')
    else {
        return false;
    };
    (bare.len() == 1 && bare.as_bytes()[0].is_ascii_alphabetic())
        || matches!(
            bare.to_ascii_lowercase().as_str(),
            "mr" | "mrs" | "ms" | "dr" | "prof" | "st" | "vs" | "e.g" | "i.e" | "u.s"
        )
}

/// `text` as a sentence of `found`, its runs of spaces and line breaks made one space, where it
/// is not blank.
fn push_sentence(found: &mut Vec<String>, text: &str) {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !text.is_empty() {
        found.push(text);
    }
}

/// The units of `text` (see the module).
#[must_use]
pub fn units(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut word = String::new();
    for c in text.chars().map(folded) {
        if c.is_alphanumeric() && by_character(c) {
            flush(&mut found, &mut word);
            found.push(c.to_lowercase().collect());
        } else if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        } else if !JOINERS.contains(&c) {
            flush(&mut found, &mut word);
        }
    }
    flush(&mut found, &mut word);
    found
}

/// The word gathered so far made a unit of `found`, where there is one.
fn flush(found: &mut Vec<String>, word: &mut String) {
    if !word.is_empty() {
        found.push(std::mem::take(word));
    }
}

/// `c` in its half-width form: a full-width form of ASCII folded to it, and the ideographic
/// space to a space.
fn folded(c: char) -> char {
    match u32::from(c) {
        full @ 0xFF01..=0xFF5E => char::from_u32(full - 0xFEE0).unwrap_or(c),
        0x3000 => ' ',
        _ => c,
    }
}

/// Whether `c` is of a script whose text is matched by its characters: Han and kana.
fn by_character(c: char) -> bool {
    matches!(
        u32::from(c),
        0x3040..=0x30FF
            | 0x31F0..=0x31FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF66..=0xFF9F
            | 0x2_0000..=0x2_FFFF
    )
}

/// What a transcript says, as units (see the module): each unit, and the place of the word of
/// the transcript that it is of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    /// The units, in the order said.
    pub units: Vec<String>,
    /// The place of the word of each unit among the words of the transcript.
    pub words: Vec<u32>,
}

impl Said {
    /// What `transcript` says: the units of its words, its silences and the words struck out of
    /// it left out.
    #[must_use]
    pub fn of(transcript: &Transcript) -> Said {
        let mut said = Said::default();
        for (index, word) in (0_u32..).zip(&transcript.words) {
            if word.silence || word.deleted {
                continue;
            }
            for unit in units(&word.text) {
                said.units.push(unit);
                said.words.push(index);
            }
        }
        said
    }
}

/// The best local alignment of a sentence with what was said: its score, and the first and the
/// last unit said that it takes, both matching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aligned {
    /// What it scores ([`MATCH`], [`MISMATCH`], [`GAP`]).
    pub score: i32,
    /// The first unit said that it takes.
    pub first: usize,
    /// The last.
    pub last: usize,
}

/// The best local alignment of the units of `sentence` with those of `said` (Smith–Waterman);
/// none where no unit of the two matches. Of two that score the same, the one that ends first.
#[must_use]
pub fn aligned(sentence: &[String], said: &[String]) -> Option<Aligned> {
    let width = said.len() + 1;
    // Of each cell, the best that an alignment ending there scores, and the unit said that it
    // begins at: the row above, and the row of the unit of the sentence.
    let mut above: Vec<(i32, usize)> = vec![(0, 0); width];
    let mut row: Vec<(i32, usize)> = vec![(0, 0); width];
    let mut best: Option<Aligned> = None;
    for unit in sentence {
        row[0] = (0, 0);
        for (column, heard) in said.iter().enumerate() {
            let at = column + 1;
            let (corner, begun) = above[column];
            let step = if heard == unit { MATCH } else { MISMATCH };
            let diagonal = (corner + step, if corner > 0 { begun } else { column });
            let up = (above[at].0 + GAP, above[at].1);
            let left = (row[column].0 + GAP, row[column].1);
            let mut cell = (0, at);
            for candidate in [diagonal, up, left] {
                if candidate.0 > cell.0 {
                    cell = candidate;
                }
            }
            row[at] = cell;
            if cell.0 > best.map_or(0, |best| best.score) {
                best = Some(Aligned {
                    score: cell.0,
                    first: cell.1,
                    last: column,
                });
            }
        }
        std::mem::swap(&mut above, &mut row);
    }
    best
}

/// What an alignment `found` of `sentence` with `said` scores as a take (see the module): from
/// 0 to 1.
#[must_use]
pub fn score(sentence: &[String], said: &[String], found: Aligned) -> f64 {
    if sentence.is_empty() {
        return 0.0;
    }
    let most = f64::from(MATCH) * sentence.len() as f64;
    let share = (f64::from(found.score) / most).clamp(0.0, 1.0);
    let stretch = said.get(found.first..=found.last).unwrap_or_default();
    let ours: HashSet<&str> = sentence.iter().map(String::as_str).collect();
    let theirs: HashSet<&str> = stretch.iter().map(String::as_str).collect();
    let either = ours.union(&theirs).count();
    let jaccard = if either == 0 {
        0.0
    } else {
        ours.intersection(&theirs).count() as f64 / either as f64
    };
    f64::midpoint(share, jaccard)
}

/// A take of a sentence: the words of a transcript that say it, and how well.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Take {
    /// The place of its transcript among those given.
    pub of: usize,
    /// The place of its first word among the words of its transcript.
    pub first: u32,
    /// The place of its last.
    pub last: u32,
    /// What it scores, from [`LEAST`] to 1.
    pub score: f64,
}

/// The take of `sentence` in `said`, what the transcript at `of` says: its best stretch, where it
/// scores [`LEAST`] or more.
#[must_use]
pub fn take_in(sentence: &Sentence, said: &Said, of: usize) -> Option<Take> {
    let found = aligned(&sentence.units, &said.units)?;
    let score = score(&sentence.units, &said.units, found);
    if score < LEAST {
        return None;
    }
    Some(Take {
        of,
        first: *said.words.get(found.first)?,
        last: *said.words.get(found.last)?,
        score,
    })
}

/// The takes of each of `sentences` in what each transcript says (`said`, in the order of the
/// transcripts): of each sentence its best take first, then its alternatives, best first; none
/// where no transcript says it.
#[must_use]
pub fn takes(sentences: &[Sentence], said: &[Said]) -> Vec<Vec<Take>> {
    sentences
        .iter()
        .map(|sentence| {
            let mut found: Vec<Take> = said
                .iter()
                .enumerate()
                .flat_map(|(of, said)| {
                    // Split around each match at whole-word boundaries. Do not
                    // join words from opposite sides of an accepted take.
                    let mut takes = Vec::new();
                    let mut ranges = vec![(0, said.units.len())];
                    while let Some((start, end)) = ranges.pop() {
                        let words = &said.words[start..end];
                        let units = &said.units[start..end];
                        let Some(found) = aligned(&sentence.units, units) else {
                            continue;
                        };
                        let score = score(&sentence.units, units, found);
                        if score < LEAST {
                            continue;
                        }
                        let (first, last) = (words[found.first], words[found.last]);
                        takes.push(Take {
                            of,
                            first,
                            last,
                            score,
                        });
                        let before = start + words.partition_point(|&n| n < first);
                        let after = start + words.partition_point(|&n| n <= last);
                        if before > start {
                            ranges.push((start, before));
                        }
                        if after < end {
                            ranges.push((after, end));
                        }
                    }
                    takes
                })
                .collect();
            found.sort_by(|a, b| {
                b.score
                    .total_cmp(&a.score)
                    .then(a.of.cmp(&b.of))
                    .then(a.first.cmp(&b.first))
            });
            let best = found.first().map_or(0.0, |take| take.score);
            found.retain(|take| take.score >= ALTERNATE * best);
            found
        })
        .collect()
}

/// The stretch of media time that `take` of `transcript` is laid from: its first word's start to
/// its last word's end, with `lead_us` more on either side, but no further than where the word
/// said before it ends and where the one said after it begins (silences aside), nor before the
/// start of the media.
#[must_use]
pub fn span_us(transcript: &Transcript, take: &Take, lead_us: i64) -> Option<(i64, i64)> {
    let words = &transcript.words;
    let first = usize::try_from(take.first).ok()?;
    let last = usize::try_from(take.last).ok()?;
    let (start, end) = (words.get(first)?.start_us, words.get(last)?.end_us);
    let before = words[..first]
        .iter()
        .rev()
        .find(|word| !word.silence)
        .map_or(0, |word| word.end_us);
    let after = words
        .get(last + 1..)
        .unwrap_or_default()
        .iter()
        .find(|word| !word.silence)
        .map_or(i64::MAX, |word| word.start_us);
    let from = start.saturating_sub(lead_us).max(before.min(start)).max(0);
    let to = end.saturating_add(lead_us).min(after.max(end));
    (from < to).then_some((from, to))
}

#[cfg(test)]
mod tests {
    //! Bounds: the scores are compared within 1e-12 of the fractions counted by hand in the
    //! comments; no bound here is a guess.

    use super::*;
    use serde_json::json;

    /// How near a score is to the fraction that it is counted as.
    const NEAR: f64 = 1e-12;

    fn texts(found: &[Sentence]) -> Vec<&str> {
        found
            .iter()
            .map(|sentence| sentence.text.as_str())
            .collect()
    }

    fn owned(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// A transcript of `words`, one after another from 0, each lasting 400 ms with 100 ms
    /// between them; an empty text is a silence.
    fn transcript(words: &[&str]) -> Transcript {
        let said: Vec<serde_json::Value> = (0_i64..)
            .zip(words)
            .map(|(at, text)| {
                let mut word = json!({
                    "start_us": at * 500_000,
                    "end_us": at * 500_000 + 400_000,
                    "text": text,
                });
                if text.is_empty() {
                    word["silence"] = json!(true);
                }
                word
            })
            .collect();
        serde_json::from_value(json!({
            "version": 1,
            "kind": "transcript",
            "media": "d".repeat(64),
            "language": "en",
            "engine": "test",
            "words": said,
            "sentences": [[0, words.len()]],
        }))
        .expect("a transcript of the tests")
    }

    #[test]
    fn a_script_is_cut_into_sentences_at_their_marks_and_at_blank_lines() {
        let script =
            "Hello there. How are\nyou?\n\nI'm fine!  It costs 3.5 dollars.\n\nNo mark here\n\n\n";
        assert_eq!(
            texts(&sentences(script)),
            [
                "Hello there.",
                "How are you?",
                "I'm fine!",
                "It costs 3.5 dollars.",
                "No mark here"
            ]
        );
    }

    #[test]
    fn marks_in_a_run_and_closing_quotes_stay_with_their_sentence() {
        let script = "\"Really?!\" she said. 今天天气很好。我们去公园吧！「好的。」";
        assert_eq!(
            texts(&sentences(script)),
            [
                "\"Really?!\"",
                "she said.",
                "今天天气很好。",
                "我们去公园吧！",
                "「好的。」"
            ]
        );
        // A sentence of marks alone says nothing, and is dropped.
        assert_eq!(texts(&sentences("... !?")), [] as [&str; 0]);
    }

    #[test]
    fn units_are_lower_case_folded_and_without_punctuation() {
        assert_eq!(units("Hello, WORLD!"), ["hello", "world"]);
        assert_eq!(units("ＡＢＣ\u{3000}１２３"), ["abc", "123"]);
        assert_eq!(
            units("Don't stop - well-known."),
            ["dont", "stop", "wellknown"]
        );
        assert_eq!(units("Grüße, Ödön"), ["grüße", "ödön"]);
    }

    #[test]
    fn han_and_kana_are_units_by_character_and_latin_among_them_by_word() {
        assert_eq!(units("我用iPhone拍。"), ["我", "用", "iphone", "拍"]);
        assert_eq!(units("テスト・です"), ["テ", "ス", "ト", "で", "す"]);
        // Korean is matched by its words.
        assert_eq!(units("안녕하세요 여러분"), ["안녕하세요", "여러분"]);
    }

    #[test]
    fn what_a_transcript_says_leaves_its_silences_and_struck_words_out() {
        let mut talk = transcript(&["Hello,", "", "big", "world."]);
        talk.words[2].deleted = true;
        let said = Said::of(&talk);
        assert_eq!(said.units, owned(&["hello", "world"]));
        assert_eq!(said.words, [0, 3]);
    }

    #[test]
    fn the_best_stretch_begins_and_ends_with_a_unit_that_matches() {
        let sentence = owned(&["a", "b", "c", "d"]);
        // a b c d, word for word: 4 × 2.
        let exact = aligned(&sentence, &owned(&["x", "a", "b", "c", "d", "y"]));
        assert_eq!(
            exact,
            Some(Aligned {
                score: 8,
                first: 1,
                last: 4
            })
        );
        // c left out: 2 + 2 - 1 + 2.
        let short = aligned(&sentence, &owned(&["a", "b", "d", "z"]));
        assert_eq!(
            short,
            Some(Aligned {
                score: 5,
                first: 0,
                last: 2
            })
        );
        assert_eq!(aligned(&sentence, &owned(&["x", "y"])), None);
        assert_eq!(aligned(&sentence, &[]), None);
    }

    #[test]
    fn a_take_word_for_word_scores_one_and_one_with_a_word_changed_less() {
        let sentence = owned(&["the", "quick", "brown", "fox"]);
        let said = owned(&["the", "quick", "red", "fox"]);
        let found = aligned(&sentence, &said).expect("an alignment");
        // 2 + 2 - 1 + 2 of 8 is 5/8; 3 of 5 units in either is 3/5; their mean 0.6125.
        assert!((score(&sentence, &said, found) - 0.6125).abs() < NEAR);
        let exact = aligned(&sentence, &sentence).expect("an alignment");
        assert!((score(&sentence, &sentence, exact) - 1.0).abs() < NEAR);
    }

    #[test]
    fn the_best_take_of_a_sentence_comes_first_and_the_close_ones_after_it() {
        let found = sentences("The quick brown fox. Nobody says this.");
        let said = [
            Said::of(&transcript(&["so", "the", "quick", "red", "fox"])),
            Said::of(&transcript(&["the", "quick", "brown", "fox", "jumps"])),
            Said::of(&transcript(&["something", "else", "entirely"])),
        ];
        let takes = takes(&found, &said);
        assert_eq!(takes.len(), 2);
        let of: Vec<(usize, u32, u32)> = takes[0]
            .iter()
            .map(|take| (take.of, take.first, take.last))
            .collect();
        // The word-for-word take of the second transcript, then the first's (0.6125 of 1).
        assert_eq!(of, [(1, 0, 3), (0, 1, 4)]);
        assert!((takes[0][0].score - 1.0).abs() < NEAR);
        assert_eq!(takes[1], [] as [Take; 0]);
    }

    #[test]
    fn a_take_far_below_the_best_is_no_alternative() {
        let found = sentences("one two three four five six seven eight.");
        let said = [
            Said::of(&transcript(&[
                "one", "two", "three", "four", "five", "six", "seven", "eight",
            ])),
            // Two words of eight: 4/16 and 2/8, 0.25, below the least a take scores.
            Said::of(&transcript(&["one", "two"])),
        ];
        let takes = takes(&found, &said);
        assert_eq!(takes[0].len(), 1);
        assert_eq!(takes[0][0].of, 0);
    }

    #[test]
    fn a_take_is_laid_with_a_lead_but_not_into_the_words_beside_it() {
        // Words at 0–0.4, 0.5–0.9 (a silence), 1.0–1.4, 1.5–1.9 s.
        let talk = transcript(&["before", "", "said", "after"]);
        let take = Take {
            of: 0,
            first: 2,
            last: 2,
            score: 1.0,
        };
        // 120 ms more on either side: into the silence before it, and up to the word after it.
        assert_eq!(span_us(&talk, &take, 120_000), Some((880_000, 1_500_000)));
        let first = Take {
            first: 0,
            last: 0,
            ..take
        };
        assert_eq!(span_us(&talk, &first, 120_000), Some((0, 520_000)));
    }
}
