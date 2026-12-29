import { memo, useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from 'react';
import { contextClick } from '../clicks';
import { SILENCE_TEXT, type Range, type Row, type Shown, type WordRow } from './model';
import type { TranscriptWords } from './words';

/** What a row of a clip that is not transcribed shows: the clip's name, where it begins, and how far its transcription has come. */
export interface PendingShown { name: string; timecode: string; share: number | null }

/** The place of the word that an event is on, or null. */
function placeOf(target: EventTarget | null): number | null {
  const element = target instanceof Element ? target.closest<HTMLElement>('[data-at]') : null;
  const at = element?.dataset.at;
  return at === undefined ? null : Number(at);
}

/**
 * The name of a speaker at the head of a row: a double click writes a new one in its place (p. 854), sent when Enter is pressed or
 * the field is left, put back by Escape. A row of no speaker has an empty head.
 */
function SpeakerHead({ id, label, name, words, onRename }: {
  id: string | null; label: string; name: string; words: TranscriptWords; onRename: (id: string, name: string) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  if (id !== null && draft !== null) {
    const send = () => {
      setDraft(null);
      if (draft.trim() !== name) onRename(id, draft);
    };
    return <input className="field transcript-speaker-field" aria-label={words.labels['Speaker name']} value={draft} maxLength={100} autoFocus
      onChange={event => setDraft(event.target.value)} onBlur={send} data-test="transcript-speaker-field"
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        event.stopPropagation();
        if (event.key === 'Enter') { event.preventDefault(); send(); } else if (event.key === 'Escape') { event.preventDefault(); setDraft(null); }
      }} />;
  }
  return <span className="transcript-speaker" title={label} data-speaker={id ?? undefined} data-test="transcript-speaker"
    onDoubleClick={() => { if (id !== null) setDraft(name); }}>{label}</span>;
}

/**
 * The words of the window (p. 849), a row for each sentence of one speaker, with its timecode and, where speakers are shown, its
 * speaker; a silence as "(...)"; the words chosen, those found, the one found now, those struck out and the playhead's marked; a row
 * for each clip that is not transcribed. What a press, a drag, a release, a right click or a key does is the window's: this only says
 * which word it was on. A press tells how many clicks it is of (two choose the word, three its paragraph).
 */
