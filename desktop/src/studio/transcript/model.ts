/**
 * What the Transcription window shows and does, worked out without the page (spec of 2026-11-28 §17.6, §12.1–§12.5; Reference
 * Manual 20, pp. 848–862): the words of a media's transcript or of a timeline as the window lists them, in rows of one sentence and
 * one speaker; the word, the sentence and the paragraph that a click, a key or a drag chooses; the In and Out that a choice sets; the
 * word under the playhead; Search (Contains, Full Word), as the engine's Replace finds what it changes; and the changes that the
 * window asks of the engine for words chosen.
 *
 * A media's words lie in microseconds of its media time (`start_us`, `end_us` of the transcript, spec §2 and §5.1), a timeline's in
 * its frames (`from`, `to` of `timeline.transcript`, §12.4): each word of the window has `from` and `to` in the one unit of its mode,
 * and what turns them into frames is told which by a rate (media) or none (a timeline, whose words are frames already).
 */
import type { Media, Project, Rate, Time } from '../engine';
import { sourceTime } from '../timeline/editKeys';
import { timecode, type Clock } from '../timecode';
import type { TimelineWord } from '../videoAiEngine';
import type { Transcript, TranscriptChange } from '../videoAiModel';

/** What the window is of: the selected media in the pool (its Clips panel, p. 850), or a timeline (Timeline Transcription, p. 859). */
export type TranscriptSubject = { media: string[] } | { timeline: string };

/** Whether the window is of a timeline. */
export function isTimelineSubject(subject: TranscriptSubject): subject is { timeline: string } {
  return 'timeline' in subject;
}

// --- The words as the window lists them.

/** How a silence is shown (p. 853). */
export const SILENCE_TEXT = '(...)';

/** A word as the window shows it, in either mode. */
export interface Shown {
  text: string;
  joined: boolean;
  silence: boolean;
  deleted: boolean;
  speaker: string | null;
  /** The media whose transcript it is a word of, and its place in that transcript. */
  media: string;
  word: number;
  /** Of a timeline, the clip that plays it; null for a media's word. */
  clip: string | null;
  /** Where it begins and where it ends (after its end): microseconds of its media, or frames of the timeline. */
  from: number;
  to: number;
}

/** The words of a media's transcript as the window lists them. */
export function mediaWords(media: string, transcript: Pick<Transcript, 'words'>): Shown[] {
  return transcript.words.map((each, word) => ({
    text: each.text, joined: each.joined === true, silence: each.silence === true, deleted: each.deleted === true,
    speaker: each.speaker ?? null, media, word, clip: null, from: each.start_us, to: each.end_us,
  }));
}

/** The words that a timeline plays, as the window lists them. */
export function timelineWords(words: readonly TimelineWord[]): Shown[] {
  return words.map(each => ({
    text: each.text, joined: each.joined === true, silence: each.silence === true, deleted: each.deleted === true,
    speaker: each.speaker ?? null, media: each.media, word: each.word, clip: each.clip, from: each.from, to: each.to,
  }));
}

// --- Rows: sentences of one speaker, and the clips not transcribed.

/** A row of words: those from `first` to before `end`, of one speaker (null for none) and of one clip; `at` is where its first begins. */
export interface WordRow { kind: 'words'; first: number; end: number; speaker: string | null; clip: string | null; at: number }
/** A clip of a timeline that is not transcribed ("Transcription Pending", p. 861), at the frame where it begins. */
export interface PendingRow { kind: 'pending'; clip: string; at: number }
export type Row = WordRow | PendingRow;

