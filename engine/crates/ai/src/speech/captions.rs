//! Subtitles of what is said (spec §12.5, §3.8): the words of transcripts, laid on a timeline or
//! counted in frames of media, broken into subtitles by the project's Subtitles and
//! Transcription settings (Max Characters Per Line, Minimum Caption Duration, Maximum Characters
//! Per Second, and the Lines and Gap Between Subtitles of Create Subtitles from Audio: Reference
//! Manual 20, p. 161 and pp. 1090–1091), each subtitle with its words; subtitles read from
//! `SubRip` and `WebVTT` text; and subtitles written as that text.
//!
//! # Breaking
//!
//! The words are taken in their order; silences and words struck out are left out. A subtitle
//! ends after a word that ends a sentence (`。！？.!?…`, closing quotes and brackets after them
//! aside), before a pause of [`PAUSE_MS`] or more, where the speaker changes, and before a word
//! that would not fit: on at most `lines` lines of at most `max_line` characters (every
//! character counts one, those of CJK as any other), and within `max_per_second` characters a
//! second of the time from the subtitle's first word to that word's end. A line breaks at a
//! space, or between two characters of a script written without spaces (Han, kana), never inside
//! a word, before the punctuation joined to it, or after an opening bracket or quote: a run that
//! cannot be broken goes on a line of its own, however wide. A subtitle of two lines is laid so
//! that its longer line is as short as it can be, the second the longer where they tie.
//!
//! A subtitle shorter than `min_duration_ms` is lengthened into the time after it, up to the
//! start of the next less the gap. Where that is not enough, it is joined to the subtitle before
//! it, where the two follow each other within [`PAUSE_MS`], are said by one speaker, and fit
//! together on the lines and within the characters a second; else it stays as long as it can be.
//! [`MUSIC`] is shown over each run of music given, where no subtitle of speech is. Last,
//! `gap_frames` are left between each subtitle and the next: the first is cut short, and where it
//! would then last less than a frame, the second starts later.
//!
//! Each subtitle of speech gets its words (§3.8): which characters of its text each is, and its
//! frames from the subtitle's first, within the subtitle, in order, none over another.
//!
//! # Reading and writing
//!
//! A text is `WebVTT` where its first line is `WEBVTT` (a byte order mark before it aside), else
//! it is read as `SubRip`. A subtitle begins at each line of times (`start --> end`, hours left
//! out or not, a comma or a point before the milliseconds, settings after the end); its text is
//! the lines after it up to an empty line, the next line of times, or a number alone before one
//! (the index of the next). Tags are taken away (`<i>`, `<font …>`, `<v Name>`, `<c.class>`, and
//! the overrides `{\an8}` of `SubRip`), and the entities of `WebVTT` read (`&amp;`, `&lt;`,
//! `&gt;`, `&nbsp;`, `&lrm;`, `&rlm;`, numbers); a `<` that a word joiner follows in `SubRip` is
//! the `<` that the writers below keep from being read as a tag. What is no subtitle (numbers,
//! identifiers, `NOTE`, `STYLE` and `REGION` blocks, blocks whose times cannot be read, end
//! before they begin, or whose text is empty) is passed over. The subtitles are given in the
//! order of their start: two that start together are one, their texts on lines one after the
//! other; one that runs into the next ends where the next starts.
//!
//! The writers write what the sidecars of an export write (`crate::srt` of the server): numbered
//! from 1, times rounded down to the millisecond, the lines of `SubRip` ended by CR LF and
//! those of `WebVTT` by LF, an empty line of a text written as a space, a tag of a text kept
//! from being read as one.

use std::fmt::Write as _;

use columbina_model::captions::{CueWord, SubtitleSettings};
use columbina_model::time::Rate;

use crate::speech::textcut::TimedWord;

/// The text of the subtitle of music that no one speaks over (p. 1090).
pub const MUSIC: &str = "[Music Playing]";

/// A pause between two words at least this long, in milliseconds, ends a subtitle.
pub const PAUSE_MS: i64 = 700;

/// A subtitle broken from words: its frames, its text and its words (§3.8).
#[derive(Clone, Debug, PartialEq)]
pub struct Broken {
    /// Its first frame.
    pub start: i64,
    /// How many frames it lasts: at least one.
    pub length: i64,
    /// Its lines, a line feed between each two.
    pub text: String,
    /// Its words: none for [`MUSIC`].
    pub words: Vec<CueWord>,
}

/// A subtitle read from SRT or `WebVTT` (told apart by its content).
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    /// When it is first shown, in milliseconds.
    pub start_ms: i64,
    /// When it is shown no more, in milliseconds: after `start_ms`.
    pub end_ms: i64,
    /// What it says, its tags taken away: lines with a line feed between each two, none empty
    /// at either end.
    pub text: String,
}

/// The subtitles of `words` (in order, their `from`/`to` in frames of `rate`), by the rules of
/// the module, with `settings`' line length, lines, characters a second, least duration and gap;
/// `music` the runs of frames `[from, to)` that get [`MUSIC`].
#[must_use]
pub fn break_cues(
    words: &[TimedWord],
    settings: &SubtitleSettings,
    rate: Rate,
    music: &[(i64, i64)],
) -> Vec<Broken> {
    let said = said_of(words);
    let groups = grouped(&said, settings, rate);
    let speech = lengthened(&said, groups, settings, rate);
    let gap = i64::from(settings.gap_frames);
    let mut cues = with_music(speech, music, gap);
    spaced(&mut cues, gap);
    cues.iter()
        .map(|cue| broken(&said, cue, settings))
        .collect()
}

