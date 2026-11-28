//! The transcripts of media and the speakers of a project (Audio Transcription and Speaker
//! Detection, Reference Manual 20, pp. 852–862).
//!
//! The project names the transcript of media by the digest of an analysis ([`TranscriptRef`], in
//! [`crate::ai::MediaAi`]): its words are the compact JSON of a [`Transcript`] in the project's
//! pixel store, read by [`Transcript::from_bytes`] and written by [`Transcript::to_bytes`], whose
//! bytes are what is hashed. The speakers are the project's ([`Speaker`], in
//! [`crate::ai::ProjectAi`]), named once for every transcript; their voice prints are an analysis
//! too ([`VoicePrints`]). Every time here is in media time: microseconds from the media's origin,
//! the start of its first picture for media with a picture, else its first sample.

use serde::{Deserialize, Serialize};

use crate::ai::{
    analysis_bytes, analysis_of, chars_within, check_id, is_false, is_hex, range, DIGEST_DIGITS,
};
use crate::ops::OpError;
use crate::project::Id;

/// The version of the transcripts that the engine writes and reads.
pub const TRANSCRIPT_VERSION: u32 = 1;

/// The version of the voice prints that the engine writes and reads.
pub const VOICES_VERSION: u32 = 1;

/// The model of the voice prints, and its version.
pub const VOICES_MODEL: &str = "campplus_zh_en/1";

/// The least pause between words that is an item of its own, a silence, shown as "(...)": half
/// a second.
pub const SILENCE_US: i64 = 500_000;

/// The most characters of the language of a transcript.
pub const LONGEST_LANGUAGE: usize = 35;

/// The most characters of what made a transcript.
pub const LONGEST_ENGINE: usize = 200;

/// The most characters of the name of a speaker.
pub const LONGEST_NAME: usize = 100;

/// The kind of a transcript, as its JSON says it.
const KIND: &str = "transcript";

/// The kind of voice prints, as their JSON says it.
const VOICES_KIND: &str = "voices";

/// The transcript of media as the project names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranscriptRef {
    /// The SHA-256, 64 lowercase hexadecimal digits, of the transcript's JSON in the pixel store.
    pub digest: String,
    /// The language as a short BCP 47 tag (`zh`, `en`, `yue`), found or asked; empty where
    /// unknown. At most [`LONGEST_LANGUAGE`] characters.
    pub language: String,
    /// What made it: `qwen3` (Qwen3-ASR with the aligner) or `whisper`, with the models'
    /// versions (`qwen3_asr_06b/1+qwen3_aligner_06b/1`), 1 to [`LONGEST_ENGINE`] characters.
    pub engine: String,
    /// The digest of the identity of the media that it was made of (`Identity::digest`): a
    /// transcript of another file is shown as stale (`media.transcript` says `stale: true`).
    pub of: String,
    /// Whether its words were given speakers.
    #[serde(default, skip_serializing_if = "is_false")]
    pub speakers: bool,
}

impl TranscriptRef {
    /// Check it: its `digest` and `of` are 64 lowercase hexadecimal digits, its language has at
    /// most [`LONGEST_LANGUAGE`] characters, and its engine from 1 to [`LONGEST_ENGINE`].
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `transcript`.
    pub fn check(&self) -> Result<(), OpError> {
        let fits = is_hex(&self.digest, DIGEST_DIGITS)
            && is_hex(&self.of, DIGEST_DIGITS)
            && chars_within(&self.language, 0, LONGEST_LANGUAGE)
            && chars_within(&self.engine, 1, LONGEST_ENGINE);
        if fits {
            Ok(())
        } else {
            Err(range(KIND))
        }
    }
}