/** A word that ends a sentence: sentence-final punctuation (`。！？.!?`), with the quotes and brackets that close after it. */
const SENTENCE_END = /[。！？.!?]["'”’」』)）]*$/u;

const wordRow = (words: readonly Shown[], first: number, end: number, speaker: string | null): WordRow =>
  ({ kind: 'words', first, end, speaker, clip: words[first].clip, at: words[first].from });

/** The words from `first` to before `end` in rows, a new row where the speaker changes; a silence takes no speaker of its own. */
function bySpeaker(words: readonly Shown[], first: number, end: number): WordRow[] {
  const rows: WordRow[] = [];
  let start = first;
  // The speaker of the row being made, once one of its words that is not a silence has said it.
  let speaker: string | null | undefined;
  for (let at = first; at < end; at++) {
    const word = words[at];
    if (word.silence) continue;
    if (speaker === undefined) speaker = word.speaker;
    else if (word.speaker !== speaker) {
      rows.push(wordRow(words, start, at, speaker));
      start = at;
      speaker = word.speaker;
    }
  }
  rows.push(wordRow(words, start, end, speaker ?? null));
  return rows;
}

/** Whether `sentences` cover the words in order, each holding at least one: the transcript's own, as the engine assembled it. */
function covering(sentences: readonly (readonly [number, number])[], length: number): boolean {
  let next = 0;
  for (const [first, end] of sentences) {
    if (first !== next || end <= first || end > length) return false;
    next = end;
  }
  return next === length;
}

/** The words broken into sentences where the window has none of the engine's: after sentence-final punctuation, and where the clip changes. */
function brokenSpans(words: readonly Shown[]): [number, number][] {
  const spans: [number, number][] = [];
  let first = 0;
  for (let at = 0; at < words.length; at++) {
    const word = words[at];
    const next = words[at + 1];
    if (next === undefined || next.clip !== word.clip || next.media !== word.media || (!word.silence && SENTENCE_END.test(word.text))) {
      spans.push([first, at + 1]);
      first = at + 1;
    }
  }
  return spans;
}

/** The rows of a media's words: its sentences (or, where they do not cover the words, sentences by punctuation), each split by speaker. */
export function mediaRows(words: readonly Shown[], sentences: readonly (readonly [number, number])[]): WordRow[] {
  const spans: readonly (readonly [number, number])[] = covering(sentences, words.length) ? sentences : brokenSpans(words);
  return spans.flatMap(([first, end]) => bySpeaker(words, first, end));
}

/**
 * The rows of a timeline's words: sentences by punctuation, split where the clip or the speaker changes; and a row for each clip that
 * is not transcribed, before the first row of words that begins at or after it.
 */
export function timelineRows(words: readonly Shown[], pending: readonly { clip: string; at: number }[]): Row[] {
  const rows = brokenSpans(words).flatMap(([first, end]) => bySpeaker(words, first, end));
  const waiting = [...pending].sort((a, b) => a.at - b.at);
  const all: Row[] = [];
  let next = 0;
  for (const row of rows) {
    while (next < waiting.length && waiting[next].at <= row.at) all.push({ kind: 'pending', ...waiting[next++] });
    all.push(row);
  }
  while (next < waiting.length) all.push({ kind: 'pending', ...waiting[next++] });
  return all;
}

/** The place among `rows` of the row of words that holds the word `at`, or -1. */
export function rowIndexOf(rows: readonly Row[], at: number): number {
  return rows.findIndex(row => row.kind === 'words' && at >= row.first && at < row.end);
}

// --- Choosing words (pp. 851–852): a word, a range, a sentence, a paragraph, all, none.

/** A run of words chosen, from `first` to `last`, both in it. */
export interface Range { first: number; last: number }
/** What is chosen: from the word where it began to the word where it ends, either way round. */
export interface Selection { anchor: number; focus: number }

/** The words that a choice holds, in order. */
export function rangeOf(selection: Selection | null): Range | null {
  if (selection === null) return null;
  return { first: Math.min(selection.anchor, selection.focus), last: Math.max(selection.anchor, selection.focus) };
}

/** The choice of a range, begun at its first word. */
export function selectionOf(range: Range): Selection {
  return { anchor: range.first, focus: range.last };
}

/** The places of the words of a range, in order. */
export function placesOf(range: Range): number[] {
  return Array.from({ length: range.last - range.first + 1 }, (_, at) => range.first + at);
}

/** The sentence that the word `at` is in (X, p. 852): its row. */
export function sentenceOf(rows: readonly Row[], at: number): Range | null {
  const index = rowIndexOf(rows, at);
  if (index < 0) return null;
  const row = rows[index] as WordRow;
  return { first: row.first, last: row.end - 1 };
}

/** A pause after which a paragraph ends (a triple click, p. 852): two seconds, in microseconds of media. */
export const PARAGRAPH_PAUSE_US = 2_000_000;
/** The same pause in frames of a timeline at `rate`. */
export function paragraphPauseFrames(rate: Rate): number {
  return rate.den > 0 ? Math.max(1, Math.round((2 * rate.num) / rate.den)) : 50;
}

/** Whether two rows that follow each other are of one paragraph: rows of words of one speaker and one clip, with no long silence between. */
function oneParagraph(before: Row, after: Row, words: readonly Shown[], pause: number): boolean {
  if (before.kind !== 'words' || after.kind !== 'words') return false;
  if (before.speaker !== after.speaker || before.clip !== after.clip || after.first !== before.end) return false;
  const long = (word: Shown) => word.silence && word.to - word.from >= pause;
  return !long(words[before.end - 1]) && !long(words[after.first]);
}

/** The paragraph that the word `at` is in: the rows around its own that are of one paragraph with it. */
export function paragraphOf(rows: readonly Row[], words: readonly Shown[], at: number, pause: number): Range | null {
  const index = rowIndexOf(rows, at);
  if (index < 0) return null;
  let low = index;
  while (low > 0 && oneParagraph(rows[low - 1], rows[low], words, pause)) low -= 1;
  let high = index;
  while (high < rows.length - 1 && oneParagraph(rows[high], rows[high + 1], words, pause)) high += 1;
  return { first: (rows[low] as WordRow).first, last: (rows[high] as WordRow).end - 1 };
}

/** Every word (Ctrl+A), or null where there is none. */
export function allOf(words: readonly unknown[]): Range | null {
  return words.length === 0 ? null : { first: 0, last: words.length - 1 };
}

/** A range held within `length` words, or null where none of it is left. */
export function clampRange(range: Range | null, length: number): Range | null {
  if (range === null || range.first >= length) return null;
  return { first: range.first, last: Math.min(range.last, length - 1) };
}

// --- Frames and times.

/** The frame at `rate` that a time of media (microseconds) lies in; with `up`, the first frame that begins at or after it. */
export function frameAtUs(us: number, rate: Rate, up = false): number {
  if (!(rate.num > 0) || !(rate.den > 0)) return 0;
  const product = BigInt(Math.max(0, Math.round(us))) * BigInt(rate.num);
  const per = BigInt(rate.den) * 1_000_000n;
  return Number(up ? (product + per - 1n) / per : product / per);
}

/** Where a frame at `rate` begins, in microseconds of media, rounded down. */
export function usOfFrame(frame: number, rate: Rate): number {
  if (!(rate.num > 0) || !(rate.den > 0)) return 0;
  return Number((BigInt(Math.max(0, Math.floor(frame))) * BigInt(rate.den) * 1_000_000n) / BigInt(rate.num));
}

/** The frames of media that a run of its time takes: from the frame it begins in to the frame after the one it ends in, one at least. */
export function framesOfUs(from: number, to: number, rate: Rate): { from: number; to: number } {
  const first = frameAtUs(from, rate);
  return { from: first, to: Math.max(first + 1, frameAtUs(to, rate, true)) };
}

/** The frames of media that the words of a range take. */
export function mediaSpan(words: readonly Shown[], range: Range, rate: Rate): { from: number; to: number } {
  return framesOfUs(words[range.first].from, words[range.last].to, rate);
}

/**
 * The marks of media for frames of it (pp. 857–858: In just before the first word, Out just after the last): the start of the first
 * frame, and the start of the frame after the last, as the source monitor keeps them (`Media.mark_out`), in the ticks of its duration
 * and no later than its end.
 */
export function mediaMarks(media: Media, span: { from: number; to: number }, rate: Rate): { mark_in: Time; mark_out: Time } {
  const { scale, ticks: end } = media.facts.duration;
  const mark_in = sourceTime(span.from, rate, scale);
  const mark_out = sourceTime(span.to, rate, scale);
  return { mark_in: { ticks: Math.min(mark_in.ticks, end), scale }, mark_out: { ticks: Math.min(mark_out.ticks, end), scale } };
}

/** The place of the word at `place` (in the unit of the words), or null: the last word that begins at or before it, while it lasts. */
export function wordAt(words: readonly Shown[], place: number): number | null {
  let low = 0;
  let high = words.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (words[mid].from <= place) low = mid + 1;
    else high = mid;
  }
  const at = low - 1;
  return at >= 0 && place < words[at].to ? at : null;
}

