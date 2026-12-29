import { ModelSetup } from '../ai/ModelSetup';
import { NEEDS_ASR, NEEDS_VAD, unmetNeeds, useModels } from '../ai/actions/speech';
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import {
  ArrowDownToLine, Bookmark, Clapperboard, ClipboardPaste, Copy, Ellipsis, FileDown, Film, Layers, ListEnd, RemoveFormatting, Scissors, Search,
  Trash2, X, type LucideIcon,
} from 'lucide-react';
import { useWords } from '../../app/locale';
import { shortcutOf } from '../../app/system';
import type { AiWindowProps } from '../ai/context';
import type { Menu, MenuItem } from '../color/ColorMenu';
import { CoveringMenu } from '../color/CoveringMenu';
import { sourceMediaIds } from '../timeline/NestedSound';
import type { Media, Project, Monitor, Rate, Timeline } from '../engine';
import { useFloating } from '../floating';
import { refusalOf } from '../inspector/refusal';
import { writing } from '../keys';
import { Thumbnails } from '../media/Thumbnails';
import { clipName, clockOf, rateOf, timecode, type Clock } from '../timecode';
import type { Change } from '../timeline/commands';
import { clipOf } from '../timeline/markers';
import type { Transcript, TranscriptChange } from '../videoAiModel';
import { ClipsPanel } from './ClipsPanel';
import {
  addSpeakerOp, markerOp, marksOp, pasteEdits, pieceOf, placementEdits, renameSpeakerOp, speakerDetectionOp, subclipCuts,
  type Piece, type Placement,
} from './edits';
import { transcriptMarks } from './marks';
import {
  allOf, assigning, baseName, clampRange, clipRuns, deleting, found, frameCount, frameOfWord, hasMovingPicture, isTimelineSubject, keptRuns, mediaClock,
  mediaMarks, mediaRows, mediaSpan, mediaWords, newSpeakerId, paragraphOf, paragraphPauseFrames, PARAGRAPH_PAUSE_US, placesOf, rangeOf,
  rowTimecode, runsOf, selectionOf, sentenceOf, silencesOf, speakerDetectionOf, speakerLabel, speakersOf, subtitleBreaksOf, textEditWords, textOf,
  timelineRows, timelineWords, transcriptDigest, usOfFrame, wordAt,
  type Range, type Row, type SearchMode, type Selection, type Shown, type SubtitleBreaks, type TranscriptSubject, type WordRow,
} from './model';
import {
  addShots, applyChanges, cutWords, editTranscript, exportSubtitles, exportText, importTranscript, loadMonitor, seekMonitor, transcriptOfMedia,
  type ExportOf,
} from './rpc';
import { SearchBar } from './SearchBar';
import {
  EditWordsDialog, ExportSubtitlesDialog, NewSpeakerDialog, ResetSpeakersDialog, SubclipDialog, type EditedWord,
} from './TranscriptDialogs';
import { TranscriptText, type PendingShown } from './TranscriptText';
import {
  transcribingOf, useMediaTranscripts, usePlayheads, useTimelineTranscript, type Loaded, type MediaTranscript, type Playheads,
  type TimelineTranscript,
} from './useTranscript';
import { pageLanguage, useTranscriptWords } from './words';
import './transcript.css';

/** What the window is opened on (`ai/windows.tsx` reads it from what `openTranscript` gives): media chosen in the pool, or a timeline. */
export type { TranscriptSubject } from './model';
/** What the window is given (spec §17.1): the context of the AI features, how it is put away, and what it is of. */
export type TranscriptWindowProps = AiWindowProps & { subject: TranscriptSubject };

const NO_IDS: readonly string[] = [];
/** The clock of a window that shows nothing. */
const NO_RATE: Rate = { num: 25, den: 1 };

/** What the window shows: of a media (its words in microseconds, its rate) or of a timeline (its words in frames). */
interface View {
  mode: 'media' | 'timeline';
  media: Media | null;
  timeline: Timeline | null;
  /** The rate that a media's words are made frames at; null for a timeline's, which are frames. */
  rate: Rate | null;
  clock: Clock;
  words: Shown[];
  rows: Row[];
  /** `none` where there is nothing to show. */
  state: 'none' | 'loading' | 'loaded' | 'failed';
  /** Of a media: whether the project names a transcript for it. */
  transcribed: boolean;
  /** Of a media: whether its transcript was made of another file (`media.transcript` `stale`). */
  stale: boolean;
  /**
   * Of a media: whether the words shown are those of the transcript that the project names now, not of one before it while the new
   * one is asked; a change names words by their places, which an edit may move.
   */
  fresh: boolean;
  /** Of a timeline: the clips of it that are not transcribed, and the revision that its words were read at. */
  pending: string[];
  revision: number | null;
}

const EMPTY: Omit<View, 'mode'> = {
  media: null, timeline: null, rate: null, clock: NO_RATE, words: [], rows: [], state: 'none', transcribed: false, stale: false, fresh: false,
  pending: [], revision: null,
};

/** What the window shows of a media, as its transcript is known. */
function mediaView(media: Media | null, loaded: Loaded<MediaTranscript> | undefined, timelines: readonly Timeline[]): View {
  if (media === null) return { ...EMPTY, mode: 'media' };
  const rate = rateOf(media, timelines);
  const value = loaded?.state === 'loaded' ? loaded.value : null;
  const transcript: Transcript | null = value?.transcript ?? null;
  const words = transcript === null ? [] : mediaWords(media.id, transcript);
  const digest = transcriptDigest(media);
  const transcribed = digest !== null;
  // A transcript that the project names and the engine does not have is one that could not be read.
  const state = loaded === undefined ? 'loading' : loaded.state === 'loaded' && transcribed && transcript === null ? 'failed' : loaded.state;
  return {
    ...EMPTY, mode: 'media', media, rate, clock: mediaClock(media, rate), words,
    rows: transcript === null ? [] : mediaRows(words, transcript.sentences),
    state, transcribed, stale: value?.stale === true, fresh: value !== null && (transcript === null || value.digest === undefined || value.digest === digest),
  };
}

