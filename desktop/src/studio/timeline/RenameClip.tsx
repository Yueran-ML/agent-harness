import { useId, useState, type FormEvent } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import { useMarkerText } from './markerWords';

/** The most characters of a name of a clip's own (PROTOCOL.md, "The name of a clip"). */
export const LONGEST_CLIP_NAME = 100;

/**
 * The name that a text asks a clip to have: the text without the room around it, or null, no name
 * of its own, for nothing written and for the name that it is shown by without one.
 */
export function ownName(text: string, fallback: string): string | null {
  const written = text.trim();
  return written === '' || written === fallback ? null : written;
}

/**
 * The dialog that names a clip (Rename Clip of its right-click menu): a name of its own, in its
 * timeline only, which its media and the other clips of that media do not take (Reference Manual
 * 20, p. 879). Left empty, or put back by "Use the name of the media", the clip is shown by the
 * name of its media again.
 */
export function RenameClip({ name, fallback, onDone, onClose }: {
  /** The name of the clip's own, or null where it has none. */
  name: string | null;
  /** What it is shown by without one: the name of its media, or what it is. */
  fallback: string;
  onDone: (name: string | null) => void | Promise<boolean>; onClose: () => void;
}) {
  const words = useWords();
  const t = useMarkerText();
  const id = useId();
  const [text, setText] = useState(name ?? fallback);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const done = async (to: string | null) => {
    if (busy) return;
    setBusy(true);
    if (to === name || await onDone(to) !== false) onClose();
    else { setBusy(false); setFailed(true); }
  };
  const submit = (event?: FormEvent) => { event?.preventDefault(); done(ownName(text, fallback)); };
  return <Sheet title={t('Rename Clip')} onClose={onClose} foot={<>
    <button type="button" className="btn btn-quiet marker-dialog-remove" disabled={name === null} onClick={() => done(null)} data-test="clip-name-clear">{t('Use the name of the media')}</button>
    <button type="button" className="btn" onClick={onClose}>{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={busy} onClick={() => submit()} data-test="clip-name-done">{t('Done')}</button>
  </>}>
    <form className="marker-dialog" onSubmit={submit} data-test="rename-clip">
      <label className="setting-name" htmlFor={`${id}-name`}>{t('Clip name')}</label>
      <input id={`${id}-name`} className="field" value={text} placeholder={fallback} maxLength={LONGEST_CLIP_NAME} autoComplete="off" spellCheck={false} data-first
        onChange={event => setText(event.target.value)} onFocus={event => event.target.select()} data-test="clip-name" />
      <button type="submit" hidden />
      {failed && <p role="alert">{words.hint.studio.edit.failed}</p>}
    </form>
  </Sheet>;
}
