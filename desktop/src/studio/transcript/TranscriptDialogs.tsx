import { useId, useState } from 'react';
import { Sheet } from '../../app/Sheet';
import { boundedBreak, type Shown, type SubtitleBreaks } from './model';
import type { TranscriptWords } from './words';

/** The most words that Edit shows at once, a field each. */
export const MOST_EDITED = 60;
/** The longest text of a word, of a speaker's name (spec §3.2), and of the name of media. */
export const LONGEST_WORD = 200;
export const LONGEST_SPEAKER = 100;
export const LONGEST_NAME = 255;

/** A word whose text was changed in Edit: its media, its place in that media's transcript, and its new text. */
export interface EditedWord { media: string; word: number; text: string }

/**
 * Edit (p. 852): the words chosen, a field each, as each is written; Apply sends those whose text changed, each a word of its own,
 * as a transcript keeps them. A word left empty keeps its text.
 */
export function EditWordsDialog({ words, text, onApply, onClose }: {
  words: readonly Shown[]; text: TranscriptWords; onApply: (edited: EditedWord[]) => void; onClose: () => void;
}) {
  const { labels, hints } = text;
  const [offset, setOffset] = useState(0);
  const [drafts, setDrafts] = useState<string[]>(() => words.map(each => each.text));
  const edited = words.flatMap((each, at): EditedWord[] => {
    const draft = (drafts[at] ?? '').trim();
    return draft === '' || draft === each.text ? [] : [{ media: each.media, word: each.word, text: draft }];
  });
  return <Sheet title={labels['Edit Words']} onClose={onClose} foot={<>
    <button type="button" className="btn" data-first onClick={onClose}>{text.cancel}</button>
    <button type="button" className="btn btn-main" disabled={edited.length === 0} onClick={() => { onApply(edited); onClose(); }}
      data-test="transcript-edit-apply">{labels.Edit}</button>
  </>}>
    <p className="caption transcript-hint">{hints['Each word is changed on its own, as it is shown.']}</p>
    {words.length > MOST_EDITED && <div>
      <button type="button" disabled={offset === 0} onClick={() => setOffset(offset - MOST_EDITED)}>←</button>
      {offset + 1}–{Math.min(offset + MOST_EDITED, words.length)} / {words.length}
      <button type="button" disabled={offset + MOST_EDITED >= words.length} onClick={() => setOffset(offset + MOST_EDITED)}>→</button>
    </div>}
    <div className="transcript-edit-words"  data-test="transcript-edit-words">
      {words.slice(offset, offset + MOST_EDITED).map((each, index) => { const at = offset + index; return <input key={`${each.media}/${each.word}`} className="field" aria-label={`${labels.Word} ${at + 1}`} value={drafts[at] ?? ''}
        maxLength={LONGEST_WORD} spellCheck={false} data-test="transcript-edit-word"
        onChange={(event) => { const value = event.target.value; setDrafts(old => old.map((draft, place) => (place === at ? value : draft))); }} />; })}
    </div>
  </Sheet>;
}

/** A new speaker of Assign To (p. 855): its name, which may be left empty for it to be shown by its place. */
export function NewSpeakerDialog({ text, onApply, onClose }: { text: TranscriptWords; onApply: (name: string) => void; onClose: () => void }) {
  const { labels } = text;
  const id = useId();
  const [name, setName] = useState('');
  const apply = () => { onApply(name.trim()); onClose(); };
  return <Sheet title={labels['New Speaker']} onClose={onClose} foot={<>
    <button type="button" className="btn" onClick={onClose}>{text.cancel}</button>
    <button type="button" className="btn btn-main" onClick={apply} data-test="transcript-speaker-add">{labels['Assign To']}</button>
  </>}>
    <div className="transcript-dialog">
      <label className="setting-name" htmlFor={id}>{labels['Speaker name']}</label>
      <input id={id} className="field" value={name} maxLength={LONGEST_SPEAKER} data-first spellCheck={false} data-test="transcript-speaker-name"
        onChange={event => setName(event.target.value)}
        onKeyDown={(event) => { if (!event.nativeEvent.isComposing && event.key === 'Enter') { event.preventDefault(); apply(); } }} />
    </div>
  </Sheet>;
}

/**
 * Create Subclip (p. 858): the name of the subclip of the words chosen, as Resolve's Create Subclip window asks it; Create makes it.
 * A subclip is media of the same file marked at the words (spec §13.1), as Clavilux has no subclips of their own.
 */