export function TranscriptText({
  rows, words, chosen, playhead, hits, current, showSpeakers, speakerOf, nameOf, timecodeOf, pendingOf, empty, text,
  onPress, onDrag, onRelease, onMenu, onKey, onRename,
}: {
  rows: readonly Row[];
  words: readonly Shown[];
  chosen: Range | null;
  playhead: number | null;
  hits: readonly Range[];
  current: Range | null;
  showSpeakers: boolean;
  /** How a speaker is shown, and the name that it has (empty for one shown by its place). */
  speakerOf: (id: string | null) => string;
  nameOf: (id: string) => string;
  timecodeOf: (row: WordRow) => string;
  pendingOf: (clip: string) => PendingShown;
  /** What is said where there is no row. */
  empty: string;
  text: TranscriptWords;
  onPress: (at: number, clicks: number) => void;
  onDrag: (at: number) => void;
  onRelease: () => void;
  onMenu: (at: number | null, x: number, y: number) => void;
  onKey: (event: KeyboardEvent<HTMLDivElement>) => void;
  onRename: (id: string, name: string) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const release = useRef(onRelease);
  release.current = onRelease;
  // Each word found is 1, each of the one found now 2.
  const marks = useMemo(() => {
    const marked = new Uint8Array(words.length);
    for (const hit of hits) for (let at = hit.first; at <= hit.last && at < words.length; at++) marked[at] = 1;
    if (current !== null) for (let at = current.first; at <= current.last && at < words.length; at++) marked[at] = 2;
    return marked;
  }, [words.length, hits, current]);
  // The words found now are brought into view as Search goes to them.
  const shownFirst = current?.first ?? null;
  useEffect(() => {
    if (shownFirst === null) return;
    box.current?.querySelector<HTMLElement>(`[data-at="${shownFirst}"]`)?.scrollIntoView?.({ block: 'nearest' });
  }, [shownFirst, current?.last]);
  const press = (event: MouseEvent<HTMLDivElement>) => {
    // On a Mac the left button pressed with Control is the right one, which opens the menu: it neither chooses a word nor moves the playhead.
    if (event.button !== 0 || contextClick(event)) return;
    const at = placeOf(event.target);
    if (at === null) return;
    const up = () => { window.removeEventListener('mouseup', up); release.current(); };
    window.addEventListener('mouseup', up);
    onPress(at, event.detail);
  };
  const over = (event: MouseEvent<HTMLDivElement>) => {
    if ((event.buttons & 1) === 0) return;
    const at = placeOf(event.target);
    if (at !== null) onDrag(at);
  };
  return <div ref={box} className="transcript-text" role="region" aria-label={text.labels.Transcript} tabIndex={0} data-test="transcript-text"
    onMouseDown={press} onMouseOver={over} onKeyDown={onKey}
    onContextMenu={(event) => { event.preventDefault(); onMenu(placeOf(event.target), event.clientX, event.clientY); }}>
    {rows.length === 0 && <p className="transcript-empty" data-test="transcript-empty">{empty}</p>}
    {rows.map((row) => {
      const speakers = showSpeakers ? 'on' : 'off';
      if (row.kind === 'pending') {
        const pending = pendingOf(row.clip);
        return <div key={`pending/${row.clip}`} className="transcript-row transcript-pending" data-speakers={speakers} data-clip={row.clip} data-test="transcript-pending">
          <span className="transcript-timecode">{pending.timecode}</span>
          {showSpeakers && <span className="transcript-speaker" />}
          <p className="transcript-words">
            <span className="transcript-pending-name">{pending.name}</span>{' '}
            <span>{pending.share === null ? text.labels['Transcription Pending'] : `${text.labels.Transcribing} ${Math.round(pending.share * 100)}%`}</span>
          </p>
        </div>;
      }
      const label = speakerOf(row.speaker);
      return <div key={`words/${row.first}`} className="transcript-row" data-speakers={speakers} data-test="transcript-row">
        <span className="transcript-timecode">{timecodeOf(row)}</span>
        {showSpeakers && <SpeakerHead id={row.speaker} label={label} name={row.speaker === null ? '' : nameOf(row.speaker)} words={text} onRename={onRename} />}
        <RowWords row={row} words={words} chosen={chosen} marks={marks} silence={text.labels.Silence}
          playhead={playhead !== null && playhead >= row.first && playhead < row.end ? playhead : null} />
      </div>;
    })}
  </div>;
}

const RowWords = memo(function RowWords({ row, words, chosen, playhead, marks, silence }: {
  row: WordRow; words: readonly Shown[]; chosen: Range | null; playhead: number | null; marks: Uint8Array; silence: string;
}) {
  const word = (at: number, first: number) => {
    const shown = words[at];
    const space = at > first && !shown.joined ? ' ' : null;
    return <span key={at}>{space}<span className="transcript-word" data-at={at} data-test="transcript-word"
      data-chosen={chosen !== null && at >= chosen.first && at <= chosen.last ? '' : undefined}
      data-found={marks[at] === 1 ? '' : undefined} data-current={marks[at] === 2 ? '' : undefined}
      data-deleted={shown.deleted ? '' : undefined} data-silence={shown.silence ? '' : undefined}
      data-playhead={playhead === at ? '' : undefined}
      aria-label={shown.silence ? silence : undefined}>{shown.silence ? SILENCE_TEXT : shown.text}</span></span>;
  };
  return <p className="transcript-words">{Array.from({ length: row.end - row.first }, (_, index) => word(row.first + index, row.first))}</p>;
});