/**
 * The frame that a click on a word sends its monitor to (p. 857: the playhead "will then jump directly to the end of that word"):
 * the last frame that begins within the word, or the frame that it begins in where no frame begins within it; of a timeline's word
 * (its frames), its last frame. The playhead then shows that word as its own.
 */
export function frameOfWord(word: Pick<Shown, 'from' | 'to'>, rate: Rate | null): number {
  const last = Math.max(word.from, word.to - 1);
  return rate === null ? last : frameAtUs(last, rate);
}

/** The clock of media: its rate, from the timecode of its first frame where its file says one. */
export function mediaClock(media: Media, rate: Rate): Clock {
  const start = media.facts.timecode;
  return start === undefined ? rate : { num: rate.num, den: rate.den, start: { frame: start.frame, drop_frame: start.drop_frame ?? false } };
}

/** The timecode of a row: where its first word begins, by the clock of its media (`rate` given) or of its timeline. */
export function rowTimecode(row: WordRow, clock: Clock, rate: Rate | null): string {
  return timecode(rate === null ? row.at : frameAtUs(row.at, rate), clock);
}

// --- Search (p. 850), as the engine's Replace finds what it changes (`Transcript::changed`, spec §3.2).

/** Contains finds a text anywhere in the words; Full Word only where each of its ends is at the edge of a word, or beside no letter or digit. */
export type SearchMode = 'contains' | 'word';

