//! The changes that the Transcription window makes to a transcript (video spec §12.3: Edit,
//! Delete, Undelete, Assign To, Replace), each refused where it does not fit the words, and the
//! text of a transcript as the window shows it (`Transcript::changed`, `Transcript::text`).
//!
//! No bound of these tests is guessed: every value they hold is exact.

#![allow(
    clippy::float_cmp,
    reason = "the confidence that words made one keep is one of theirs, to the bit"
)]

use columbina_model::transcript::{Transcript, TranscriptChange, Word, TRANSCRIPT_VERSION};
use columbina_model::OpError;
use serde_json::json;

/// What a change that does not fit the words is refused with.
const REFUSED: OpError = OpError::OutOfRange { what: "transcript" };

/// A word said from `start_ms` to `end_ms`.
fn word(text: &str, start_ms: i64, end_ms: i64) -> Word {
    Word {
        start_us: start_ms * 1000,
        end_us: end_ms * 1000,
        text: text.to_owned(),
        confidence: 1.0,
        joined: false,
        silence: false,
        deleted: false,
        speaker: None,
    }
}

/// A word written right after the one before it (Chinese, punctuation).
fn joined(text: &str, start_ms: i64, end_ms: i64) -> Word {
    Word {
        joined: true,
        ..word(text, start_ms, end_ms)
    }
}

/// A pause between words.
fn silence(start_ms: i64, end_ms: i64) -> Word {
    Word {
        silence: true,
        ..word("", start_ms, end_ms)
    }
}

/// A transcript of `words`, in `sentences`.
fn transcript(words: Vec<Word>, sentences: Vec<[u32; 2]>) -> Transcript {
    Transcript {
        version: TRANSCRIPT_VERSION,
        kind: "transcript".to_owned(),
        media: "0".repeat(64),
        language: "en".to_owned(),
        engine: "test".to_owned(),
        words,
        sentences,
    }
}

/// "I live in New York. (...) It is big.", in two sentences.
fn city() -> Transcript {
    transcript(
        vec![
            word("I", 0, 200),
            word("live", 200, 500),
            word("in", 500, 650),
            word("New", 650, 900),
            word("York.", 900, 1300),
            silence(1300, 2000),
            word("It", 2000, 2200),
            word("is", 2200, 2400),
            word("big.", 2400, 2800),
        ],
        vec![[0, 6], [6, 9]],
    )
}

/// "我们今天好", a character a word.
fn chinese() -> Transcript {
    transcript(
        vec![
            word("我", 0, 100),
            joined("们", 100, 200),
            joined("今", 200, 300),
            joined("天", 300, 400),
            joined("好", 400, 500),
        ],
        vec![[0, 5]],
    )
}

/// The texts of the words of `transcript`.
fn texts(transcript: &Transcript) -> Vec<&str> {
    transcript
        .words
        .iter()
        .map(|word| word.text.as_str())
        .collect()
}

fn replace(find: &str, with: &str, whole: bool) -> TranscriptChange {
    TranscriptChange::Replace {
        find: find.to_owned(),
        with: with.to_owned(),
        whole,
    }
}

#[test]
fn an_edited_word_takes_its_text_without_the_space_at_its_ends_and_keeps_all_else() {
    let mut before = city();
    before.words[3].speaker = Some("sp-1".to_owned());
    before.words[3].confidence = 0.5;
    let after = before
        .changed(&[TranscriptChange::Text {
            word: 3,
            text: "  Old ".to_owned(),
        }])
        .unwrap();
    let mut expected = before.clone();
    expected.words[3].text = "Old".to_owned();
    assert_eq!(after, expected);
}

#[test]
fn an_edit_of_no_word_of_a_silence_or_of_a_text_that_no_word_may_have_is_refused() {
    let edit = |word: u32, text: &str| {
        city().changed(&[TranscriptChange::Text {
            word,
            text: text.to_owned(),
        }])
    };
    assert_eq!(edit(9, "Far"), Err(REFUSED));
    assert_eq!(edit(5, "Far"), Err(REFUSED));
    assert_eq!(edit(3, "   "), Err(REFUSED));
    assert_eq!(edit(3, &"a".repeat(201)), Err(REFUSED));
    assert_eq!(edit(3, "a\nb"), Err(REFUSED));
    assert_eq!(
        texts(&edit(3, &"a".repeat(200)).unwrap())[3],
        "a".repeat(200)
    );
}