/// The subtitles of a `SubRip` or `WebVTT` text, in the order of their start (see the module).
///
/// # Errors
/// The text has something in it, is not `WebVTT`, and not one subtitle of it can be read: it is
/// neither.
pub fn parse(text: &str) -> Result<Vec<Parsed>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let vtt = lines.first().is_some_and(|first| is_vtt_header(first));
    let mut cues = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let Some((start_ms, end_ms)) = times(lines[at]) else {
            at += 1;
            continue;
        };
        at += 1;
        let first = at;
        while at < lines.len() && !ends_text(&lines, at) {
            at += 1;
        }
        let said = cleaned(&lines[first..at], vtt);
        if end_ms > start_ms && !said.is_empty() {
            cues.push(Parsed {
                start_ms,
                end_ms,
                text: said,
            });
        }
    }
    if cues.is_empty() && !vtt && lines.iter().any(|line| !line.trim().is_empty()) {
        return Err(
            "the text is neither SubRip nor WebVTT: not one subtitle of it could be read".into(),
        );
    }
    Ok(ordered(cues))
}

/// `cues` as SRT at `rate`, as the sidecars of an export write a track of subtitles (see the
/// module): what a subtitle of no frame (before frame 0) says is left out.
#[must_use]
pub fn srt(cues: &[Broken], rate: Rate) -> String {
    let mut text = String::new();
    let mut number = 0;
    for cue in cues {
        let from = cue.start.max(0);
        let to = cue.start.saturating_add(cue.length);
        if from >= to {
            continue;
        }
        number += 1;
        let from = stamp(from, rate, ',');
        let to = stamp(to, rate, ',');
        let _ = write!(text, "{number}{CRLF}{from} --> {to}{CRLF}");
        let normalized = cue.text.replace("\r\n", "\n").replace('\r', "\n");
        for line in normalized.split('\n') {
            if line.trim().is_empty() {
                text.push(' ');
            } else {
                text.push_str(&untagged(line));
            }
            text.push_str(CRLF);
        }
        text.push_str(CRLF);
    }
    text
}

/// `cues` as `WebVTT` at `rate`, as the sidecars of an export write a track of subtitles (see
/// the module): its header, then the subtitles that [`srt`] writes, with a point before the
/// milliseconds and `&`, `<` and `>` written as entities.
#[must_use]
pub fn vtt(cues: &[Broken], rate: Rate) -> String {
    let mut text = String::from("WEBVTT\n\n");
    let mut number = 0;
    for cue in cues {
        let from = cue.start.max(0);
        let to = cue.start.saturating_add(cue.length);
        if from >= to {
            continue;
        }
        number += 1;
        let from = stamp(from, rate, '.');
        let to = stamp(to, rate, '.');
        let _ = writeln!(text, "{number}\n{from} --> {to}");
        let normalized = cue.text.replace("\r\n", "\n").replace('\r', "\n");
        for line in normalized.split('\n') {
            if line.trim().is_empty() {
                text.push(' ');
            } else {
                for ch in line.chars() {
                    match ch {
                        '&' => text.push_str("&amp;"),
                        '<' => text.push_str("&lt;"),
                        '>' => text.push_str("&gt;"),
                        other => text.push(other),
                    }
                }
            }
            text.push('\n');
        }
        text.push('\n');
    }
    text
}

/// A word that a subtitle shows: its text (its spaces made one each), whether it is written
/// joined to the word before it, its frames, and who says it.
struct Said<'a> {
    text: String,
    joined: bool,
    from: i64,
    to: i64,
    speaker: Option<&'a str>,
}

/// The words of `words` that subtitles show: neither silences nor struck out, nor empty.
fn said_of(words: &[TimedWord]) -> Vec<Said<'_>> {
    words
        .iter()
        .filter(|word| !word.silence && !word.deleted)
        .filter_map(|word| {
            let text = word.text.split_whitespace().collect::<Vec<_>>().join(" ");
            (!text.is_empty()).then(|| Said {
                text,
                joined: word.joined,
                from: word.from,
                to: word.to.max(word.from),
                speaker: word.speaker.as_deref(),
            })
        })
        .collect()
}

/// Marks after which no line breaks: opening brackets and quotes.
const OPENERS: &str = "([{（［｛「『【〔〈《“‘";

/// Marks that may follow the end of a sentence: closing brackets and quotes.
const CLOSERS: &str = ")]}）］｝」』】〕〉》”’\"'";

/// The marks that end a sentence.
const ENDS: &str = "。！？.!?…．";

/// Whether `c` is of a script written without spaces between its words, between two of whose
/// characters a line may break: Han, kana, Bopomofo, and the marks that repeat them. Hangul is
/// written with spaces, and is not.
fn unspaced(c: char) -> bool {
    matches!(
        c,
        '\u{2E80}'..='\u{2FDF}'
            | '\u{3005}'..='\u{3007}'
            | '\u{3021}'..='\u{3029}'
            | '\u{3040}'..='\u{309F}'
            | '\u{30A0}'..='\u{30FA}'
            | '\u{30FD}'..='\u{30FF}'
            | '\u{3100}'..='\u{312F}'
            | '\u{31A0}'..='\u{31BF}'
            | '\u{31F0}'..='\u{31FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FF66}'..='\u{FF9D}'
            | '\u{20000}'..='\u{3134F}'
    )
}

/// Whether `text` ends a sentence: its last mark, closing quotes and brackets aside.
fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(|c: char| CLOSERS.contains(c))
        .chars()
        .next_back()
        .is_some_and(|c| ENDS.contains(c))
}

/// Whether a line may break between `before` and `word`: at a space, or between two characters
/// of a script written without spaces; never after an opening mark.
fn breaks_before(before: &Said<'_>, word: &Said<'_>) -> bool {
    if before
        .text
        .chars()
        .next_back()
        .is_some_and(|c| OPENERS.contains(c))
    {
        return false;
    }
    !word.joined || word.text.chars().next().is_some_and(unspaced)
}