/// A speaker of the project (p. 852): shown as "Speaker 1", "Speaker 2" until named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speaker {
    /// 1 to 64 characters, unique among the speakers; chosen by whoever adds it (the job gives
    /// `sp-` and 8 hexadecimal digits of the digest of its voice print). The engine never makes
    /// one.
    pub id: Id,
    /// 0 to [`LONGEST_NAME`] characters; empty for the default name, which the page shows by its
    /// place.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl Speaker {
    /// Check it: an id of 1 to [`crate::ai::LONGEST_ID`] characters that does not start with
    /// `$`, and a name of at most [`LONGEST_NAME`] characters. That no two speakers have one id
    /// is checked of the project's ([`crate::ai::check_project`]).
    ///
    /// # Errors
    /// [`OpError::Dollar`] of an id that starts with `$`, else [`OpError::OutOfRange`] of
    /// `speaker`.
    pub fn check(&self) -> Result<(), OpError> {
        check_id("speaker", &self.id)?;
        if chars_within(&self.name, 0, LONGEST_NAME) {
            Ok(())
        } else {
            Err(range("speaker"))
        }
    }
}

/// The transcript of media, as the pixel store keeps it: its words in the order said, which do
/// not overlap and lie within the media's duration, the silences between them items of their
/// own; and its sentences.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transcript {
    /// Its version, [`TRANSCRIPT_VERSION`].
    pub version: u32,
    /// `transcript`.
    pub kind: String,
    /// The digest of the identity of the media.
    pub media: String,
    /// The language, as [`TranscriptRef::language`].
    pub language: String,
    /// What made it, as [`TranscriptRef::engine`].
    pub engine: String,
    /// Its words, and the silences between them.
    pub words: Vec<Word>,
    /// Sentences: first word and the word after the last, over `words`, covering them in order.
    pub sentences: Vec<[u32; 2]>,
}

/// A word of a transcript, or a silence between words.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    /// Where it begins, in media time.
    pub start_us: i64,
    /// Where it ends, in media time: after `start_us`.
    pub end_us: i64,
    /// As shown, punctuation attached; empty for a silence.
    pub text: String,
    /// How sure the model is of it, from 0 to 1: 1 where it is not written.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub confidence: f64,
    /// Written joined to the word before it, with no space (CJK, punctuation).
    #[serde(default, skip_serializing_if = "is_false")]
    pub joined: bool,
    /// A pause between words of at least [`SILENCE_US`], shown as "(...)".
    #[serde(default, skip_serializing_if = "is_false")]
    pub silence: bool,
    /// Struck out (Delete): left out of exports and of text cuts.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    /// The speaker: an id of the project's speakers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<Id>,
}

impl Transcript {
    /// The compact JSON that is stored, keys in the order of the fields: its bytes are what is
    /// hashed.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        analysis_bytes(self)
    }

    /// A transcript read from the JSON that is stored.
    ///
    /// # Errors
    /// A message where the bytes are not the JSON of an analysis, are that of another kind, of
    /// another version than [`TRANSCRIPT_VERSION`], or not that of a transcript.
    pub fn from_bytes(bytes: &[u8]) -> Result<Transcript, String> {
        analysis_of(bytes, KIND, TRANSCRIPT_VERSION)
    }
}

/// A change of a transcript that a client asks for (Edit, Delete, Undelete, Assign To and
/// Replace of the Transcription window). Words are counted from 0, silences among them, and a
/// range `from..to` is of the words from `from` to before `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TranscriptChange {
    /// Edit: the text of one word (not a silence), 1 to 200 characters.
    Text {
        /// The word.
        word: u32,
        /// Its new text.
        text: String,
    },
    /// Delete: words `from..to` struck out (silences too).
    Delete {
        /// The first word.
        from: u32,
        /// The word after the last.
        to: u32,
    },
    /// Undelete: words `from..to` struck out no more (silences too).
    Undelete {
        /// The first word.
        from: u32,
        /// The word after the last.
        to: u32,
    },
    /// Assign To: words `from..to` given `speaker` (an id of the project's speakers), or none.
    Speaker {
        /// The first word.
        from: u32,
        /// The word after the last.
        to: u32,
        /// The speaker, or none.
        speaker: Option<Id>,
    },
    /// Replace: every occurrence of `find` in the shown text of the words that are not deleted
    /// (`whole`: as whole words only; case is kept as given), each word hit set to its new text.
    Replace {
        /// What is found.
        find: String,
        /// What it is replaced with.
        with: String,
        /// Whether only whole words are found.
        #[serde(default)]
        whole: bool,
    },
}