/** What Search reads of a word. */
export type SearchWord = Pick<Shown, 'text' | 'joined' | 'silence' | 'deleted' | 'media' | 'word' | 'clip'>;

/**
 * Words that Search reads together, one after another, none of them deleted or a silence: their places among the words listed, their
 * text as it is shown (a character an item), and where each of them lies in it, its first character and the one after its last.
 */
interface SearchRun { places: number[]; text: string[]; spans: [number, number][] }

const LETTER_OR_DIGIT = /^[\p{Alphabetic}\p{N}]$/u;
/** Whether a character is a letter or a digit (Rust's `char::is_alphanumeric`). */
const isLetterOrDigit = (character: string | undefined): boolean => character !== undefined && LETTER_OR_DIGIT.test(character);

/** Whether `word` goes on with the words before it: the next word of the same transcript, said in the same clip. */
const follows = (before: SearchWord, word: SearchWord): boolean =>
  before.media === word.media && before.clip === word.clip && before.word + 1 === word.word;

/** The runs of words that Search reads, in their order: a deleted word, a silence, or a word of another clip or transcript ends one. */
function searchRuns(words: readonly SearchWord[]): SearchRun[] {
  const runs: SearchRun[] = [];
  let open: SearchRun | null = null;
  let before: SearchWord | null = null;
  for (let at = 0; at < words.length; at++) {
    const word = words[at];
    if (word.silence || word.deleted || word.text === '') {
      open = null;
      before = null;
      continue;
    }
    if (open === null || before === null || !follows(before, word)) {
      open = { places: [], text: [], spans: [] };
      runs.push(open);
    }
    if (open.spans.length > 0 && !word.joined) open.text.push(' ');
    const start = open.text.length;
    open.text.push(...Array.from(word.text));
    open.spans.push([start, open.text.length]);
    open.places.push(at);
    before = word;
  }
  return runs;
}

/** Whether two characters read alike, the case of their letters aside: the same character, or of the same lower case. */
const sameLetter = (a: string | undefined, b: string): boolean => a !== undefined && (a === b || a.toLowerCase() === b.toLowerCase());