#[test]
fn delete_strikes_words_and_silences_out_and_undelete_takes_them_back() {
    let struck = city()
        .changed(&[TranscriptChange::Delete { from: 4, to: 7 }])
        .unwrap();
    let flags: Vec<bool> = struck.words.iter().map(|word| word.deleted).collect();
    assert_eq!(
        flags,
        [false, false, false, false, true, true, true, false, false]
    );
    let back = struck
        .changed(&[TranscriptChange::Undelete { from: 5, to: 6 }])
        .unwrap();
    let flags: Vec<bool> = back.words.iter().map(|word| word.deleted).collect();
    assert_eq!(
        flags,
        [false, false, false, false, true, false, true, false, false]
    );
    let all_back = back
        .changed(&[TranscriptChange::Undelete { from: 0, to: 9 }])
        .unwrap();
    assert_eq!(all_back, city());
}

#[test]
fn a_range_that_is_empty_reversed_or_past_the_last_word_is_refused() {
    let refused = [
        TranscriptChange::Delete { from: 3, to: 3 },
        TranscriptChange::Delete { from: 4, to: 2 },
        TranscriptChange::Undelete { from: 0, to: 10 },
        TranscriptChange::Speaker {
            from: 8,
            to: 10,
            speaker: None,
        },
    ];
    for change in refused {
        assert_eq!(
            city().changed(std::slice::from_ref(&change)),
            Err(REFUSED),
            "{change:?}"
        );
    }
    let whole = city()
        .changed(&[TranscriptChange::Delete { from: 0, to: 9 }])
        .unwrap();
    assert_eq!(whole.text(false, true), "");
}

#[test]
fn assign_to_gives_a_range_its_speaker_but_its_silences_and_none_takes_it_away() {
    let given = city()
        .changed(&[TranscriptChange::Speaker {
            from: 3,
            to: 8,
            speaker: Some("sp-a1b2c3d4".to_owned()),
        }])
        .unwrap();
    let speakers: Vec<Option<&str>> = given
        .words
        .iter()
        .map(|word| word.speaker.as_deref())
        .collect();
    let a = Some("sp-a1b2c3d4");
    assert_eq!(
        speakers,
        [None, None, None, a, a, None, a, a, None],
        "the silence keeps none"
    );
    let taken = given
        .changed(&[TranscriptChange::Speaker {
            from: 0,
            to: 9,
            speaker: None,
        }])
        .unwrap();
    assert_eq!(taken, city());
}

#[test]
fn assign_to_an_id_that_no_speaker_may_have_is_refused() {
    for id in [String::new(), "$speaker".to_owned(), "s".repeat(65)] {
        let change = TranscriptChange::Speaker {
            from: 0,
            to: 2,
            speaker: Some(id),
        };
        assert_eq!(
            city().changed(std::slice::from_ref(&change)),
            Err(REFUSED),
            "{change:?}"
        );
    }
    let longest = TranscriptChange::Speaker {
        from: 0,
        to: 2,
        speaker: Some("s".repeat(64)),
    };
    assert_eq!(
        city().changed(&[longest]).unwrap().words[0]
            .speaker
            .as_deref(),
        Some("s".repeat(64).as_str())
    );
}

#[test]
fn replace_gives_each_word_that_it_touches_its_new_text_and_finds_it_whatever_its_case() {
    let wheel = transcript(
        vec![
            word("the", 0, 100),
            word("colour", 100, 200),
            word("of", 200, 300),
            word("the", 300, 400),
            word("COLOUR", 400, 500),
            word("Colours.", 500, 600),
        ],
        vec![[0, 6]],
    );
    let after = wheel.changed(&[replace("Colour", "color", false)]).unwrap();
    assert_eq!(
        texts(&after),
        ["the", "color", "of", "the", "color", "colors."],
        "what is found is found whatever the case of its letters, and its new text is written \
         in the case given"
    );
    assert_eq!(after.words[5].start_us, 500_000);
    assert_eq!(after.words[5].end_us, 600_000);
    assert_eq!(after.sentences, wheel.sentences);
}