/// The voice prints of the speakers of a project, as the pixel store keeps them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoicePrints {
    /// Its version, [`VOICES_VERSION`].
    pub version: u32,
    /// `voices`.
    pub kind: String,
    /// The model that made the prints, and its version: [`VOICES_MODEL`].
    pub model: String,
    /// The print of each speaker that has one.
    pub voices: Vec<Voice>,
}

/// The voice print of a speaker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Voice {
    /// The speaker: an id of the project's speakers.
    pub speaker: Id,
    /// 192 floats, L2-normalised: the mean of the prints of the windows it was made of.
    pub centroid: Vec<f32>,
    /// The windows it was made of.
    pub count: u32,
}

impl VoicePrints {
    /// The compact JSON that is stored, keys in the order of the fields: its bytes are what is
    /// hashed.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        analysis_bytes(self)
    }

    /// Voice prints read from the JSON that is stored.
    ///
    /// # Errors
    /// A message where the bytes are not the JSON of an analysis, are that of another kind, of
    /// another version than [`VOICES_VERSION`], or not that of voice prints.
    pub fn from_bytes(bytes: &[u8]) -> Result<VoicePrints, String> {
        analysis_of(bytes, VOICES_KIND, VOICES_VERSION)
    }
}

fn one() -> f64 {
    1.0
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    clippy::float_cmp,
    reason = "serde's skip_serializing_if passes the field by reference; 1 is written as 1"
)]
fn is_one(value: &f64) -> bool {
    *value == 1.0
}

/// What a silence is shown as in the text of a transcript, as the Transcription window shows it
/// (p. 852).
const SILENCE_SHOWN: &str = "(...)";

/// The most characters of the text of a word that a change gives it (§3.2: 1 to 200).
const LONGEST_WORD: usize = 200;

/// The most characters of the id of a speaker that a change gives words (§3.2: 1 to 64).
const LONGEST_SPEAKER: usize = 64;

impl Transcript {
    /// Changes of a client applied (§12.3), each to the transcript that the one before it left:
    /// the transcript as it then is.
    ///
    /// - `text` sets the text of one word that is not a silence, taken without the white space at
    ///   its ends: 1 to 200 characters, none of them a control character. Its times, its speaker
    ///   and whether it is deleted or joined stay as they were.
    /// - `delete` and `undelete` strike the words `from..to` out or back, silences among them.
    /// - `speaker` gives the words `from..to` the speaker named, or none; a silence among them
    ///   keeps none. Whether the speaker is one of the project's is the caller's to check.
    /// - `replace` finds `find` (taken without the white space at its ends) in the shown text of
    ///   the words that are neither deleted nor silences, as `text` writes them, the case of their
    ///   letters aside, and never across a deleted word or a silence: each occurrence, one after
    ///   another, is replaced by `with` (also taken without the white space at its ends), its case
    ///   kept as given. Where `whole`, only an occurrence whose ends are at the edges of words, or
    ///   beside a character that is no letter or digit, is taken. A word that an occurrence
    ///   touches is given its new text; words that one occurrence spans are made one word, from
    ///   the start of the first to the end of the last, of the speaker and the joining of the
    ///   first and the lowest of their confidences, so that no word is left without text: the
    ///   sentences then hold the words that are left. Where the new text of the words is what
    ///   they had, nothing changes.
    ///
    /// # Errors
    /// `OutOfRange { what: "transcript" }` where a change names a word or a range that is not in
    /// the words (a range that is empty, reversed or reaches past the last word), where `text`
    /// names a silence or gives a text that a word may not have, where `speaker` names an id
    /// that no speaker may have (empty, longer than 64 characters, or starting with `$`), where
    /// `replace` finds nothing to find or a control character, or where it would leave a word
    /// with no text or more than 200 characters. Nothing of the changes is applied then.
    pub fn changed(&self, changes: &[TranscriptChange]) -> Result<Transcript, crate::OpError> {
        let mut transcript = self.clone();
        for change in changes {
            apply_change(&mut transcript, change)?;
        }
        Ok(transcript)
    }