/// Whether `word` comes [`PAUSE_MS`] or more after `before` ends, at `rate`.
fn paused(before: &Said<'_>, word: &Said<'_>, rate: Rate) -> bool {
    let pause = i128::from(word.from) - i128::from(before.to);
    pause * 1000 * i128::from(rate.den) >= i128::from(PAUSE_MS) * i128::from(rate.num)
}

/// Whether two words are said by one speaker, as far as they say.
fn one_speaker(before: &Said<'_>, word: &Said<'_>) -> bool {
    before.speaker.is_none() || word.speaker.is_none() || before.speaker == word.speaker
}

/// A run of words of a subtitle that no line breaks inside, `first..end`: how wide it is, and
/// whether a space goes before it on a line that it does not begin.
struct Run {
    first: usize,
    end: usize,
    width: usize,
    spaced: bool,
}

/// The runs of the words of a subtitle.
fn runs(said: &[Said<'_>]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (at, word) in said.iter().enumerate() {
        let width = word.text.chars().count();
        let breaks = at == 0 || breaks_before(&said[at - 1], word);
        if let Some(run) = runs.last_mut().filter(|_| !breaks) {
            run.end = at + 1;
            run.width += width + usize::from(!word.joined);
        } else {
            runs.push(Run {
                first: at,
                end: at + 1,
                width,
                spaced: at > 0 && !word.joined,
            });
        }
    }
    runs
}

/// How wide `runs` are on one line.
fn width_of(runs: &[Run]) -> usize {
    runs.iter()
        .enumerate()
        .map(|(at, run)| run.width + usize::from(at > 0 && run.spaced))
        .sum()
}

/// The first run of each line, laid in turn: a run goes on the line while the line stays within
/// `most` characters, and one wider than that begins a line of its own.
fn line_starts(runs: &[Run], most: usize) -> Vec<usize> {
    let mut starts = vec![0];
    let mut width = 0;
    for (at, run) in runs.iter().enumerate() {
        let wider = width + usize::from(run.spaced) + run.width;
        if at == 0 {
            width = run.width;
        } else if wider <= most {
            width = wider;
        } else {
            starts.push(at);
            width = run.width;
        }
    }
    starts
}

/// The characters that a line holds at most.
fn most_of(settings: &SubtitleSettings) -> usize {
    usize::try_from(settings.max_line.max(1)).unwrap_or(usize::MAX)
}

/// The lines that a subtitle holds at most.
fn lines_of(settings: &SubtitleSettings) -> usize {
    usize::from(settings.lines.max(1))
}