/** What the window shows of a timeline, as its words are known. */
function timelineView(timeline: Timeline | null, loaded: Loaded<TimelineTranscript> | null): View {
  if (timeline === null) return { ...EMPTY, mode: 'timeline', transcribed: true };
  const value = loaded?.state === 'loaded' ? loaded.value : null;
  const words = value === null ? [] : timelineWords(value.words);
  const pending = (value?.pending ?? []).flatMap((clip) => {
    const placed = clipOf(timeline, clip);
    return placed === null ? [] : [{ clip, at: placed.clip.start }];
  });
  return {
    ...EMPTY, mode: 'timeline', timeline, clock: clockOf(timeline), words, rows: timelineRows(words, pending),
    state: loaded === null ? 'loading' : loaded.state, transcribed: true, fresh: value !== null, pending: value?.pending ?? [],
    revision: value?.revision ?? null,
  };
}

/** The timeline that the window edits from a media's words, and goes to in timeline mode: the one the timeline monitor has, else the first. */
function currentTimeline(timelines: readonly Timeline[], playheads: Playheads): Timeline | null {
  const played = playheads.timeline?.timeline ?? null;
  const ordinary = (each: Timeline) => each.multicam === undefined;
  return timelines.find(each => each.id === played && ordinary(each)) ?? timelines.find(ordinary) ?? null;
}

/** The media that the clips of a timeline that are not transcribed are cut from, each once. */
function pendingMedia(project: Project, timeline: Timeline | null, pending: readonly string[]): string[] {
  if (timeline === null) return [];
  const media = new Set<string>();
  for (const clip of pending) {
    const source = clipOf(timeline, clip)?.clip;
    if (source) for (const id of sourceMediaIds(project, source, timeline.rate)) media.add(id);
  }
  return [...media];
}

/** A run of words that Search found, and the media whose transcript it is in (null in timeline mode, where all are of one list). */
interface Hit { media: string | null; range: Range }

/** A small dialog of the window. */
type Dialog =
  | { kind: 'edit'; words: Shown[] } | { kind: 'speaker'; range: Range | null } | { kind: 'subclip'; name: string } | { kind: 'export' }
  | { kind: 'reset' };

/** A button of the foot of the window: an icon with its name. */
function FootButton({ id, label, title, Icon, disabled = false, onClick }: {
  id: string; label: string; title?: string; Icon: LucideIcon; disabled?: boolean; onClick: () => void;
}) {
  return <button type="button" className="icon-btn" aria-label={label} title={title ?? label} disabled={disabled} onClick={onClick}
    data-test={`transcript-${id}`}><Icon size={15} aria-hidden="true" /></button>;
}

/**
 * The Transcription window (spec of 2026-11-28 §17.6; Reference Manual 20, pp. 848–862), of the selected media in the pool or of a
 * timeline. It lists the words in sentences, each with its timecode and its speaker; marks the playhead's word, and a click on a
 * word sends the monitor to its end; a double click chooses a word, a drag a range, X the sentence, a triple click the paragraph,
 * Ctrl+A all and Alt+X none, and what is chosen is the In and Out (of media, the source monitor's marks, `set_media`; of a timeline,
 * the marks told to the page, `transcriptMarks`). Its right-click menu edits the words chosen (Edit, Delete, Undelete, Copy, Assign
 * To; in timeline mode Cut, Copy, Paste and Delete change the timeline itself, `timeline.text_edit`); Search finds words across every
 * clip of the Clips panel, and Replace changes them; its Options turn Speaker Detection on, show the speakers, transcribe the clips
 * that are not, remove the silences, make subtitles of a timeline, import a file of subtitles as a clip's transcript, export
 * subtitles and text, and reset the speakers; its foot makes a subclip and a marker of the words chosen and puts them on the timeline
 * (Insert, Append, Place on Top), as the source monitor's edits do. Jobs are asked through `ctx.jobs`; every change is one step of
 * the project, sent one after another at the revision that the one before made, or at the revision that a timeline's words were read
 * at, so that words that moved are refused rather than changed.
 *
 * In the studio it floats over the left of the page, as Resolve's window does, so that the viewer and the timeline stay in sight
 * beside it and keep their keys; Escape within it closes it.
 */