    /// The text as shown: words joined by a space unless `joined` (then written right after the
    /// word shown before them); deleted words left out unless `deleted`; silences as "(...)"
    /// where `silences`, with a space on either side, else left out.
    #[must_use]
    pub fn text(&self, deleted: bool, silences: bool) -> String {
        shown_text(&self.words, deleted, silences)
    }
}

/// The refusal of a change that names words that are not there, or that would leave the
/// transcript as no transcript may be.
fn out_of_words() -> crate::OpError {
    crate::OpError::OutOfRange { what: "transcript" }
}

/// One change applied to `transcript`.
///
/// # Errors
/// As [`Transcript::changed`].
fn apply_change(
    transcript: &mut Transcript,
    change: &TranscriptChange,
) -> Result<(), crate::OpError> {
    match change {
        TranscriptChange::Text { word, text } => change_text(&mut transcript.words, *word, text),
        TranscriptChange::Delete { from, to } => {
            change_struck(&mut transcript.words, *from, *to, true)
        }
        TranscriptChange::Undelete { from, to } => {
            change_struck(&mut transcript.words, *from, *to, false)
        }
        TranscriptChange::Speaker { from, to, speaker } => {
            change_speaker(&mut transcript.words, *from, *to, speaker.as_deref())
        }
        TranscriptChange::Replace { find, with, whole } => {
            change_replace(transcript, find, with, *whole)
        }
    }
}

/// The places of the words `from..to` of `words`.
///
/// # Errors
/// The range is empty or reversed, or reaches past the last word.
fn range_of(words: &[Word], from: u32, to: u32) -> Result<std::ops::Range<usize>, crate::OpError> {
    let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else {
        return Err(out_of_words());
    };
    if from < to && to <= words.len() {
        Ok(from..to)
    } else {
        Err(out_of_words())
    }
}

/// Whether `text` may be the text of a word: 1 to 200 characters, not all of them white space,
/// and none a control character (a line break would break the subtitles made of it).
fn is_word_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= LONGEST_WORD
        && !text.chars().any(char::is_control)
}

/// The change `text`: the text of the word at `word`, which is not a silence.
fn change_text(words: &mut [Word], word: u32, text: &str) -> Result<(), crate::OpError> {
    let text = text.trim();
    let Ok(at) = usize::try_from(word) else {
        return Err(out_of_words());
    };
    let Some(held) = words.get_mut(at).filter(|held| !held.silence) else {
        return Err(out_of_words());
    };
    if !is_word_text(text) {
        return Err(out_of_words());
    }
    text.clone_into(&mut held.text);
    Ok(())
}

/// The changes `delete` (where `deleted`) and `undelete`: the words `from..to` struck out or
/// back, silences among them.
fn change_struck(
    words: &mut [Word],
    from: u32,
    to: u32,
    deleted: bool,
) -> Result<(), crate::OpError> {
    let range = range_of(words, from, to)?;
    for word in &mut words[range] {
        word.deleted = deleted;
    }
    Ok(())
}

/// The change `speaker`: the words `from..to` that are not silences given `speaker`, or none.
fn change_speaker(
    words: &mut [Word],
    from: u32,
    to: u32,
    speaker: Option<&str>,
) -> Result<(), crate::OpError> {
    let range = range_of(words, from, to)?;
    if speaker.is_some_and(|id| {
        id.is_empty() || id.chars().count() > LONGEST_SPEAKER || id.starts_with('$')
    }) {
        return Err(out_of_words());
    }
    for word in words[range].iter_mut().filter(|word| !word.silence) {
        word.speaker = speaker.map(str::to_owned);
    }
    Ok(())
}

/// A run of words that a search reads together: words one after another that are neither
/// deleted nor silences, their shown text, and where each of them lies in it.
struct Searched {
    /// The place of the run's first word among the words of the transcript.
    first: usize,
    /// Its shown text, character by character.
    text: Vec<char>,
    /// Where each word of the run lies in `text`: its first character, and the one after its
    /// last. Only the spaces that join words lie outside them.
    spans: Vec<(usize, usize)>,
}