/** Whether the text of `text` from `at` reads as `find`, the case of its letters aside. */
function matchesAt(text: readonly string[], find: readonly string[], at: number): boolean {
  for (let each = 0; each < find.length; each++) if (!sameLetter(text[at + each], find[each])) return false;
  return true;
}

/** Whether the characters `at` to before `end` of a run are of whole words: each end at the edge of a word, or beside no letter or digit. */
function bounded(text: readonly string[], starts: ReadonlySet<number>, ends: ReadonlySet<number>, at: number, end: number): boolean {
  const opens = starts.has(at) || !isLetterOrDigit(text[at]) || at === 0 || !isLetterOrDigit(text[at - 1]);
  const closes = ends.has(end) || !isLetterOrDigit(text[end - 1]) || end >= text.length || !isLetterOrDigit(text[end]);
  return opens && closes;
}

/** Where `find` is in a run, each after the one before it: `[start, end)` in its characters. */
function occurrences(run: SearchRun, find: readonly string[], whole: boolean): [number, number][] {
  const starts = new Set(run.spans.map(([start]) => start));
  const ends = new Set(run.spans.map(([, end]) => end));
  const hits: [number, number][] = [];
  let at = 0;
  while (at + find.length <= run.text.length) {
    const end = at + find.length;
    if (matchesAt(run.text, find, at) && (!whole || bounded(run.text, starts, ends, at, end))) {
      hits.push([at, end]);
      at = end;
    } else at += 1;
  }
  return hits;
}

/** The place in its run of the word that the character at `position` lies in: the first word that ends after it. */
function wordOfCharacter(spans: readonly (readonly [number, number])[], position: number): number {
  let low = 0;
  let high = spans.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (spans[mid][1] <= position) low = mid + 1;
    else high = mid;
  }
  return low;
}

/**
 * Where `find` is in the words, as runs of the words that it touches, in order: in the text shown of the words that are neither deleted
 * nor silences, never across one of them (nor across clips, in a timeline), its ends as typed taken without their white space, the
 * case of its letters aside; two finds that touch one word are one. So what Search finds is what Replace changes
 * (`TranscriptChange::Replace`, which writes its new text in the case given).
 */
export function found(words: readonly SearchWord[], find: string, mode: SearchMode): Range[] {
  const wanted = Array.from(find.trim());
  if (wanted.length === 0) return [];
  const hits: Range[] = [];
  for (const run of searchRuns(words)) {
    let open: Range | null = null;
    for (const [at, end] of occurrences(run, wanted, mode === 'word')) {
      const first = wordOfCharacter(run.spans, at);
      const last = wordOfCharacter(run.spans, end - 1);
      if (open !== null && first <= open.last) open.last = Math.max(open.last, last);
      else {
        if (open !== null) hits.push({ first: run.places[open.first], last: run.places[open.last] });
        open = { first, last };
      }
    }
    if (open !== null) hits.push({ first: run.places[open.first], last: run.places[open.last] });
  }
  return hits;
}

/** The text of the words of a range as it is shown and copied: deleted words and silences left out. */
export function textOf(words: readonly Shown[], range: Range): string {
  let text = '';
  for (let at = range.first; at <= range.last; at++) {
    const word = words[at];
    if (word === undefined || word.silence || word.deleted || word.text === '') continue;
    if (text !== '' && !word.joined) text += ' ';
    text += word.text;
  }
  return text;
}

// --- The changes that the window asks of the engine (spec §3.2 `TranscriptChange`, §12.3, §12.4).

/** A run of words of a clip that `timeline.text_edit` cuts: the places of its first and last word in its media's transcript. */
export interface TextEditWord { clip: string; first: number; last: number }

/**
 * The words at `places` that `keep` takes, as runs of their places in each media's transcript (`[from, to)`, in order, each word
 * once), media by media in the order first met: what a change of a range is sent as.
 */