export function SubclipDialog({ initial, text, onCreate, onClose }: {
  initial: string; text: TranscriptWords; onCreate: (name: string) => void; onClose: () => void;
}) {
  const { labels, hints } = text;
  const id = useId();
  const [name, setName] = useState(initial);
  const named = name.trim();
  const create = () => { if (named === '') return; onCreate(named); onClose(); };
  return <Sheet title={labels['Create Subclip']} onClose={onClose} foot={<>
    <button type="button" className="btn" onClick={onClose}>{text.cancel}</button>
    <button type="button" className="btn btn-main" disabled={named === ''} onClick={create} data-test="transcript-subclip-create">{labels.Create}</button>
  </>}>
    <div className="transcript-dialog" data-test="transcript-subclip-dialog">
      <label className="setting-name" htmlFor={id}>{labels.Name}</label>
      <input id={id} className="field" value={name} maxLength={LONGEST_NAME} data-first spellCheck={false} data-test="transcript-subclip-name"
        onChange={event => setName(event.target.value)}
        onKeyDown={(event) => { if (!event.nativeEvent.isComposing && event.key === 'Enter') { event.preventDefault(); create(); } }} />
      <p className="caption transcript-hint">{hints['The subclip references the same media file, marked In and Out at the words chosen.']}</p>
    </div>
  </Sheet>;
}

/**
 * Export Subtitles (p. 862): Max Characters per Line, Lines and Gap Between Subtitles, from the project's Subtitles and Transcription
 * settings; Export breaks the words into subtitles by them and saves the file. (Resolve's Caption Preset is not made: spec §1.)
 */
export function ExportSubtitlesDialog({ initial, text, onExport, onClose }: {
  initial: SubtitleBreaks; text: TranscriptWords; onExport: (breaks: SubtitleBreaks) => void; onClose: () => void;
}) {
  const { labels, hints } = text;
  const id = useId();
  const [breaks, setBreaks] = useState<SubtitleBreaks>(initial);
  const [draft, setDraft] = useState<Partial<Record<keyof SubtitleBreaks, string>>>({});
  const number = (name: 'max_line' | 'gap_frames') => ({
    value: draft[name] ?? String(breaks[name]),
    onChange: (event: React.ChangeEvent<HTMLInputElement>) => setDraft({ ...draft, [name]: event.target.value }),
    onBlur: () => {
      if (draft[name]?.trim()) set(name, draft[name]!);
      setDraft({});
    },
  });
  const set = (name: keyof SubtitleBreaks, value: string) => setBreaks(old => ({ ...old, [name]: boundedBreak(name, Number(value)) }));
  return <Sheet title={labels['Export Subtitles']} onClose={onClose} foot={<>
    <button type="button" className="btn" data-first onClick={onClose}>{text.cancel}</button>
    <button type="button" className="btn btn-main" onClick={() => { onExport(breaks); onClose(); }} data-test="transcript-export-run">{labels.Export}</button>
  </>}>
    <div className="transcript-dialog" data-test="transcript-export-subtitles">
      <label className="setting-name" htmlFor={`${id}-line`}>{labels['Max Characters per Line']}</label>
      <input id={`${id}-line`} className="field" type="number" min={1} max={200} step={1} {...number('max_line')} data-test="transcript-max-line" />
      <label className="setting-name" htmlFor={`${id}-lines`}>{labels.Lines}</label>
      <select id={`${id}-lines`} className="field" value={breaks.lines} onChange={event => set('lines', event.target.value)} data-test="transcript-lines">
        <option value={1}>1</option>
        <option value={2}>2</option>
      </select>
      <label className="setting-name" htmlFor={`${id}-gap`}>{labels['Gap Between Subtitles']}</label>
      <span className="transcript-unit">
        <input id={`${id}-gap`} className="field" type="number" min={0} max={100} step={1} {...number('gap_frames')} data-test="transcript-gap" />
        <span className="caption">{labels.Frames}</span>
      </span>
      <p className="caption transcript-hint">{hints['The subtitles are made of the words that are not deleted.']}</p>
    </div>
  </Sheet>;
}

/** Reset Speaker Data (p. 855): every speaker of the project taken away, from every transcript, once it is confirmed. */
export function ResetSpeakersDialog({ text, onReset, onClose }: { text: TranscriptWords; onReset: () => void; onClose: () => void }) {
  const { labels, hints } = text;
  return <Sheet title={labels['Reset Speaker Data']} onClose={onClose} foot={<>
    <button type="button" className="btn" data-first onClick={onClose}>{text.cancel}</button>
    <button type="button" className="btn btn-main" onClick={() => { onReset(); onClose(); }} data-test="transcript-reset-run">{labels.Reset}</button>
  </>}>
    <p data-test="transcript-reset-said">{hints['This removes all speaker names, detected voices and speaker assignments from the project. Transcript words stay. Undo restores the speaker data.']}</p>
  </Sheet>;
}