/// The runs of `words` that a search reads, in their order.
fn searched(words: &[Word]) -> Vec<Searched> {
    let mut runs: Vec<Searched> = Vec::new();
    let mut open = false;
    for (at, word) in words.iter().enumerate() {
        if word.deleted || word.silence || word.text.is_empty() {
            open = false;
            continue;
        }
        if !open {
            runs.push(Searched {
                first: at,
                text: Vec::new(),
                spans: Vec::new(),
            });
            open = true;
        }
        let Some(run) = runs.last_mut() else {
            continue;
        };
        if !run.spans.is_empty() && !word.joined {
            run.text.push(' ');
        }
        let start = run.text.len();
        run.text.extend(word.text.chars());
        run.spans.push((start, run.text.len()));
    }
    runs
}

/// Whether the characters `found` read as `find`, the case of their letters aside: each the same
/// character, or of the same lower case.
fn same_letters(found: &[char], find: &[char]) -> bool {
    found.len() == find.len()
        && found
            .iter()
            .zip(find)
            .all(|(a, b)| a == b || a.to_lowercase().eq(b.to_lowercase()))
}

/// Where `find` is in the text of `run`, the case of its letters aside, each occurrence after the
/// one before it: of whole words only, where `whole`.
fn occurrences(run: &Searched, find: &[char], whole: bool) -> Vec<(usize, usize)> {
    let mut starts = vec![false; run.text.len() + 1];
    let mut ends = vec![false; run.text.len() + 1];
    for &(start, end) in &run.spans {
        starts[start] = true;
        ends[end] = true;
    }
    let mut found = Vec::new();
    let mut at = 0;
    while at + find.len() <= run.text.len() {
        let end = at + find.len();
        if same_letters(&run.text[at..end], find)
            && (!whole || bounded(&run.text, &starts, &ends, at, end))
        {
            found.push((at, end));
            at = end;
        } else {
            at += 1;
        }
    }
    found
}

/// Whether the characters `at..end` of `text` are of whole words: each of their ends at the edge
/// of a word (`starts`, `ends`), or beside a character that is no letter or digit, or itself none.
fn bounded(text: &[char], starts: &[bool], ends: &[bool], at: usize, end: usize) -> bool {
    let opens = starts[at]
        || !text[at].is_alphanumeric()
        || at
            .checked_sub(1)
            .is_none_or(|before| !text[before].is_alphanumeric());
    let closes = ends[end]
        || !text[end - 1].is_alphanumeric()
        || text.get(end).is_none_or(|after| !after.is_alphanumeric());
    opens && closes
}

/// The words of a run that occurrences of a search touch, together where one word is touched by
/// two: the first and the last of them (places in the run) and the occurrences.
struct Hit {
    first: usize,
    last: usize,
    found: Vec<(usize, usize)>,
}

/// The place in its run of the word that the character at `position` of its text lies in (the
/// first that ends after it).
fn word_at(spans: &[(usize, usize)], position: usize) -> usize {
    spans.partition_point(|&(_, end)| end <= position)
}

/// The words that the occurrences `found` of a search touch in `run`, in their order.
fn hits(run: &Searched, found: &[(usize, usize)]) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    for &(at, end) in found {
        let first = word_at(&run.spans, at);
        let last = word_at(&run.spans, end - 1);
        if let Some(hit) = hits.last_mut().filter(|hit| first <= hit.last) {
            hit.last = hit.last.max(last);
            hit.found.push((at, end));
        } else {
            hits.push(Hit {
                first,
                last,
                found: vec![(at, end)],
            });
        }
    }
    hits
}

/// The text of the words of `hit` as their run shows them, and as it is with each of its
/// occurrences replaced by `with` (taken without the white space at its ends).
fn replaced(run: &Searched, hit: &Hit, with: &str) -> (String, String) {
    let start = run.spans[hit.first].0;
    let end = run.spans[hit.last].1;
    let old: String = run.text[start..end].iter().collect();
    let mut new = String::new();
    let mut at = start;
    for &(from, to) in &hit.found {
        new.extend(&run.text[at..from]);
        new.push_str(with);
        at = to;
    }
    new.extend(&run.text[at..end]);
    (old, new.trim().to_owned())
}