export function runsOf(words: readonly Shown[], places: readonly number[], keep: (word: Shown) => boolean = () => true): Map<string, [number, number][]> {
  const byMedia = new Map<string, Set<number>>();
  for (const at of places) {
    const word = words[at];
    if (word === undefined || !keep(word)) continue;
    const of = byMedia.get(word.media) ?? new Set<number>();
    of.add(word.word);
    byMedia.set(word.media, of);
  }
  const runs = new Map<string, [number, number][]>();
  for (const [media, of] of byMedia) {
    const list: [number, number][] = [];
    for (const word of [...of].sort((a, b) => a - b)) {
      const last = list.at(-1);
      if (last !== undefined && last[1] === word) last[1] = word + 1;
      else list.push([word, word + 1]);
    }
    runs.set(media, list);
  }
  return runs;
}

/** The changes of a media that strike its runs out (Delete), or take the strike away (Undelete). */
export function deleting(runs: readonly [number, number][], undo = false): TranscriptChange[] {
  return runs.map(([from, to]): TranscriptChange => (undo ? { kind: 'undelete', from, to } : { kind: 'delete', from, to }));
}

/** The changes of a media that give its runs a speaker (Assign To), or none. */
export function assigning(runs: readonly [number, number][], speaker: string | null): TranscriptChange[] {
  return runs.map(([from, to]): TranscriptChange => ({ kind: 'speaker', from, to, speaker }));
}

/** The words at `places` that a timeline cuts by `timeline.text_edit`, as runs of words of one clip, in the order of the timeline. */
export function textEditWords(words: readonly Shown[], places: readonly number[]): TextEditWord[] {
  const runs: TextEditWord[] = [];
  for (const at of places) {
    const word = words[at];
    if (word === undefined || word.clip === null) continue;
    const last = runs.at(-1);
    if (last !== undefined && last.clip === word.clip && last.last + 1 === word.word) last.last = word.word;
    else runs.push({ clip: word.clip, first: word.word, last: word.word });
  }
  return runs;
}

/** A run of words of a timeline said in one stretch of one clip: places of its first and last word in its media's transcript. */
export interface ClipRun { clip: string; media: string; first: number; last: number }

/**
 * The runs of a range of a timeline's words that are said in one stretch of one clip (Copy and Cut, p. 860): the words not deleted,
 * each run the words of one clip that follow each other in its media's transcript, in the order of the timeline.
 */
export function clipRuns(words: readonly Shown[], range: Range): ClipRun[] {
  const runs: ClipRun[] = [];
  let open: ClipRun | null = null;
  for (let at = range.first; at <= range.last; at++) {
    const word = words[at];
    if (word === undefined) break;
    if (word.deleted || word.clip === null) {
      open = null;
      continue;
    }
    if (open !== null && open.clip === word.clip && open.media === word.media && open.last + 1 === word.word) open.last = word.word;
    else {
      open = { clip: word.clip, media: word.media, first: word.word, last: word.word };
      runs.push(open);
    }
  }
  return runs;
}

/** The places of the silences that are not deleted (Remove Silent Portions, p. 853). */
export function silencesOf(words: readonly Shown[]): number[] {
  const places: number[] = [];
  words.forEach((word, at) => { if (word.silence && !word.deleted) places.push(at); });
  return places;
}

/**
 * The runs of a range that an edit puts on a timeline (p. 852: a deleted word's range is not edited in, so a cut is left where it
 * was): the runs of words that are not deleted, each as where it begins and ends, in the unit of the words.
 */
export function keptRuns(words: readonly Shown[], range: Range): { from: number; to: number }[] {
  const runs: { from: number; to: number }[] = [];
  let open: { from: number; to: number } | null = null;
  for (let at = range.first; at <= range.last; at++) {
    const word = words[at];
    if (word === undefined) break;
    if (word.deleted) {
      open = null;
      continue;
    }
    if (open === null) {
      open = { from: word.from, to: word.to };
      runs.push(open);
    } else open.to = word.to;
  }
  return runs;
}

// --- Speakers (p. 855).

/** A speaker of the project (spec §3.2): shown by its name, or as "Speaker" and its place among them where it has none. */
export interface SpeakerOf { id: string; name?: string }