export function TranscriptWindow({ ctx, onClose, subject }: TranscriptWindowProps) {
  const all = useWords();
  const text = useTranscriptWords();
  const { labels, hints } = text;
  const { bridge, session, project } = ctx;
  const timelines: readonly Timeline[] = project.timelines;
  const projectMedia: readonly Media[] = project.media;
  const speakers = speakersOf(project);
  const playheads = usePlayheads(bridge, session);
  const transcribing = useMemo(() => transcribingOf(ctx.jobs.jobs), [ctx.jobs.jobs]);
  const speechModels = useModels(ctx);
  const needed = unmetNeeds(speechModels, [NEEDS_ASR, NEEDS_VAD]);
  const thumbnails = useMemo(() => new Thumbnails(bridge), [bridge, session]);

  // What the window is of: the media of its Clips panel, or a timeline; a window of media goes to the current timeline and back.
  const subjectTimeline = isTimelineSubject(subject) ? subject.timeline : null;
  const ofMedia = subjectTimeline === null;
  const chosenIds: readonly string[] = isTimelineSubject(subject) ? NO_IDS : subject.media;
  const chosenMedia = useMemo(() => chosenIds.map(id => projectMedia.find(each => each.id === id)).filter((each): each is Media => each !== undefined),
    [chosenIds, projectMedia]);
  const [timelineMode, setTimelineMode] = useState(!ofMedia);
  useEffect(() => { setTimelineMode(!ofMedia); }, [ofMedia]);
  const target = subjectTimeline !== null ? timelines.find(each => each.id === subjectTimeline) ?? null : timelines.find(each => each.id === ctx.chosenTimeline && !each.multicam) ?? currentTimeline(timelines, playheads);
  const [shownId, setShownId] = useState<string | null>(null);
  const shownMedia = chosenMedia.find(each => each.id === shownId) ?? chosenMedia[0] ?? null;
  const transcripts = useMediaTranscripts(bridge, session, chosenMedia);
  const timelineLoaded = useTimelineTranscript(bridge, session, timelineMode ? (target?.id ?? null) : null, ctx.revision);
  const view = useMemo(() => (timelineMode ? timelineView(target, timelineLoaded)
    : mediaView(shownMedia, shownMedia === null ? undefined : transcripts.get(shownMedia.id), timelines)),
  [timelineMode, target, timelineLoaded, shownMedia, transcripts, timelines]);

  // What is chosen, and the word that a click went to; both go when what is shown changes.
  const [selection, setSelection] = useState<Selection | null>(null);
  const [cursor, setCursor] = useState<number | null>(null);
  const viewKey = view.mode === 'media' ? `media/${view.media?.id ?? ''}` : `timeline/${view.timeline?.id ?? ''}`;
  useEffect(() => { setSelection(null); setCursor(null); }, [viewKey]);
  const chosen = clampRange(rangeOf(selection), view.words.length);
  const cursorAt = cursor !== null && cursor < view.words.length ? cursor : null;
  const [showSpeakers, setShowSpeakers] = useState(true);
  const anySpeaker = useMemo(() => view.words.some(word => word.speaker !== null), [view.words]);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  // The pieces of media that words cut or copied in timeline mode are said in, for Paste; kept in a ref too, as a paste asked right
  // after a copy runs once the copy has read them.
  const [copied, setCopied] = useState<Piece[] | null>(null);
  const copiedNow = useRef<Piece[] | null>(null);
  const own = useRef<HTMLElement>(null);
  useFloating(own);

  // Search (p. 850): across every clip of the Clips panel, or the timeline's words.
  const [search, setSearch] = useState<{ open: boolean; find: string; mode: SearchMode; replacement: string; at: number }>(
    { open: false, find: '', mode: 'contains', replacement: '', at: 0 });
  const searching = search.open && search.find.trim() !== '';
  const hits = useMemo((): Hit[] => {
    if (!searching) return [];
    if (view.mode === 'timeline') return found(view.words, search.find, search.mode).map(range => ({ media: null, range }));
    return chosenMedia.flatMap((each): Hit[] => {
      const loaded = transcripts.get(each.id);
      const transcript = loaded?.state === 'loaded' ? loaded.value.transcript : null;
      return transcript === null ? [] : found(mediaWords(each.id, transcript), search.find, search.mode).map(range => ({ media: each.id, range }));
    });
  }, [searching, view, search.find, search.mode, chosenMedia, transcripts]);
  const hitAt = hits.length === 0 ? 0 : Math.min(search.at, hits.length - 1);
  const shownMediaId = view.media?.id ?? null;
  const shownHits = useMemo(() => hits.filter(hit => hit.media === null || hit.media === shownMediaId).map(hit => hit.range), [hits, shownMediaId]);
  const atHit = hits[hitAt];
  useEffect(() => {
    if (atHit?.media) setShownId(atHit.media);
  }, [atHit?.media, hitAt, search.find, search.mode]);
  const currentHit = atHit !== undefined && (atHit.media === null || atHit.media === shownMediaId) ? atHit.range : null;
  const counts = view.mode === 'media' && searching
    ? new Map(chosenMedia.map((each): [string, number] => [each.id, hits.filter(hit => hit.media === each.id).length])) : null;

  // The word under the playhead of the monitor that shows what the window shows.
  const source = playheads.source;
  const played = playheads.timeline;
  const playheadAt = view.mode === 'media'
    ? (view.media !== null && view.rate !== null && source !== null && source.media === view.media.id && source.frame !== null
      ? wordAt(view.words, usOfFrame(source.frame, view.rate)) : null)
    : (view.timeline !== null && played !== null && played.timeline === view.timeline.id && played.frame !== null ? wordAt(view.words, played.frame) : null);
  const timelineFrame = (timeline: Timeline) => (played !== null && played.timeline === timeline.id ? played.frame ?? 0 : 0);

  // Every change is one step, sent after the one before has been answered: at the revision that a timeline's words were read at, so
  // that words that moved since are refused; else at the revision that the step before made (or the project's, if newer), so that a
  // change asked right after another is not refused as stale.
  const latest = useRef(ctx.revision);
  const now = useRef({ revision: ctx.revision, fail: (_error: unknown) => {} });
  useEffect(() => { latest.current = ctx.revision; }, [session]);
  const queue = useRef<Promise<void>>(Promise.resolve());
  const stale = hints['The project changed while this was asked, so nothing was applied.'];
  const fail = (error: unknown) => {
    setProblem(refusalOf(error, all.hint.studio, {
      stale, stale_revision: stale, 'out_of_range:srt': hints['The subtitles run past the end of the clip.'],
    }).text);
  };
  now.current = { revision: ctx.revision, fail };
  const enqueue = (work: (revision: number) => Promise<number | null>, readAt: number | null = null) => {
    setProblem(null);
    queue.current = queue.current.then(async () => {
      try {
        const next = await work(readAt ?? Math.max(latest.current, now.current.revision));
        if (next !== null) latest.current = Math.max(latest.current, next);
      } catch (error) {
        now.current.fail(error);
      }
    });
  };
  // What the words shown were read at: of a timeline, the revision of `timeline.transcript`; of media, none (its digest is checked).
  const wordsRead = view.mode === 'timeline' ? view.revision : null;
  const apply = (ops: readonly Change[], readAt: number | null = null) =>
    enqueue(async revision => (await applyChanges(bridge, session, ops, revision)).revision, readAt);
  /** The changes of each media, one step each, each at the revision that the one before made; the last revision. */
  const editEach = async (changes: ReadonlyMap<string, readonly TranscriptChange[]>, revision: number): Promise<number> => {
    let at = revision;
    for (const [media, list] of changes) {
      if (list.length > 0) at = (await editTranscript(bridge, session, media, list, at)).revision;
    }
    return at;
  };
  /** Whether the words shown may be changed by their places: of media, only once its transcript as it now is has been read. */
  const changeable = () => {
    if (view.mode === 'media' && !view.fresh) {
      setProblem(stale);
      return false;
    }
    return true;
  };
  const changeEach = (changes: ReadonlyMap<string, readonly TranscriptChange[]>) => {
    if ([...changes.values()].every(list => list.length === 0) || !changeable()) return;
    enqueue(revision => editEach(changes, revision), wordsRead);
  };
  const byMedia = (runs: ReadonlyMap<string, [number, number][]>, make: (runs: [number, number][]) => TranscriptChange[]) =>
    new Map([...runs].map(([media, list]): [string, TranscriptChange[]] => [media, make(list)]));

  // The monitor that shows what the window shows, loaded where it shows something else, and sent to a frame.
  const show = (monitor: Monitor, item: string, frame: number | null) => {
    const loaded = monitor === 'source' ? source?.media ?? null : played?.timeline ?? null;
    void (async () => {
      if (loaded !== item) await loadMonitor(bridge, session, monitor, item);
      if (monitor === 'timeline') window.dispatchEvent(new CustomEvent('studio-transcript-timeline', { detail: { session, item } }));
      if (frame !== null) await seekMonitor(bridge, session, monitor, frame);
    })().catch(fail);
  };
  const seekWord = (at: number) => {
    const word = view.words[at];
    if (word === undefined) return;
    if (view.mode === 'media' && view.media !== null && view.rate !== null) show('source', view.media.id, frameOfWord(word, view.rate));
    else if (view.timeline !== null) show('timeline', view.timeline.id, frameOfWord(word, null));
  };

  // What is chosen sets the In and Out (pp. 857–859).
  const markRange = (range: Range | null) => {
    if (view.mode === 'media') {
      const { media, rate } = view;
      if (media === null || rate === null) return;
      const marks = range === null ? { mark_in: null, mark_out: null } : mediaMarks(media, mediaSpan(view.words, range, rate), rate);
      const op = marksOp(media, marks);
      if (range !== null) show('source', media.id, null);
      if (op !== null) apply([op]);
    } else if (view.timeline !== null) {
      const timeline = view.timeline.id;
      transcriptMarks.set(range === null ? { timeline, in: null, out: null } : { timeline, in: view.words[range.first].from, out: view.words[range.last].to });
    }
  };
  const choose = (range: Range | null) => {
    setSelection(range === null ? null : selectionOf(range));
    markRange(range);
  };
  const pause = view.timeline !== null ? paragraphPauseFrames(view.timeline.rate) : PARAGRAPH_PAUSE_US;
  const dragFrom = useRef<number | null>(null);
  const dragged = useRef<Range | null>(null);
  const press = (at: number, clicks: number) => {
    if (clicks >= 2) {
      dragFrom.current = null;
      dragged.current = null;
      choose(clicks >= 3 ? paragraphOf(view.rows, view.words, at, pause) : { first: at, last: at });
      return;
    }
    choose(null);
    setCursor(at);
    dragFrom.current = at;
    dragged.current = null;
    seekWord(at);
  };
  const drag = (at: number) => {
    const from = dragFrom.current;
    if (from === null || (at === from && dragged.current === null)) return;
    dragged.current = { first: Math.min(from, at), last: Math.max(from, at) };
    setSelection({ anchor: from, focus: at });
  };
  const release = () => {
    const range = dragged.current;
    dragFrom.current = null;
    dragged.current = null;
    if (range !== null) markRange(range);
  };

  // The tools of the right-click menu (p. 852) and of timeline mode (p. 860).
  /** The words at `places` cut out of the timeline, which ripples (`timeline.text_edit`, spec §12.4), at the revision they were read at. */
  const cutPlaces = (places: readonly number[]) => {
    const timeline = view.timeline;
    const words = textEditWords(view.words, places);
    if (timeline === null || words.length === 0) return;
    enqueue(async revision => (await cutWords(bridge, session, timeline.id, words, revision)).revision, wordsRead);
    choose(null);
    setCursor(places[0] ?? null);
  };
  const remove = (range: Range | null = chosen) => {
    if (range === null) {
      setProblem(hints['Choose words first.']);
      return;
    }
    if (view.mode === 'timeline') cutPlaces(placesOf(range));
    else changeEach(byMedia(runsOf(view.words, placesOf(range), word => !word.deleted), list => deleting(list)));
  };
  const undelete = (range: Range | null = chosen) => {
    if (range === null) return;
    changeEach(byMedia(runsOf(view.words, placesOf(range), word => word.deleted), list => deleting(list, true)));
  };
  const assign = (range: Range | null, speaker: string | null) => {
    if (range === null) return;
    changeEach(byMedia(runsOf(view.words, placesOf(range), word => !word.silence), list => assigning(list, speaker)));
  };
  const assignNew = (range: Range | null, name: string) => {
    if (range === null || !changeable()) return;
    const id = newSpeakerId(speakers);
    const changes = byMedia(runsOf(view.words, placesOf(range), word => !word.silence), list => assigning(list, id));
    const op = addSpeakerOp(speakers, { id, name });
    // The speaker is added first, a step of its own (spec §12.3), and the words are given it at the revision that made it.
    enqueue(async revision => editEach(changes, (await applyChanges(bridge, session, [op], revision)).revision), wordsRead);
  };
  const editWords = (range: Range | null = chosen) => {
    if (range === null) return;
    const words = view.words.slice(range.first, range.last + 1).filter(word => !word.silence);
    if (words.length > 0) setDialog({ kind: 'edit', words });
  };
  const applyEdited = (edited: readonly EditedWord[]) => {
    const changes = new Map<string, TranscriptChange[]>();
    for (const each of edited) changes.set(each.media, [...(changes.get(each.media) ?? []), { kind: 'text', word: each.word, text: each.text }]);
    changeEach(changes);
  };
  /** The pieces of media that words of a timeline are said in, each run of one clip from its first word's start to its last's end. */
  const piecesOf = async (range: Range): Promise<Piece[]> => {
    const runs = clipRuns(view.words, range);
    const read = new Map<string, Transcript | null>();
    for (const run of runs) {
      if (!read.has(run.media)) read.set(run.media, (await transcriptOfMedia(bridge, session, run.media)).transcript);
    }
    return runs.flatMap((run): Piece[] => {
      const media = projectMedia.find(each => each.id === run.media);
      const words = read.get(run.media)?.words;
      const first = words?.[run.first];
      const last = words?.[run.last];
      return media === undefined || first === undefined || last === undefined ? [] : [pieceOf(media, first.start_us, last.end_us, rateOf(media, timelines))];
    });
  };
  const cutRevision = useRef<{ before: number; after: number; timeline: string } | null>(null);
  const copy = (range: Range | null = chosen, removeAfter = false) => {
    if (range === null) return;
    const words: Range = range;
    const said = textOf(view.words, words);
    if (said !== '') {
      const failed = () => setProblem(all.label.studio.clipboardUnsent);
      if (navigator.clipboard?.writeText) void navigator.clipboard.writeText(said).catch(failed);
      else failed();
    }
    if (view.mode !== 'timeline') return;
    const timeline = view.timeline;
    copiedNow.current = null;
    setCopied(null);
    enqueue(async revision => {
      const pieces = await piecesOf(words);
      if (!pieces.length || pieces.length !== clipRuns(view.words, words).length) {
        setProblem(hints['Copy or cut words first, then paste them.']);
        return null;
      }
      copiedNow.current = pieces;
      setCopied(pieces);
      if (!removeAfter || !timeline) return null;
      const marked = textEditWords(view.words, placesOf(words));
      if (!marked.length) return null;
      const result = await cutWords(bridge, session, timeline.id, marked, revision);
      cutRevision.current = { before: revision, after: result.revision, timeline: timeline.id };
      return result.revision;
    }, wordsRead);
  };
  const cut = (range: Range | null = chosen) => {
    if (range === null || view.mode !== 'timeline') return;
    copy(range, true);
    choose(null);
    setCursor(range.first);
  };
  const paste = (range: Range | null = chosen) => {
    const timeline = view.timeline;
    if (timeline === null) return;
    const at = range !== null ? view.words[range.first].from : cursorAt !== null ? view.words[cursorAt].from : timelineFrame(timeline);
    enqueue(async (revision) => {
      const pieces = copiedNow.current;
      if (pieces === null || pieces.length === 0) {
        setProblem(hints['Copy or cut words first, then paste them.']);
        return null;
      }
      const previous = cutRevision.current;
      const expected = previous?.timeline === timeline.id && previous.before === revision ? previous.after : revision;
      return (await applyChanges(bridge, session, pasteEdits(timeline, pieces, at), expected)).revision;
    }, wordsRead);
  };
  const assignItems = (range: Range | null): MenuItem[] => [
    ...speakers.map((speaker): MenuItem => ({ id: `speaker-${speaker.id}`, label: speakerLabel(speakers, speaker.id, labels.Speaker), run: () => assign(range, speaker.id) })),
    { id: 'new-speaker', label: labels['New Speaker'], run: () => setDialog({ kind: 'speaker', range }) },
    { id: 'no-speaker', label: labels['No Speaker'], run: () => assign(range, null) },
  ];
  const editItems = (range: Range | null): MenuItem[] => {
    const none = range === null;
    const struck = range !== null && view.words.slice(range.first, range.last + 1).some(word => word.deleted);
    const ofTimeline = view.mode === 'timeline';
    return [
      { id: 'edit', label: labels.Edit, disabled: none, run: () => editWords(range) },
      ...(ofTimeline ? [{ id: 'cut', label: labels.Cut, keys: 'Ctrl+X', disabled: none, run: () => cut(range) }] : []),
      { id: 'copy', label: labels.Copy, keys: 'Ctrl+C', disabled: none, run: () => copy(range) },
      ...(ofTimeline ? [{ id: 'paste', label: labels.Paste, keys: 'Ctrl+V', disabled: copied === null || copied.length === 0, run: () => paste(range) }] : []),
      { id: 'delete', label: labels.Delete, disabled: none, run: () => remove(range) },
      { id: 'undelete', label: labels.Undelete, disabled: !struck, run: () => undelete(range) },
      { id: 'assign', label: labels['Assign To'], disabled: none, items: assignItems(range) },
    ];
  };
  const openMenu = (at: number | null, x: number, y: number) => {
    let range = chosen;
    if (at !== null && (range === null || at < range.first || at > range.last)) {
      range = { first: at, last: at };
      choose(range);
    }
    setMenu({ x, y, label: labels.Transcript, items: editItems(range) });
  };
  const key = (event: KeyboardEvent<HTMLElement>) => {
    if (event.nativeEvent.isComposing || writing(event.target)) return;
    const control = event.ctrlKey || event.metaKey;
    const letter = event.key.length === 1 ? event.key.toLowerCase() : event.key;
    const plain = !control && !event.altKey && !event.shiftKey;
    let done = true;
    if (!control && !event.altKey && view.words.length && (letter === 'ArrowLeft' || letter === 'ArrowRight')) {
      const anchor = selection?.anchor ?? cursorAt ?? 0;
      const focus = selection?.focus ?? cursorAt;
      const next = focus === null ? 0 : Math.max(0, Math.min(view.words.length - 1, focus + (letter === 'ArrowRight' ? 1 : -1)));
      const span = { anchor: event.shiftKey ? anchor : next, focus: next };
      setCursor(next);
      setSelection(span);
      markRange(rangeOf(span));
      own.current?.querySelector<HTMLElement>('[data-at="' + next + '"]')?.scrollIntoView?.({ block: 'nearest' });
    } else if (control && !event.altKey && !event.shiftKey && letter === 'a') choose(allOf(view.words));
    else if (event.altKey && !control && (letter === 'x' || event.code === 'KeyX')) choose(null);
    else if (plain && letter === 'x') {
      const at = cursorAt ?? chosen?.first ?? null;
      if (at !== null) choose(sentenceOf(view.rows, at));
    } else if (control && !event.altKey && letter === 'c') copy();
    else if (control && !event.altKey && letter === 'x' && view.mode === 'timeline') { if (!event.repeat) cut(); }
    else if (control && !event.altKey && letter === 'v' && view.mode === 'timeline') paste();
    else if (!control && !event.altKey && (event.key === 'Delete' || event.key === 'Backspace')) { if (!event.repeat) remove(); }
    else done = false;
    if (done) {
      event.preventDefault();
      event.stopPropagation();
    }
  };

  // The tools of the foot (pp. 851, 858–859).
  const place = (kind: Placement) => {
    const { media, rate } = view;
    if (media === null || rate === null) return;
    if (target === null) {
      setProblem(hints['There is no timeline to edit.']);
      return;
    }
    // The words chosen, or, where some are struck out, all of them: a struck range is never put on the timeline (p. 852).
    const range = chosen ?? (view.words.some(word => word.deleted) ? allOf(view.words) : null);
    const pieces = range === null ? [] : keptRuns(view.words, range).map(run => pieceOf(media, run.from, run.to, rate));
    if (range !== null && pieces.length === 0) return;
    apply(placementEdits(kind, target, media.id, pieces, timelineFrame(target)));
  };
  const subclippable = view.media !== null && hasMovingPicture(view.media);
  const askSubclip = () => {
    const { media, rate } = view;
    if (media === null || rate === null) return;
    if (chosen === null) {
      setProblem(hints['Choose words first.']);
      return;
    }
    const span = mediaSpan(view.words, chosen, rate);
    setDialog({ kind: 'subclip', name: `${baseName(media.name)} ${timecode(span.from, view.clock)}` });
  };
  /**
   * Create Subclip (p. 858): a media of the words chosen, made by the engine as it makes the shots of Add Cuts to Media Pool
   * (`scene.add_to_pool`, cut at the first frame of the words and at the frame after their last); of the shots it made, the one of the
   * words is kept and named, and those before and after it are taken away, in a step of their own.
   */
  const subclip = (name: string) => {
    const { media, rate } = view;
    if (media === null || rate === null || chosen === null) return;
    const span = mediaSpan(view.words, chosen, rate);
    const cuts = subclipCuts(span, frameCount(media, rate));
    enqueue(async (revision) => {
      const made = await addShots(bridge, session, media.id, cuts, revision, { from: span.from, name });
      if (!made.added.length) setProblem(hints['The subclip could not be made.']);
      return made.revision;
    });
  };
  const marker = () => {
    const timeline = view.timeline;
    if (timeline === null) return;
    const at = chosen !== null ? view.words[chosen.first].from : cursorAt !== null ? view.words[cursorAt].from : timelineFrame(timeline);
    const length = chosen !== null ? view.words[chosen.last].to - view.words[chosen.first].from : 0;
    const op = markerOp(timeline, at, length);
    if (op === null) {
      setProblem(hints['A marker is there already.']);
      return;
    }
    apply([op], wordsRead);
  };

  // The Options (p. 850).
  const speakerDetection = speakerDetectionOf(project);
  const missing = view.mode === 'media'
    ? chosenMedia.filter(each => transcriptDigest(each) === null && Boolean(each.facts.audio) && !transcribing.has(each.id)).map(each => each.id)
    : pendingMedia(project, view.timeline, view.pending).filter(id => !transcribing.has(id) && !project.media.some(m => m.id === id && transcriptDigest(m) !== null));
  const transcribeMissing = () => { for (const media of missing) void ctx.jobs.ask({ kind: 'transcribe', media }); };
  const silences = useMemo(() => silencesOf(view.words), [view.words]);
  // Remove Silent Portions (p. 853): in timeline mode the silences are cut out of the timeline (`timeline.text_edit`); of media, they
  // are struck out of its transcript, so that an edit of its range leaves them out.
  const removeSilences = () => {
    if (silences.length === 0) return;
    if (view.mode === 'timeline') cutPlaces(silences);
    else changeEach(byMedia(runsOf(view.words, silences), list => deleting(list)));
  };
  const exportOf = (): ExportOf | null => (view.mode === 'media' ? (view.media === null ? null : { media: view.media.id })
    : (view.timeline === null ? null : { timeline: view.timeline.id }));
  const fileName = () => baseName(view.mode === 'media' ? view.media?.name ?? '' : view.timeline?.name ?? '') || labels.Transcription;
  const saveText = async (kind: 'transcript' | 'subtitles', name: string, { text, pending = [], stale = [] }: import('../videoAiEngine').TextWritten) => {
    const warnings = [];
    if (pending.length) warnings.push(labels['Untranscribed clips'] + ' · ' + pending.join(', '));
    if (stale.length) warnings.push(labels['Outdated transcripts'] + ' · ' + stale.map(id => projectMedia.find(m => m.id === id)?.name ?? id).join(', '));
    if (warnings.length && !window.confirm([...warnings, labels['Export incomplete text anyway?']].join('\n'))) return;
    const answer = await ctx.bridge.saveTextFile?.({ language: pageLanguage(), kind, name, text });
    if (answer === undefined || !answer.ok) setProblem(hints['The words could not be saved to a file.']);
  };
  const exportTextFile = () => {
    const of = exportOf();
    if (of === null) return;
    const name = `${fileName()}.txt`;
    enqueue(async () => {
      await saveText('transcript', name, await exportText(bridge, session, of, showSpeakers, labels.Speaker));
      return null;
    });
  };
  const exportSubtitleFile = (breaks: SubtitleBreaks) => {
    const of = exportOf();
    if (of === null) return;
    const name = `${fileName()}.srt`;
    enqueue(async () => {
      await saveText('subtitles', name, await exportSubtitles(bridge, session, of, breaks));
      return null;
    });
  };
  const importSubtitles = () => {
    const media = view.media;
    if (media === null) return;
    enqueue(async () => {
      const answer = await ctx.bridge.chooseTextFile?.({ language: pageLanguage(), kind: 'subtitles' });
      if (answer === undefined || !answer.ok) {
        const reason = (answer?.error.data as { reason?: string } | null)?.reason;
        setProblem(reason === 'not_text' ? all.hint.studio.subtitles['Save the file as UTF-8 or UTF-16 and try again.']
          : reason === 'too_large' ? all.hint.studio.subtitles['Choose a text file of at most 16 MiB.'] : hints['The file could not be read as subtitles.']);
        return null;
      }
      if (answer.result === null) return null;
      // The file was chosen while the dialog of the system was open: the revision is the newest known once it is.
      const revision = Math.max(latest.current, now.current.revision);
      return (await importTranscript(bridge, session, media.id, answer.result.text, answer.result.name, revision)).revision;
    });
  };
  const exportable = view.state === 'loaded' && view.words.length > 0;
  const options: MenuItem[] = [
    { id: 'speaker-detection', label: labels['Speaker Detection'], checked: speakerDetection, run: () => apply([speakerDetectionOp(!speakerDetection)]) },
    { id: 'display-speakers', label: labels['Display Speakers'], checked: showSpeakers, run: () => setShowSpeakers(on => !on) },
    { id: 'transcribe-missing', label: labels['Transcribe Missing Clips'], disabled: missing.length === 0 || needed.length > 0, run: transcribeMissing },
    { id: 'remove-silences', label: labels['Remove Silent Portions'], disabled: silences.length === 0, run: removeSilences },
    {
      id: 'create-subtitles', label: labels['Create Subtitles from Audio'], disabled: view.mode !== 'timeline' || view.timeline === null,
      run: () => {
        if (!view.timeline) return;
        const marks = transcriptMarks.get();
        ctx.openWindow('subtitles', { timeline: view.timeline.id,
          ...(marks?.timeline === view.timeline.id && marks.in !== null ? { from: marks.in, to: marks.out } : {}) });
      },
    },
    { id: 'import-subtitles', label: labels['Import Subtitles'], disabled: view.mode !== 'media' || view.media === null, run: importSubtitles },
    { id: 'export-subtitles', label: labels['Export Subtitles'], disabled: !exportable, run: () => setDialog({ kind: 'export' }) },
    { id: 'export-text', label: labels['Export Text'], disabled: !exportable, run: exportTextFile },
    { id: 'reset-speakers', label: labels['Reset Speaker Data'], disabled: speakers.length === 0 && !anySpeaker, run: () => setDialog({ kind: 'reset' }) },
  ];

  // How rows, speakers and clips that are not transcribed are shown.
  const speakerOf = (id: string | null) => speakerLabel(speakers, id, labels.Speaker);
  const nameOf = (id: string) => speakers.find(each => each.id === id)?.name ?? '';
  const timecodeOf = (row: WordRow) => rowTimecode(row, view.clock, view.rate);
  const pendingOf = (clip: string): PendingShown => {
    const placed = view.timeline === null ? null : clipOf(view.timeline, clip);
    if (placed === null) return { name: clip, timecode: '', share: null };
    const from = placed.clip.source;
    const share = from.kind === 'media' ? transcribing.get(from.media) : undefined;
    return { name: clipName(placed.clip, projectMedia) ?? '', timecode: timecode(placed.clip.start, view.clock), share: share ?? null };
  };
  const shownShare = view.media === null ? undefined : transcribing.get(view.media.id);
  const empty = view.state === 'failed' ? hints['The transcript could not be read.']
    : view.mode === 'timeline' && view.state === 'loaded' ? hints['No clip of this timeline is transcribed yet.']
      : view.state === 'loaded' && view.media && transcriptDigest(view.media) !== null ? hints['No speech was detected.'] : '';
  const step = (by: 1 | -1) => {
    if (hits.length === 0) return;
    const next = (hitAt + by + hits.length) % hits.length;
    setSearch(old => ({ ...old, at: next }));
    const hit = hits[next];
    if (hit.media !== null && hit.media !== shownMediaId) setShownId(hit.media);
  };
  const replaceAll = () => {
    if (hits.length === 0 || search.replacement.trim() === '') return;
    const change: TranscriptChange = { kind: 'replace', find: search.find.trim(), with: search.replacement.trim(), whole: search.mode === 'word' };
    const media = view.mode === 'timeline'
      ? [...new Set(hits.flatMap(hit => placesOf(hit.range).map(at => view.words[at]?.media).filter((id): id is string => id !== undefined)))]
      : [...new Set(hits.map(hit => hit.media).filter((id): id is string => id !== null))];
    const scope = media.map(id => projectMedia.find(each => each.id === id)?.name ?? id);
    if (!window.confirm(hints['Replace all matches in the complete transcripts of these clips.'] + '\n' + scope.join(', '))) return;
    // Replace looks through the whole transcript of each media found in, as the engine keeps one transcript a media; it names no
    // word by its place, so it is sent at the newest revision known whatever was read.
    const changes = new Map(media.map((id): [string, TranscriptChange[]] => [id, [change]]));
    enqueue(revision => editEach(changes, revision));
  };
  const subjectName = view.mode === 'timeline' ? view.timeline?.name ?? '' : view.media?.name ?? '';

  // Escape closes the window, unless something of it took the key first (a menu, a dialog, the search, a field written in).
  const leave = (event: KeyboardEvent<HTMLElement>) => {
    if (!event.defaultPrevented && menu === null && dialog === null && event.target instanceof HTMLButtonElement) key(event);
    if (event.key !== 'Escape' || event.defaultPrevented || event.nativeEvent.isComposing || writing(event.target) || menu !== null || dialog !== null) return;
    event.preventDefault();
    event.stopPropagation();
    onClose();
  };

  return <section ref={own} className="transcript" aria-label={labels.Transcription} data-mode={view.mode} data-test="transcript-window"
    data-media={ofMedia ? chosenIds.join(' ') : undefined} data-timeline={subjectTimeline ?? undefined} onKeyDown={leave}>
    <header className="transcript-head">
      <h2 className="transcript-title">{view.mode === 'timeline' ? labels['Timeline Transcription'] : labels.Transcription}</h2>
      <span className="transcript-subject" title={subjectName} data-test="transcript-subject">{subjectName}</span>
      <span className="transcript-gap" />
      {ofMedia && <button type="button" className="icon-btn" aria-pressed={timelineMode} aria-label={labels['Timeline Transcription']}
        title={labels['Timeline Transcription']} disabled={!timelineMode && target === null} onClick={() => setTimelineMode(on => !on)}
        data-test="transcript-mode"><Film size={15} aria-hidden="true" /></button>}
      <button type="button" className="icon-btn" aria-pressed={search.open} aria-label={labels.Search} title={labels.Search}
        onClick={() => setSearch(old => ({ ...old, open: !old.open }))} data-test="transcript-search-open"><Search size={15} aria-hidden="true" /></button>
      <button type="button" className="icon-btn" aria-label={labels['Export Text']} title={labels['Export Text']} disabled={!exportable}
        onClick={exportTextFile} data-test="transcript-export-text"><FileDown size={15} aria-hidden="true" /></button>
      <button type="button" className="icon-btn" aria-label={labels.Options} title={labels.Options} aria-haspopup="menu" data-test="transcript-options"
        onClick={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          setMenu({ x: box.left, y: box.bottom, label: labels.Options, items: options });
        }}><Ellipsis size={15} aria-hidden="true" /></button>
      <button type="button" className="icon-btn" aria-label={text.close} title={text.close} onClick={onClose} data-test="transcript-close">
        <X size={15} aria-hidden="true" /></button>
    </header>
    {problem !== null && <div className="transcript-problem" role="alert" data-test="transcript-problem">
      <p>{problem}</p>
      <button type="button" className="icon-btn" aria-label={text.close} title={text.close} onClick={() => setProblem(null)}><X size={14} aria-hidden="true" /></button>
    </div>}
    {needed.length > 0 && missing.length > 0 && <div className="transcript-note" data-test="transcript-model">
      <p>{hints['Transcribing needs a speech model that is not installed.']}</p>
      <ModelSetup ids={needed.flat(2)} listed={speechModels} open={id => ctx.openSettings('ai', id)} test="transcript-download" />
    </div>}
    {view.mode === 'media' && view.media !== null && (!view.transcribed || (view.state === 'loaded' && !view.words.length)) && <div className="transcript-note" data-test="transcript-not-transcribed">
      <p>{shownShare === undefined ? (view.transcribed ? hints['No speech was detected.'] : hints['This clip has no transcript yet.']) : `${labels.Transcribing} ${Math.round(shownShare * 100)}%`}</p>
      {shownShare === undefined && Boolean(view.media.facts.audio) && <button type="button" className="btn" data-test="transcript-transcribe" disabled={needed.length > 0}
        onClick={() => { if (view.media !== null) void ctx.jobs.ask({ kind: 'transcribe', media: view.media.id, again: view.transcribed }); }}>{labels.Transcribe}</button>}
    </div>}
    {view.stale && <div className="transcript-note" data-test="transcript-stale"><p>{hints['This transcript was made of another file, so its words may not match the sound.']}</p></div>}
    {search.open && <SearchBar find={search.find} mode={search.mode} replacement={search.replacement} count={hits.length} at={hitAt} text={text}
      onFind={find => setSearch(old => ({ ...old, find, at: 0 }))} onMode={mode => setSearch(old => ({ ...old, mode, at: 0 }))}
      onReplacement={replacement => setSearch(old => ({ ...old, replacement }))} onStep={step} onReplace={replaceAll}
      onClose={() => setSearch(old => ({ ...old, open: false }))} />}
    <div className="transcript-body">
      {view.mode === 'media' && chosenMedia.length > 1 && <ClipsPanel media={chosenMedia} shown={shownMediaId} thumbnails={thumbnails} counts={counts}
        transcribed={each => transcriptDigest(each) !== null} text={text} onShow={setShownId} />}
      <TranscriptText rows={view.rows} words={view.words} chosen={chosen} playhead={playheadAt} hits={shownHits} current={currentHit}
        showSpeakers={showSpeakers && anySpeaker} speakerOf={speakerOf} nameOf={nameOf} timecodeOf={timecodeOf} pendingOf={pendingOf} empty={empty}
        text={text} onPress={press} onDrag={drag} onRelease={release} onMenu={openMenu} onKey={key}
        onRename={(id, name) => apply([renameSpeakerOp(id, name)])} />
    </div>
    <footer className="transcript-foot">
      {view.mode === 'media' ? <>
        <FootButton id="subclip" label={labels['Create Subclip']} Icon={Clapperboard} disabled={chosen === null || !subclippable}
          title={subclippable ? labels['Create Subclip'] : hints['Only video media can be made into a subclip.']} onClick={askSubclip} />
        <FootButton id="marker" label={labels.Marker} title={hints['Media has no markers of its own, so mark the clips on the timeline instead.']}
          Icon={Bookmark} disabled onClick={() => {}} />
        <FootButton id="remove-silences" label={labels['Remove Silent Portions']} Icon={RemoveFormatting} disabled={silences.length === 0} onClick={removeSilences} />
        <span className="transcript-gap" />
        <span className="caption" data-test="transcript-destination">{target?.name}</span>
        <FootButton id="place-on-top" label={labels['Place on Top']} Icon={Layers} disabled={view.state !== 'loaded'} onClick={() => place('place_on_top')} />
        <FootButton id="insert" label={labels.Insert} Icon={ArrowDownToLine} disabled={view.state !== 'loaded'} onClick={() => place('insert')} />
        <FootButton id="append" label={labels.Append} Icon={ListEnd} disabled={view.state !== 'loaded'} onClick={() => place('append')} />
      </> : <>
        <FootButton id="marker" label={labels.Marker} Icon={Bookmark} disabled={view.timeline === null} onClick={marker} />
        <FootButton id="remove-silences" label={labels['Remove Silent Portions']} Icon={RemoveFormatting} disabled={silences.length === 0} onClick={removeSilences} />
        <span className="transcript-gap" />
        <FootButton id="cut" label={labels.Cut} title={`${labels.Cut} (${shortcutOf('Ctrl+X')})`} Icon={Scissors} disabled={chosen === null} onClick={() => cut()} />
        <FootButton id="copy" label={labels.Copy} title={`${labels.Copy} (${shortcutOf('Ctrl+C')})`} Icon={Copy} disabled={chosen === null} onClick={() => copy()} />
        <FootButton id="paste" label={labels.Paste} title={`${labels.Paste} (${shortcutOf('Ctrl+V')})`} Icon={ClipboardPaste} disabled={copied === null || copied.length === 0}
          onClick={() => paste()} />
        <FootButton id="delete" label={labels.Delete} Icon={Trash2} disabled={chosen === null} onClick={() => remove()} />
      </>}
    </footer>
    {chosen === null && view.words.length > 0 && <p className="caption transcript-hint" data-test="transcript-how">
      {hints['Click a word to go to it, and drag over words to set In and Out.']}</p>}
    {menu !== null && <CoveringMenu menu={menu} onClose={() => setMenu(null)} />}
    {dialog?.kind === 'edit' && <EditWordsDialog words={dialog.words} text={text} onApply={applyEdited} onClose={() => setDialog(null)} />}
    {dialog?.kind === 'speaker' && <NewSpeakerDialog text={text} onApply={name => assignNew(dialog.range, name)} onClose={() => setDialog(null)} />}
    {dialog?.kind === 'subclip' && <SubclipDialog initial={dialog.name} text={text} onCreate={subclip} onClose={() => setDialog(null)} />}
    {dialog?.kind === 'export' && <ExportSubtitlesDialog initial={subtitleBreaksOf(project)} text={text} onExport={exportSubtitleFile} onClose={() => setDialog(null)} />}
    {dialog?.kind === 'reset' && <ResetSpeakersDialog text={text} onReset={() => {
        setProblem(null);
        void ctx.jobs.ask({ kind: 'speakers', reset: true }).then(job => { if (!job) setProblem(all.hint.studio.failed); }, fail);
      }} onClose={() => setDialog(null)} />}
  </section>;
}