#[test]
fn replace_of_a_word_by_itself_in_another_case_changes_its_case() {
    let after = city().changed(&[replace("i", "I", true)]).unwrap();
    assert_eq!(after, city(), "the word I is already written so");
    let lower = city().changed(&[replace("BIG", "big", true)]).unwrap();
    assert_eq!(lower, city());
    let upper = city().changed(&[replace("big", "BIG", true)]).unwrap();
    assert_eq!(texts(&upper)[8], "BIG.");
}

#[test]
fn replace_of_whole_words_passes_over_words_that_only_hold_what_it_finds() {
    let words = transcript(
        vec![
            word("in", 0, 100),
            word("inside", 100, 200),
            word("within", 200, 300),
            word("in,", 300, 400),
        ],
        vec![[0, 4]],
    );
    let whole = words.changed(&[replace("in", "on", true)]).unwrap();
    assert_eq!(texts(&whole), ["on", "inside", "within", "on,"]);
    let within = words.changed(&[replace("in", "on", false)]).unwrap();
    assert_eq!(texts(&within), ["on", "onside", "withon", "on,"]);
}

#[test]
fn replace_across_words_makes_them_one_word_of_their_times_and_the_sentences_follow() {
    let after = city()
        .changed(&[replace(" New York ", "Boston", true)])
        .unwrap();
    assert_eq!(
        texts(&after),
        ["I", "live", "in", "Boston.", "", "It", "is", "big."]
    );
    assert_eq!(after.words[3].start_us, 650_000);
    assert_eq!(after.words[3].end_us, 1_300_000);
    assert_eq!(after.sentences, [[0, 5], [5, 8]]);
    assert_eq!(
        after.text(false, true),
        "I live in Boston. (...) It is big."
    );
}

#[test]
fn words_made_one_take_the_lowest_of_their_confidences_and_the_speaker_of_the_first() {
    let mut before = city();
    before.words[3].confidence = 0.9;
    before.words[3].speaker = Some("sp-1".to_owned());
    before.words[4].confidence = 0.4;
    before.words[4].speaker = Some("sp-2".to_owned());
    let after = before
        .changed(&[replace("New York", "Boston", false)])
        .unwrap();
    assert_eq!(after.words[3].confidence, 0.4);
    assert_eq!(after.words[3].speaker.as_deref(), Some("sp-1"));
}

#[test]
fn replace_reaches_across_no_silence_and_no_deleted_word_and_leaves_deleted_words_alone() {
    let paused = transcript(
        vec![
            word("New", 0, 300),
            silence(300, 1000),
            word("York", 1000, 1400),
        ],
        vec![[0, 3]],
    );
    assert_eq!(
        paused.changed(&[replace("New York", "Boston", false)]),
        Ok(paused.clone())
    );
    let mut struck = transcript(
        vec![
            word("New", 0, 300),
            word("uh", 300, 500),
            word("York", 500, 900),
            word("York", 900, 1300),
        ],
        vec![[0, 4]],
    );
    struck.words[1].deleted = true;
    struck.words[3].deleted = true;
    let after = struck.changed(&[replace("York", "Boston", false)]).unwrap();
    assert_eq!(texts(&after), ["New", "uh", "Boston", "York"]);
}

#[test]
fn replace_of_chinese_characters_makes_the_characters_that_it_spans_one_word() {
    let after = chinese().changed(&[replace("今天", "明天", true)]).unwrap();
    assert_eq!(texts(&after), ["我", "们", "明天", "好"]);
    assert!(after.words[2].joined);
    assert_eq!(after.words[2].start_us, 200_000);
    assert_eq!(after.words[2].end_us, 400_000);
    assert_eq!(after.sentences, [[0, 4]]);
    assert_eq!(after.text(false, false), "我们明天好");
}