/** How a speaker is shown: by its name, else the word for a speaker and its place (from 1); `word` alone for one the project has not. */
export function speakerLabel(speakers: readonly SpeakerOf[], id: string | null, word: string): string {
  if (id === null) return '';
  const at = speakers.findIndex(each => each.id === id);
  if (at < 0) return word;
  const name = speakers[at].name ?? '';
  return name !== '' ? name : `${word} ${at + 1}`;
}

/** A new speaker's id, as one that adds it chooses it (spec §3.2, D7): `sp-` and 8 hexadecimal digits, none of the project's. */
export function newSpeakerId(speakers: readonly SpeakerOf[], random: () => number = Math.random): string {
  const taken = new Set(speakers.map(each => each.id));
  for (let tries = 0; tries < 64; tries++) {
    const hex = Array.from({ length: 8 }, () => Math.floor(random() * 16) % 16).map(digit => digit.toString(16)).join('');
    if (!taken.has(`sp-${hex}`)) return `sp-${hex}`;
  }
  let count = speakers.length + 1;
  while (taken.has(`sp-${String(count).padStart(8, '0')}`)) count += 1;
  return `sp-${String(count).padStart(8, '0')}`;
}

// --- What the project says of transcripts (spec §3.1): the window reads it here alone.

/** The digest of the transcript that the project names for media, or null where it has none. */
export function transcriptDigest(media: Media): string | null {
  return media.ai?.transcript?.digest ?? null;
}

/** The speakers of the project, in the order found. */
export function speakersOf(project: Project | null): readonly SpeakerOf[] {
  return project?.ai?.speakers ?? [];
}

/** Whether Speaker Detection is on for the project (p. 853). */
export function speakerDetectionOf(project: Project | null): boolean {
  return project?.ai?.speaker_detection === true;
}

/** Whether media has a moving picture: what a subclip is made of (spec §13.1, `scene.add_to_pool`). */
export function hasMovingPicture(media: Media): boolean {
  const video = media.facts.video;
  return video !== undefined && video !== null && video.still !== true;
}

/**
 * How many frames of `rate` media has, as the engine counts them (`span::media_frame` of its last tick, and one): the frames that
 * begin before its end.
 */
export function frameCount(media: Media, rate: Rate): number {
  const { ticks, scale } = media.facts.duration;
  if (!(ticks > 0) || !(scale > 0) || !(rate.num > 0) || !(rate.den > 0)) return 0;
  const over = BigInt(Math.round(ticks)) * BigInt(rate.num);
  const under = BigInt(scale) * BigInt(rate.den);
  return Number((over + under - 1n) / under);
}

/** What Export Subtitles breaks the words by (p. 862): Max Characters per Line, Lines and Gap Between Subtitles in frames. */
export interface SubtitleBreaks { max_line: number; lines: number; gap_frames: number }

/** What the dialog of Export Subtitles starts from: the project's Subtitles and Transcription settings (spec §3.8), or their defaults. */
export function subtitleBreaksOf(project: Project | null): SubtitleBreaks {
  const settings = project?.ai?.subtitles;
  return { max_line: settings?.max_line ?? 60, lines: settings?.lines ?? 1, gap_frames: settings?.gap_frames ?? 0 };
}

/** The bounds of the settings of Export Subtitles (spec §3.8): Max Characters per Line 1 to 200, Lines 1 or 2, Gap 0 to 100 frames. */
export const SUBTITLE_BOUNDS = { max_line: [1, 200], lines: [1, 2], gap_frames: [0, 100] } as const;

/** A setting of Export Subtitles held within its bounds, a whole number. */
export function boundedBreak(name: keyof SubtitleBreaks, value: number): number {
  const [low, high] = SUBTITLE_BOUNDS[name];
  return Number.isFinite(value) ? Math.min(high, Math.max(low, Math.round(value))) : low;
}

/** The name of a file written of something: its name without the ending that a file of media has. */
export function baseName(name: string): string {
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(0, dot) : name;
}
