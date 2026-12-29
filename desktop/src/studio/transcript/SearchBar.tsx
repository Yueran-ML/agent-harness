import { ChevronDown, ChevronUp, X } from 'lucide-react';
import type { SearchMode } from './model';
import type { TranscriptWords } from './words';

/**
 * The Search and Replace bar of the window (p. 850): Contains or Full Word, what to find, which match of how many is shown (Enter
 * goes to the next, Shift+Enter to the one before), and what Replace puts in place of every match, across every clip that Search
 * looks in. Escape puts it away.
 */
export function SearchBar({ find, mode, replacement, count, at, text, onFind, onMode, onReplacement, onStep, onReplace, onClose }: {
  find: string;
  mode: SearchMode;
  replacement: string;
  /** How many matches there are, and which is shown (from 0). */
  count: number;
  at: number;
  text: TranscriptWords;
  onFind: (find: string) => void;
  onMode: (mode: SearchMode) => void;
  onReplacement: (replacement: string) => void;
  onStep: (by: 1 | -1) => void;
  onReplace: () => void;
  onClose: () => void;
}) {
  const { labels, hints } = text;
  const leave = (key: string) => key === 'Escape';
  return <div className="transcript-search" role="search" aria-label={labels.Search} data-test="transcript-search">
    <select className="field" aria-label={labels.Search} value={mode} onChange={event => onMode(event.target.value === 'word' ? 'word' : 'contains')}
      data-test="transcript-search-mode">
      <option value="contains">{labels.Contains}</option>
      <option value="word">{labels['Full Word']}</option>
    </select>
    <input className="field" aria-label={labels['Search for']} placeholder={labels['Search for']} value={find} autoFocus spellCheck={false}
      onChange={event => onFind(event.target.value)} data-test="transcript-find"
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === 'Enter') { event.preventDefault(); if (count > 0) onStep(event.shiftKey ? -1 : 1); }
        else if (leave(event.key)) { event.preventDefault(); event.stopPropagation(); onClose(); }
      }} />
    <span className="caption transcript-matches" title={labels.Matches} data-test="transcript-matches">{count === 0 ? '0' : `${at + 1}/${count}`}</span>
    <button type="button" className="icon-btn" aria-label={labels['Previous match']} title={labels['Previous match']} disabled={count === 0}
      onClick={() => onStep(-1)} data-test="transcript-previous"><ChevronUp size={14} aria-hidden="true" /></button>
    <button type="button" className="icon-btn" aria-label={labels['Next match']} title={labels['Next match']} disabled={count === 0}
      onClick={() => onStep(1)} data-test="transcript-next"><ChevronDown size={14} aria-hidden="true" /></button>
    <input className="field" aria-label={labels['Replace with']} placeholder={labels['Replace with']} value={replacement} spellCheck={false}
      onChange={event => onReplacement(event.target.value)} data-test="transcript-replacement"
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (leave(event.key)) { event.preventDefault(); event.stopPropagation(); onClose(); }
      }} />
    <button type="button" className="btn" disabled={count === 0 || replacement.trim() === ''} onClick={onReplace} data-test="transcript-replace">{labels['Replace all']}</button>
    <button type="button" className="icon-btn" aria-label={text.close} title={text.close} onClick={onClose} data-test="transcript-search-close"><X size={14} aria-hidden="true" /></button>
    {find !== '' && count === 0 && <p className="caption transcript-hint" role="status" data-test="transcript-none-found">{hints['Nothing was found.']}</p>}
  </div>;
}