/// A word given a new text by a search, with the words after it up to `last` (places among the
/// words of the transcript) made one with it.
struct Merge {
    first: usize,
    last: usize,
    text: String,
}

/// The change `replace` (see [`Transcript::changed`]).
fn change_replace(
    transcript: &mut Transcript,
    find: &str,
    with: &str,
    whole: bool,
) -> Result<(), crate::OpError> {
    let (find, with) = (find.trim(), with.trim());
    if find.is_empty() || find.chars().any(char::is_control) || with.chars().any(char::is_control) {
        return Err(out_of_words());
    }
    let find: Vec<char> = find.chars().collect();
    let mut merges = Vec::new();
    for run in searched(&transcript.words) {
        let found = occurrences(&run, &find, whole);
        for hit in hits(&run, &found) {
            let (old, new) = replaced(&run, &hit, with);
            if new == old {
                continue;
            }
            if !is_word_text(&new) {
                return Err(out_of_words());
            }
            merges.push(Merge {
                first: run.first + hit.first,
                last: run.first + hit.last,
                text: new,
            });
        }
    }
    merged(transcript, merges);
    Ok(())
}

/// The merges of a search applied to `transcript`: each first word given its new text and the
/// end and the lowest confidence of the words made one with it, and those words taken away.
fn merged(transcript: &mut Transcript, merges: Vec<Merge>) {
    let mut gone = vec![false; transcript.words.len()];
    for merge in merges {
        let end_us = transcript.words[merge.last].end_us;
        let lowest = transcript.words[merge.first..=merge.last]
            .iter()
            .map(|word| word.confidence)
            .fold(f64::INFINITY, f64::min);
        let word = &mut transcript.words[merge.first];
        word.text = merge.text;
        word.end_us = end_us;
        word.confidence = lowest;
        for flag in &mut gone[merge.first + 1..=merge.last] {
            *flag = true;
        }
    }
    if gone.contains(&true) {
        without(transcript, &gone);
    }
}

/// `transcript` without the words that `gone` marks, each of which was made one with the word
/// kept before it; its sentences made to hold the words that are left, one after another, and
/// one that holds none of them taken away.
fn without(transcript: &mut Transcript, gone: &[bool]) {
    let words = std::mem::take(&mut transcript.words);
    let mut place = Vec::with_capacity(words.len());
    let mut kept = Vec::with_capacity(words.len());
    for (word, is_gone) in words.into_iter().zip(gone) {
        if *is_gone {
            place.push(kept.len().saturating_sub(1));
        } else {
            place.push(kept.len());
            kept.push(word);
        }
    }
    transcript.words = kept;
    let sentences = std::mem::take(&mut transcript.sentences);
    let mut end = 0;
    for [first, after] in sentences {
        let (Ok(first), Ok(after)) = (usize::try_from(first), usize::try_from(after)) else {
            continue;
        };
        let (Some(&start), Some(&last)) = (
            place.get(first),
            after.checked_sub(1).and_then(|last| place.get(last)),
        ) else {
            continue;
        };
        // A sentence that began within words made one begins after the word they became.
        let start = if gone[first] { start + 1 } else { start };
        let start = start.max(end);
        let stop = last + 1;
        if start < stop {
            transcript
                .sentences
                .push([sentence_place(start), sentence_place(stop)]);
            end = stop;
        }
    }
}

/// A place among the words of a transcript, as its sentences write it.
fn sentence_place(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

/// The text of `words` as [`Transcript::text`] shows it.
fn shown_text(words: &[Word], deleted: bool, silences: bool) -> String {
    let mut text = String::new();
    let mut after_silence = false;
    for word in words {
        if word.deleted && !deleted {
            continue;
        }
        let piece = if word.silence {
            SILENCE_SHOWN
        } else {
            word.text.as_str()
        };
        if (word.silence && !silences) || piece.is_empty() {
            continue;
        }
        if !text.is_empty() && (!word.joined || word.silence || after_silence) {
            text.push(' ');
        }
        text.push_str(piece);
        after_silence = word.silence;
    }
    text
}