#[test]
fn replace_that_would_leave_a_word_without_text_or_finds_nothing_or_a_control_is_refused() {
    assert_eq!(
        city().changed(&[replace("New York.", "", false)]),
        Err(REFUSED)
    );
    assert_eq!(city().changed(&[replace("   ", "x", false)]), Err(REFUSED));
    assert_eq!(
        city().changed(&[replace("York", "a\tb", false)]),
        Err(REFUSED)
    );
    assert_eq!(
        city().changed(&[replace("York", &"y".repeat(201), false)]),
        Err(REFUSED)
    );
    let points = city().changed(&[replace(".", "", false)]).unwrap();
    assert_eq!(points.text(false, false), "I live in New York It is big");
}

#[test]
fn replace_by_what_it_finds_or_of_what_is_not_there_changes_nothing() {
    assert_eq!(
        city().changed(&[replace("New York", "New York", false)]),
        Ok(city())
    );
    assert_eq!(
        city().changed(&[replace("Paris", "Rome", false)]),
        Ok(city())
    );
}

#[test]
fn changes_apply_in_order_each_to_what_the_one_before_left() {
    let after = city()
        .changed(&[
            replace("New York", "Boston", true),
            TranscriptChange::Delete { from: 3, to: 4 },
        ])
        .unwrap();
    assert_eq!(after.words[3].text, "Boston.");
    assert!(after.words[3].deleted);
    assert_eq!(after.text(false, true), "I live in (...) It is big.");
    assert_eq!(
        city().changed(&[
            TranscriptChange::Delete { from: 0, to: 1 },
            TranscriptChange::Delete { from: 0, to: 10 },
        ]),
        Err(REFUSED)
    );
}

#[test]
fn the_text_joins_words_by_a_space_but_joined_ones_and_shows_silences_where_asked() {
    assert_eq!(
        city().text(false, true),
        "I live in New York. (...) It is big."
    );
    assert_eq!(city().text(false, false), "I live in New York. It is big.");
    let paused = transcript(
        vec![
            word("你", 0, 100),
            joined("好", 100, 200),
            silence(200, 900),
            joined("世", 900, 1000),
            joined("界", 1000, 1100),
        ],
        vec![[0, 5]],
    );
    assert_eq!(paused.text(false, true), "你好 (...) 世界");
    assert_eq!(paused.text(false, false), "你好世界");
}

#[test]
fn the_text_leaves_deleted_words_out_unless_asked_and_joins_to_the_word_shown_before() {
    let struck = city()
        .changed(&[TranscriptChange::Delete { from: 3, to: 5 }])
        .unwrap();
    assert_eq!(struck.text(false, true), "I live in (...) It is big.");
    assert_eq!(
        struck.text(true, true),
        "I live in New York. (...) It is big."
    );
    let mut hello = transcript(
        vec![
            word("Hello", 0, 300),
            word("there", 300, 600),
            joined(",", 600, 650),
        ],
        vec![[0, 3]],
    );
    hello.words[1].deleted = true;
    assert_eq!(hello.text(false, false), "Hello,");
    assert_eq!(hello.text(true, false), "Hello there,");
}

#[test]
fn the_changes_of_the_window_are_read_from_their_json() {
    let changes: Vec<TranscriptChange> = serde_json::from_value(json!([
        {"kind": "text", "word": 0, "text": "We"},
        {"kind": "delete", "from": 1, "to": 2},
        {"kind": "undelete", "from": 1, "to": 2},
        {"kind": "speaker", "from": 0, "to": 3, "speaker": "sp-1"},
        {"kind": "speaker", "from": 0, "to": 3, "speaker": null},
        {"kind": "replace", "find": "live", "with": "lived"},
        {"kind": "replace", "find": "is", "with": "was", "whole": true},
    ]))
    .unwrap();
    assert_eq!(
        changes[3],
        TranscriptChange::Speaker {
            from: 0,
            to: 3,
            speaker: Some("sp-1".to_owned()),
        }
    );
    assert_eq!(changes[5], replace("live", "lived", false));
    let after = city().changed(&changes).unwrap();
    assert_eq!(
        after.text(false, true),
        "We lived in New York. (...) It was big."
    );
    assert!(after.words[2].speaker.is_none());
}
