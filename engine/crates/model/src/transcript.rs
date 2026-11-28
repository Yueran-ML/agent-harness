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