/// Whether words fit on the lines of a subtitle.
fn fits(said: &[Said<'_>], settings: &SubtitleSettings) -> bool {
    line_starts(&runs(said), most_of(settings)).len() <= lines_of(settings)
}

/// Whether words hold more characters than `max_per_second` a second of the time from the
/// first's start to the latest end, at `rate` (a frame at least).
fn too_fast(said: &[Said<'_>], settings: &SubtitleSettings, rate: Rate) -> bool {
    let (Some(first), Some(end)) = (said.first(), said.iter().map(|word| word.to).max()) else {
        return false;
    };
    let span = (i128::from(end) - i128::from(first.from)).max(1);
    let chars = i128::try_from(width_of(&runs(said))).unwrap_or(i128::MAX);
    chars * i128::from(rate.num)
        > i128::from(settings.max_per_second.max(1)) * span * i128::from(rate.den)
}

/// The words `first..end` of a subtitle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Group {
    first: usize,
    end: usize,
}

/// The subtitles of the words `said`, each its words, as the rules of the module break them
/// before the least duration is looked at.
fn grouped(said: &[Said<'_>], settings: &SubtitleSettings, rate: Rate) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (at, word) in said.iter().enumerate() {
        let joins = groups.last().is_some_and(|group| {
            let before = &said[at - 1];
            let with = &said[group.first..=at];
            !breaks_before(before, word)
                || (!ends_sentence(&before.text)
                    && !paused(before, word, rate)
                    && one_speaker(before, word)
                    && fits(with, settings)
                    && !too_fast(with, settings, rate))
        });
        if let Some(group) = groups.last_mut().filter(|_| joins) {
            group.end = at + 1;
        } else {
            groups.push(Group {
                first: at,
                end: at + 1,
            });
        }
    }
    groups
}

/// A subtitle while it is made: its frames `start..end`, and its words (none for music).
struct Timed {
    start: i64,
    end: i64,
    words: Option<Group>,
}

/// The frames of the words of `group`: from the first's start to the latest end, a frame at
/// least.
fn timed(said: &[Said<'_>], group: Group) -> Timed {
    let words = &said[group.first..group.end];
    let start = words.first().map_or(0, |word| word.from);
    let end = words
        .iter()
        .map(|word| word.to)
        .max()
        .unwrap_or(start)
        .max(start.saturating_add(1));
    Timed {
        start,
        end,
        words: Some(group),
    }
}

/// The frames that last `ms` milliseconds at `rate`, rounded up.
fn least_frames(ms: u32, rate: Rate) -> i64 {
    let numerator = i128::from(ms) * i128::from(rate.num);
    let denominator = 1000 * i128::from(rate.den);
    i64::try_from((numerator + denominator - 1) / denominator).unwrap_or(i64::MAX)
}

/// The end of a subtitle from `start` to `end` lengthened to last `least` frames, as far as
/// `room` lets it: never shortened.
fn longer(start: i64, end: i64, least: i64, room: i64) -> i64 {
    end.max(start.saturating_add(least).min(room))
}

/// Whether the subtitle `cue`, too short, is joined to `before`: they follow each other within
/// [`PAUSE_MS`], are said by one speaker, and fit together on the lines and within the
/// characters a second.
fn joinable(
    said: &[Said<'_>],
    before: &Timed,
    cue: &Timed,
    settings: &SubtitleSettings,
    rate: Rate,
) -> bool {
    let (Some(first), Some(second)) = (before.words, cue.words) else {
        return false;
    };
    let last = &said[first.end - 1];
    let next = &said[second.first];
    let both = &said[first.first..second.end];
    !paused(last, next, rate)
        && one_speaker(last, next)
        && fits(both, settings)
        && !too_fast(both, settings, rate)
}

/// The subtitles of `groups` timed, each shorter than the least duration lengthened into the
/// time after it, or else joined to the one before it where they may be joined.
fn lengthened(
    said: &[Said<'_>],
    groups: Vec<Group>,
    settings: &SubtitleSettings,
    rate: Rate,
) -> Vec<Timed> {
    let least = least_frames(settings.min_duration_ms, rate);
    let gap = i64::from(settings.gap_frames);
    let starts: Vec<i64> = groups.iter().map(|group| said[group.first].from).collect();
    let mut made: Vec<Timed> = Vec::with_capacity(groups.len());
    for (at, group) in groups.into_iter().enumerate() {
        let room = starts
            .get(at + 1)
            .map_or(i64::MAX, |next| next.saturating_sub(gap));
        let mut cue = timed(said, group);
        cue.end = longer(cue.start, cue.end, least, room);
        if cue.end - cue.start < least {
            let joined = made
                .last_mut()
                .filter(|before| joinable(said, before, &cue, settings, rate));
            if let Some(before) = joined {
                before.words = before.words.map(|words| Group {
                    first: words.first,
                    end: group.end,
                });
                before.end = longer(before.start, before.end.max(cue.end), least, room);
                continue;
            }
        }
        made.push(cue);
    }
    made
}

/// The subtitles of speech and [`MUSIC`] over each run of `music`, where none of speech is (a
/// gap of `gap` frames kept from them), in the order of their start.
fn with_music(speech: Vec<Timed>, music: &[(i64, i64)], gap: i64) -> Vec<Timed> {
    let mut runs: Vec<(i64, i64)> = music
        .iter()
        .copied()
        .filter(|(from, to)| to > from)
        .collect();
    runs.sort_unstable();
    let mut placed = Vec::with_capacity(runs.len());
    for (from, to) in runs {
        let start = speech
            .iter()
            .filter(|cue| cue.start < to)
            .map(|cue| cue.end.saturating_add(gap))
            .fold(from, i64::max);
        let end = speech
            .iter()
            .filter(|cue| cue.start > from)
            .map(|cue| cue.start.saturating_sub(gap))
            .fold(to, i64::min);
        if end > start {
            placed.push(Timed {
                start,
                end,
                words: None,
            });
        }
    }
    let mut cues = speech;
    cues.extend(placed);
    cues.sort_by_key(|cue| cue.start);
    cues
}

/// `gap` frames left between each subtitle and the next: the first cut short, and the second
/// started later where the first would last less than a frame.
fn spaced(cues: &mut [Timed], gap: i64) {
    for at in 1..cues.len() {
        let next = cues[at].start;
        let before = &mut cues[at - 1];
        if before.end.saturating_add(gap) > next {
            before.end = next
                .saturating_sub(gap)
                .max(before.start.saturating_add(1));
        }
        let earliest = before.end.saturating_add(gap);
        let cue = &mut cues[at];
        if cue.start < earliest {
            cue.start = earliest;
            cue.end = cue.end.max(earliest.saturating_add(1));
        }
    }
}

/// The first run of each line of a subtitle: laid in turn, at most `lines` lines (the last
/// holding what is left), and two lines laid so that the longer is as short as it can be.
fn laid(runs: &[Run], settings: &SubtitleSettings) -> Vec<usize> {
    let most = most_of(settings);
    let mut starts = line_starts(runs, most);
    starts.truncate(lines_of(settings));
    if starts.len() == 2 {
        if let Some(split) = balanced(runs, most) {
            starts[1] = split;
        }
    }
    starts
}

/// The run that begins the second of two lines, such that both lines hold at most `most`
/// characters and the longer of them is as short as it can be, the earlier where two tie.
fn balanced(runs: &[Run], most: usize) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for split in 1..runs.len() {
        let longer = width_of(&runs[..split]).max(width_of(&runs[split..]));
        if longer <= most && best.is_none_or(|(_, shortest)| longer < shortest) {
            best = Some((split, longer));
        }
    }
    best.map(|(split, _)| split)
}

/// A count of characters as a place in a text.
fn place(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The text of words on the lines that begin at the runs `starts`, and the characters that each
/// word is in it.
fn written(said: &[Said<'_>], runs: &[Run], starts: &[usize]) -> (String, Vec<(u32, u32)>) {
    let mut text = String::new();
    let mut count = 0;
    let mut places = Vec::with_capacity(said.len());
    for (at, run) in runs.iter().enumerate() {
        if at > 0 && starts.contains(&at) {
            text.push('\n');
            count += 1;
        } else if at > 0 && run.spaced {
            text.push(' ');
            count += 1;
        }
        for (inside, word) in said[run.first..run.end].iter().enumerate() {
            if inside > 0 && !word.joined {
                text.push(' ');
                count += 1;
            }
            let from = count;
            text.push_str(&word.text);
            count += word.text.chars().count();
            places.push((place(from), place(count)));
        }
    }
    (text, places)
}

/// The subtitle of `cue`: its text laid on its lines, and its words, each within it and after
/// the one before.
fn broken(said: &[Said<'_>], cue: &Timed, settings: &SubtitleSettings) -> Broken {
    let length = (cue.end - cue.start).max(1);
    let Some(group) = cue.words else {
        return Broken {
            start: cue.start,
            length,
            text: MUSIC.to_owned(),
            words: Vec::new(),
        };
    };
    let shown = &said[group.first..group.end];
    let runs = runs(shown);
    let starts = laid(&runs, settings);
    let (text, places) = written(shown, &runs, &starts);
    let mut free = 0;
    let words = shown
        .iter()
        .zip(places)
        .map(|(word, (from, to))| {
            let at = (word.from - cue.start).clamp(free, length);
            let end = (word.to - cue.start).clamp(at, length);
            free = end;
            CueWord {
                from,
                to,
                at,
                length: end - at,
            }
        })
        .collect();
    Broken {
        start: cue.start,
        length,
        text,
        words,
    }
}

/// Each line of an SRT ends with CR LF, as the program `SubRip` wrote it.
const CRLF: &str = "\r\n";

/// A word joiner (U+2060): it has no width and does not break the line.
const JOINER: char = '\u{2060}';

/// The time of frame `frame` at `rate`, rounded down to the millisecond, as `HH:MM:SS` and the
/// milliseconds after `separator`.
fn stamp(frame: i64, rate: Rate, separator: char) -> String {
    let ms = i128::from(frame) * 1000 * i128::from(rate.den) / i128::from(rate.num);
    format!(
        "{:02}:{:02}:{:02}{separator}{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// A line as SRT writes it: a word joiner after each `<` that a `>` follows on the line, so that
/// a player, which reads `<` up to the next `>` as a tag, shows the line as it was written.
fn untagged(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for (at, ch) in line.char_indices() {
        out.push(ch);
        if ch == '<' && line[at + 1..].contains('>') {
            out.push(JOINER);
        }
    }
    out
}

/// Whether a first line is the header of `WebVTT`.
fn is_vtt_header(line: &str) -> bool {
    line.strip_prefix("WEBVTT")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
}

/// Whether a line is a number alone: the index of a subtitle of SRT.
fn is_number(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit())
}

/// Whether the text of a subtitle ends before line `at`: an empty line, a line of times, or the
/// index of the next subtitle before its line of times.
fn ends_text(lines: &[&str], at: usize) -> bool {
    let line = lines[at];
    line.is_empty()
        || times(line).is_some()
        || (is_number(line) && lines.get(at + 1).is_some_and(|next| times(next).is_some()))
}

/// The times of a line of times, `start --> end` and what follows the end, in milliseconds.
fn times(line: &str) -> Option<(i64, i64)> {
    let (start, rest) = line.split_once("-->")?;
    let start = timestamp(start.trim())?;
    let end = timestamp(rest.split_whitespace().next()?)?;
    Some((start, end))
}

/// The milliseconds of a time written `HH:MM:SS,mmm`, `HH:MM:SS.mmm` or `MM:SS.mmm` (more digits
/// of hours, fewer of the fraction, or none, taken too).
fn timestamp(text: &str) -> Option<i64> {
    let (clock, fraction) = match text.find(['.', ',']) {
        Some(at) => (&text[..at], &text[at + 1..]),
        None => (text, ""),
    };
    let numbers: Vec<i64> = clock.split(':').map(whole).collect::<Option<_>>()?;
    let (hours, minutes, seconds) = match numbers.as_slice() {
        [minutes, seconds] => (0, *minutes, *seconds),
        [hours, minutes, seconds] => (*hours, *minutes, *seconds),
        _ => return None,
    };
    if minutes >= 60 || seconds >= 60 {
        return None;
    }
    Some(((hours * 60 + minutes) * 60 + seconds) * 1000 + millis(fraction)?)
}

/// A number of at most nine digits, and nothing else.
fn whole(text: &str) -> Option<i64> {
    if text.is_empty() || text.len() > 9 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The milliseconds of the digits after the point of a time: its first three, padded with
/// zeros.
fn millis(fraction: &str) -> Option<i64> {
    if fraction.is_empty() {
        return Some(0);
    }
    if fraction.len() > 9 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits: String = fraction
        .chars()
        .chain(std::iter::repeat('0'))
        .take(3)
        .collect();
    digits.parse().ok()
}

/// The text of the lines of a subtitle: each without its tags (and, of `WebVTT`, its entities
/// read), trimmed; the empty lines at either end left out.
fn cleaned(lines: &[&str], vtt: bool) -> String {
    let kept: Vec<String> = lines
        .iter()
        .map(|line| {
            let untagged = untag(line, vtt);
            let read = if vtt { entities(&untagged) } else { untagged };
            read.trim().to_owned()
        })
        .collect();
    let first = kept.iter().position(|line| !line.is_empty());
    let last = kept.iter().rposition(|line| !line.is_empty());
    match (first, last) {
        (Some(first), Some(last)) => kept[first..=last].join("\n"),
        _ => String::new(),
    }
}

/// A line without its tags: `<` up to the next `>` on the line, and of SRT `{\` up to the next
/// `}`; a `<` that a word joiner follows in SRT is the `<` itself, the joiner left out.
fn untag(line: &str, vtt: bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(ch) = rest.chars().next() {
        let after = &rest[ch.len_utf8()..];
        match ch {
            '<' if !vtt && after.starts_with(JOINER) => {
                out.push('<');
                rest = &after[JOINER.len_utf8()..];
            }
            '<' => {
                if let Some(end) = after.find('>') {
                    rest = &after[end + 1..];
                } else {
                    out.push('<');
                    rest = after;
                }
            }
            '{' if !vtt && after.starts_with('\\') => {
                if let Some(end) = after.find('}') {
                    rest = &after[end + 1..];
                } else {
                    out.push('{');
                    rest = after;
                }
            }
            other => {
                out.push(other);
                rest = after;
            }
        }
    }
    out
}

/// A line of `WebVTT` with its entities read; an `&` that begins none is kept.
fn entities(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let from = &rest[at..];
        if let Some((ch, length)) = entity(from) {
            out.push(ch);
            rest = &from[length..];
        } else {
            out.push('&');
            rest = &from[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The character of the entity that `text` begins with (`&amp;`, `&#38;`, `&#x26;`), and how many
/// bytes it is written in.
fn entity(text: &str) -> Option<(char, usize)> {
    let end = text.bytes().take(12).position(|b| b == b';')?;
    let name = &text[1..end];
    let ch = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "lrm" => '\u{200e}',
        "rlm" => '\u{200f}',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some((ch, end + 1))
}

/// Subtitles in the order of their start: two that start together made one, their texts on
/// lines one after the other; one that runs into the next ending where the next starts.
fn ordered(mut cues: Vec<Parsed>) -> Vec<Parsed> {
    cues.sort_by_key(|cue| cue.start_ms);
    let mut out: Vec<Parsed> = Vec::with_capacity(cues.len());
    for cue in cues {
        if let Some(before) = out.last_mut() {
            if before.start_ms == cue.start_ms {
                before.text.push('\n');
                before.text.push_str(&cue.text);
                before.end_ms = before.end_ms.max(cue.end_ms);
                continue;
            }
            before.end_ms = before.end_ms.min(cue.start_ms);
        }
        out.push(cue);
    }
    out
}

#[cfg(test)]
mod tests {
    //! No bound of these tests is a guess: every value expected is worked out by hand from the
    //! rules of the module, at 25 frames a second (a frame is 40 ms).

    use super::*;

    const RATE: Rate = Rate { num: 25, den: 1 };

    /// A word said from frame `from` to frame `to`, written with a space before it.
    fn word(text: &str, from: i64, to: i64) -> TimedWord {
        TimedWord {
            clip: "c2".into(),
            track: "A1".into(),
            media: "m1".into(),
            word: 0,
            from,
            to,
            text: text.into(),
            joined: false,
            silence: false,
            deleted: false,
            speaker: None,
        }
    }

    /// A word written joined to the one before it.
    fn joined(text: &str, from: i64, to: i64) -> TimedWord {
        TimedWord {
            joined: true,
            ..word(text, from, to)
        }
    }

    /// Words said one after another from frame 0, each `each` frames long.
    fn spoken(texts: &[&str], each: i64) -> Vec<TimedWord> {
        texts
            .iter()
            .zip(0..)
            .map(|(text, at)| word(text, at * each, (at + 1) * each))
            .collect()
    }

    /// Characters of a script without spaces said one after another from frame 0.
    fn characters(text: &str, each: i64) -> Vec<TimedWord> {
        text.chars()
            .zip(0..)
            .map(|(ch, at)| {
                let said = word(&ch.to_string(), at * each, (at + 1) * each);
                TimedWord {
                    joined: at > 0,
                    ..said
                }
            })
            .collect()
    }

    /// Settings of lines of `max_line` characters, `lines` of them, no least duration and no
    /// gap, and as many characters a second as any word here is said at.
    fn settings(max_line: u32, lines: u8) -> SubtitleSettings {
        SubtitleSettings {
            max_line,
            min_duration_ms: 0,
            max_per_second: 100,
            lines,
            gap_frames: 0,
            language: String::new(),
        }
    }

    /// The frames and the text of each subtitle.
    fn shown(cues: &[Broken]) -> Vec<(i64, i64, &str)> {
        cues.iter()
            .map(|cue| (cue.start, cue.length, cue.text.as_str()))
            .collect()
    }

    fn cue_word(from: u32, to: u32, at: i64, length: i64) -> CueWord {
        CueWord {
            from,
            to,
            at,
            length,
        }
    }

    const FOX: [&str; 9] = [
        "The", "quick", "brown", "fox", "jumps", "over", "the", "lazy", "dog.",
    ];

    #[test]
    fn spaced_text_breaks_at_spaces_within_the_characters_of_a_line_and_its_lines() {
        let cues = break_cues(&spoken(&FOX, 5), &settings(16, 2), RATE, &[]);
        assert_eq!(
            shown(&cues),
            [
                (0, 30, "The quick brown\nfox jumps over"),
                (30, 15, "the lazy dog.")
            ]
        );
        // On one line, the same words make three subtitles.
        let cues = break_cues(&spoken(&FOX, 5), &settings(16, 1), RATE, &[]);
        assert_eq!(
            shown(&cues),
            [
                (0, 15, "The quick brown"),
                (15, 15, "fox jumps over"),
                (30, 15, "the lazy dog.")
            ]
        );
    }

    #[test]
    fn each_word_knows_its_characters_and_its_frames_from_the_first_of_its_subtitle() {
        let cues = break_cues(&spoken(&FOX, 5), &settings(16, 2), RATE, &[]);
        assert_eq!(
            cues[0].words,
            [
                cue_word(0, 3, 0, 5),
                cue_word(4, 9, 5, 5),
                cue_word(10, 15, 10, 5),
                cue_word(16, 19, 15, 5),
                cue_word(20, 25, 20, 5),
                cue_word(26, 30, 25, 5),
            ]
        );
        assert_eq!(
            cues[1].words,
            [
                cue_word(0, 3, 0, 5),
                cue_word(4, 8, 5, 5),
                cue_word(9, 13, 10, 5)
            ]
        );
    }

    #[test]
    fn characters_of_cjk_count_one_each_and_break_anywhere_but_before_their_punctuation() {
        let cues = break_cues(
            &characters("我们今天一起去公园散步吧", 5),
            &settings(5, 1),
            RATE,
            &[],
        );
        assert_eq!(
            shown(&cues),
            [
                (0, 25, "我们今天一"),
                (25, 25, "起去公园散"),
                (50, 10, "步吧")
            ]
        );
        assert_eq!(cues[2].words, [cue_word(0, 1, 0, 5), cue_word(1, 2, 5, 5)]);
        // The comma is joined to the character before it, and no line begins with it: the
        // line is wider than two for it.
        let words = vec![
            word("你", 0, 5),
            joined("好", 5, 10),
            joined("，", 10, 10),
            joined("世", 10, 15),
            joined("界", 15, 20),
        ];
        let cues = break_cues(&words, &settings(2, 1), RATE, &[]);
        assert_eq!(shown(&cues), [(0, 10, "你好，"), (10, 10, "世界")]);
        assert_eq!(cues[0].words[2], cue_word(2, 3, 10, 0));
    }

    #[test]
    fn two_lines_are_laid_so_that_the_longer_is_as_short_as_it_can_be() {
        let words = spoken(&["aaaa", "bbbb", "cccc", "dddd", "eeee"], 5);
        let cues = break_cues(&words, &settings(15, 2), RATE, &[]);
        assert_eq!(shown(&cues), [(0, 25, "aaaa bbbb\ncccc dddd eeee")]);
        // A word wider than a line is a line of its own.
        let words = spoken(&["a", "abcdefghijklmnop", "b"], 5);
        let cues = break_cues(&words, &settings(10, 2), RATE, &[]);
        assert_eq!(shown(&cues), [(0, 10, "a\nabcdefghijklmnop"), (10, 5, "b")]);
    }

    #[test]
    fn sentences_pauses_and_a_new_speaker_end_a_subtitle() {
        // "Hello." ends a sentence; 18 frames (0.72 s) are a pause and 17 (0.68 s) are not.
        let words = vec![
            word("Hello.", 0, 10),
            word("Wait", 10, 20),
            word("for", 37, 45),
            word("it", 63, 70),
        ];
        let cues = break_cues(&words, &settings(60, 1), RATE, &[]);
        assert_eq!(
            shown(&cues),
            [(0, 10, "Hello."), (10, 35, "Wait for"), (63, 7, "it")]
        );
        let mut words = spoken(&["Hi", "there"], 10);
        words[0].speaker = Some("sp-00000001".into());
        words[1].speaker = Some("sp-00000002".into());
        let cues = break_cues(&words, &settings(60, 1), RATE, &[]);
        assert_eq!(shown(&cues), [(0, 10, "Hi"), (10, 10, "there")]);
        // A closing quote after the point still ends the sentence.
        assert!(ends_sentence("“Go.”"));
        assert!(!ends_sentence("Mr"));
    }

    #[test]
    fn words_said_faster_than_the_characters_a_second_allow_are_split_off() {
        // At 12 a second, "aaaa bbbb" (9 in 0.8 s) holds; "cccc" said in 0.08 s makes 14 in
        // 0.88 s, too many; and "cccc dddd" (9 in 0.48 s) is too many again.
        let words = vec![
            word("aaaa", 0, 10),
            word("bbbb", 10, 20),
            word("cccc", 20, 22),
            word("dddd", 22, 32),
        ];
        let rules = SubtitleSettings {
            max_per_second: 12,
            ..settings(60, 1)
        };
        let cues = break_cues(&words, &rules, RATE, &[]);
        assert_eq!(
            shown(&cues),
            [(0, 20, "aaaa bbbb"), (20, 2, "cccc"), (22, 10, "dddd")]
        );
    }

    #[test]
    fn a_short_subtitle_is_lengthened_into_the_time_after_it_or_else_joined_to_the_one_before() {
        // A second (25 frames) at least: "Hi." lengthens into the pause after it; the last has
        // all the time after it.
        let rules = SubtitleSettings {
            min_duration_ms: 1000,
            ..settings(60, 1)
        };
        let words = vec![word("Hi.", 0, 10), word("there", 60, 70)];
        assert_eq!(
            shown(&break_cues(&words, &rules, RATE, &[])),
            [(0, 25, "Hi."), (60, 25, "there")]
        );
        // "No." is followed at once by the next sentence: it is joined to "Well.", which it
        // follows at once.
        let words = vec![
            word("Well.", 0, 30),
            word("No.", 30, 35),
            word("Then", 35, 43),
            word("we", 43, 50),
            word("go", 50, 60),
        ];
        assert_eq!(
            shown(&break_cues(&words, &rules, RATE, &[])),
            [(0, 35, "Well. No."), (35, 25, "Then we go")]
        );
        // After a pause it is not joined: it stays as long as it can.
        let words = vec![
            word("Well.", 0, 30),
            word("No.", 50, 55),
            word("Then", 55, 80),
        ];
        assert_eq!(
            shown(&break_cues(&words, &rules, RATE, &[])),
            [(0, 30, "Well."), (50, 5, "No."), (55, 25, "Then")]
        );
    }

    #[test]
    fn a_gap_is_left_between_subtitles_by_ending_the_first_sooner() {
        let rules = SubtitleSettings {
            gap_frames: 3,
            ..settings(60, 1)
        };
        let words = vec![word("One.", 0, 20), word("Two.", 20, 40)];
        let cues = break_cues(&words, &rules, RATE, &[]);
        assert_eq!(shown(&cues), [(0, 17, "One."), (20, 20, "Two.")]);
        assert_eq!(cues[0].words, [cue_word(0, 4, 0, 17)]);
        // A subtitle that would last less than a frame keeps one, and the next starts later.
        let words = vec![word("A.", 0, 1), word("B.", 1, 10)];
        let cues = break_cues(&words, &rules, RATE, &[]);
        assert_eq!(shown(&cues), [(0, 1, "A."), (4, 6, "B.")]);
        assert_eq!(cues[1].words, [cue_word(0, 2, 0, 6)]);
    }

    #[test]
    fn music_is_shown_where_no_one_speaks_and_silences_and_struck_words_are_not() {
        let words = vec![word("Hi.", 0, 25), word("Bye.", 300, 325)];
        let cues = break_cues(&words, &settings(60, 1), RATE, &[(100, 250)]);
        assert_eq!(
            shown(&cues),
            [(0, 25, "Hi."), (100, 150, MUSIC), (300, 25, "Bye.")]
        );
        assert_eq!(cues[1].words, [] as [CueWord; 0]);
        // A subtitle lengthened to its least duration keeps the music from its time.
        let rules = SubtitleSettings {
            min_duration_ms: 4000,
            gap_frames: 2,
            ..settings(60, 1)
        };
        let cues = break_cues(&words, &rules, RATE, &[(30, 250)]);
        assert_eq!(
            shown(&cues),
            [(0, 100, "Hi."), (102, 148, MUSIC), (300, 100, "Bye.")]
        );
        let mut words = vec![
            word("Keep", 0, 10),
            word("", 10, 12),
            word("gone", 12, 14),
            word("this", 14, 24),
        ];
        words[1].silence = true;
        words[2].deleted = true;
        let cues = break_cues(&words, &settings(60, 1), RATE, &[]);
        assert_eq!(shown(&cues), [(0, 24, "Keep this")]);
        assert_eq!(
            cues[0].words,
            [cue_word(0, 4, 0, 10), cue_word(5, 9, 14, 10)]
        );
    }

    #[test]
    fn subrip_is_read_without_its_tags_its_broken_blocks_and_its_overlaps() {
        let text = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>Hello</i> \
                    <font color=\"red\">world</font>\r\n\r\n2\r\n\
                    00:00:02,000 --> 00:00:04,000 X1:10 X2:20\r\n{\\an8}Second \
                    <\u{2060}b> line\r\nand more\r\n\r\nbroken block\r\n\r\n3\r\n\
                    00:00:xx,000 --> 00:00:05,000\r\nunreadable\r\n\r\n4\r\n\
                    00:00:05,000 --> 00:00:06,000\r\n\r\n5\r\n\
                    00:00:07,000 --> 00:00:06,000\r\nbackwards\r\n";
        assert_eq!(
            parse(text).unwrap(),
            [
                Parsed {
                    start_ms: 1000,
                    end_ms: 2000,
                    text: "Hello world".into()
                },
                Parsed {
                    start_ms: 2000,
                    end_ms: 4000,
                    text: "Second <b> line\nand more".into()
                },
            ]
        );
        // Lines between subtitles that hold spaces only, an index missing, a fraction of one
        // digit and hours of three.
        let text = "00:00:01,5 --> 00:00:02,000\nOne\n   \n2\n100:00:00,000 --> 100:00:01,000\nTwo\n";
        assert_eq!(
            parse(text).unwrap(),
            [
                Parsed {
                    start_ms: 1500,
                    end_ms: 2000,
                    text: "One".into()
                },
                Parsed {
                    start_ms: 360_000_000,
                    end_ms: 360_001_000,
                    text: "Two".into()
                },
            ]
        );
    }

    #[test]
    fn webvtt_is_read_without_its_header_notes_styles_tags_and_entities() {
        let text = "WEBVTT - A title\nKind: captions\n\nNOTE a comment\nthat has two lines\n\n\
                    STYLE\n::cue { color: lime }\n\nintro\n\
                    00:01.000 --> 00:03.000 align:start position:10%\n\
                    <v Roger>Hi &amp; welcome</v>\n<c.yellow>to the show</c>\n\n\
                    00:00:03.000 --> 00:00:04.000\n1 &lt; 2 &gt; 0 &#x263A; &nbsp;\n\n\
                    00:00:03.000 --> 00:00:05.000\nsame <00:00:03.500>start\n";
        assert_eq!(
            parse(text).unwrap(),
            [
                Parsed {
                    start_ms: 1000,
                    end_ms: 3000,
                    text: "Hi & welcome\nto the show".into()
                },
                Parsed {
                    start_ms: 3000,
                    end_ms: 5000,
                    text: "1 < 2 > 0 \u{263a}\nsame start".into()
                },
            ]
        );
        assert_eq!(parse("WEBVTT\n\n"), Ok(Vec::new()));
        assert_eq!(parse(""), Ok(Vec::new()));
        assert!(parse("Just some words\nwith no times").is_err());
    }

    #[test]
    fn what_the_writers_write_is_read_back_as_it_was() {
        let cues = [
            Broken {
                start: 25,
                length: 50,
                text: "Hello\n<i>x</i> & y".into(),
                words: Vec::new(),
            },
            Broken {
                start: 100,
                length: 0,
                text: "none".into(),
                words: Vec::new(),
            },
            Broken {
                start: 100,
                length: 13,
                text: "a\n\nb".into(),
                words: Vec::new(),
            },
        ];
        let written = srt(&cues, RATE);
        assert_eq!(
            written,
            "1\r\n00:00:01,000 --> 00:00:03,000\r\nHello\r\n<\u{2060}i>x<\u{2060}/i> & y\r\n\r\n\
             2\r\n00:00:04,000 --> 00:00:04,520\r\na\r\n \r\nb\r\n\r\n"
        );
        let read = parse(&written).unwrap();
        assert_eq!(
            read,
            [
                Parsed {
                    start_ms: 1000,
                    end_ms: 3000,
                    text: "Hello\n<i>x</i> & y".into()
                },
                Parsed {
                    start_ms: 4000,
                    end_ms: 4520,
                    text: "a\n\nb".into()
                },
            ]
        );
        let written = vtt(&cues, RATE);
        assert_eq!(
            written,
            "WEBVTT\n\n1\n00:00:01.000 --> 00:00:03.000\nHello\n&lt;i&gt;x&lt;/i&gt; &amp; y\n\n\
             2\n00:00:04.000 --> 00:00:04.520\na\n \nb\n\n"
        );
        assert_eq!(parse(&written).unwrap(), read);
    }
}
