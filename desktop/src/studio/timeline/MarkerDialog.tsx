import { useId, useState, type CSSProperties, type FormEvent, type KeyboardEvent } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import { LONGEST_MARKER_NAME, LONGEST_MARKER_NOTE, MARKER_COLORS, type MarkerColor } from '../engine';
import { durationCode, enteredDuration, enteredFrame, timecode, type Clock } from '../timecode';
import { colorName, MARKER_HEX, type ShownMarker } from './markers';
import { useMarkerText } from './markerWords';
import type { MarkerChange } from './useMarkers';

/**
 * The colours of a marker to choose from, one of them chosen: the arrows go from one to the
 * next and choose it, as among the buttons of a choice of one.
 */
export function MarkerColors({ value, label, onChange }: { value: MarkerColor | null; label: string; onChange: (color: MarkerColor) => void }) {
  const t = useMarkerText();
  const key = (event: KeyboardEvent<HTMLDivElement>) => {
    const by = event.key === 'ArrowRight' || event.key === 'ArrowDown' ? 1 : event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 0;
    if (by === 0) return;
    event.preventDefault(); event.stopPropagation();
    const at = value === null ? (by > 0 ? -1 : 0) : MARKER_COLORS.indexOf(value);
    const next = MARKER_COLORS[(at + by + MARKER_COLORS.length) % MARKER_COLORS.length];
    onChange(next);
    event.currentTarget.querySelector<HTMLElement>(`[data-color="${next}"]`)?.focus();
  };
  return <div className="marker-colors" role="radiogroup" aria-label={label} onKeyDown={key}>
    {MARKER_COLORS.map((each, index) => <button key={each} type="button" role="radio" className="marker-swatch" data-color={each}
      aria-checked={each === value} aria-label={t(colorName(each))} title={t(colorName(each))}
      tabIndex={each === value || (value === null && index === 0) ? 0 : -1}
      style={{ '--marker': MARKER_HEX[each] } as CSSProperties} onClick={() => onChange(each)} />)}
  </div>;
}

/**
 * The dialog of a marker, as DaVinci Resolve's (Reference Manual 20, p. 869): where it is, how
 * long it lasts, its name, its notes and its colour, with Remove Marker. The time is that of
 * the timeline, from the timecode that the timeline starts at, and is typed as one is typed
 * into Go To Timecode; the duration counts from nothing. Done sends what was changed as one
 * edit; what cannot be done is said here, and the dialog stays.
 */
export function MarkerDialog({ shown, clock, clip, onDone, onRemove, onClose }: {
  shown: ShownMarker; clock: Clock;
  /** The name of the clip that the marker is of; null for a marker of the timeline. */
  clip: string | null;
  /** Make the change; what is given back says why it could not be made. */
  onDone: (change: MarkerChange) => string | null | Promise<string | null | false>;
  onRemove: () => void | Promise<boolean>; onClose: () => void;
}) {
  const words = useWords();
  const t = useMarkerText();
  const id = useId();
  const was = { time: timecode(shown.from, clock), duration: durationCode(shown.span, clock) };
  const [time, setTime] = useState(was.time);
  const [duration, setDuration] = useState(was.duration);
  const [name, setName] = useState(shown.marker.name);
  const [note, setNote] = useState(shown.marker.note);
  const [color, setColor] = useState<MarkerColor>(shown.marker.color);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    // What was not written anew is left as it is, to the tick: a marker of a clip is at a place of its source.
    const from = time.trim() === was.time ? undefined : enteredFrame(time, shown.from, clock);
    const span = duration.trim() === was.duration ? undefined : enteredDuration(duration, clock);
    if (from === null || span === null) { setProblem(t('This is not a timecode of this timeline')); return; }
    if (busy) return;
    setBusy(true);
    const failed = await onDone({ name: name.trim(), note, color, ...(from === undefined ? {} : { from }), ...(span === undefined ? {} : { span }) });
    setBusy(false);
    if (failed !== null) setProblem(failed || words.hint.studio.edit.failed);
    else onClose();
  };
  return <Sheet title={t('Modify Marker')} onClose={onClose} foot={<>
    <button type="button" className="btn btn-quiet marker-dialog-remove" disabled={busy} onClick={async () => { setBusy(true); if (await onRemove() !== false) onClose(); else setProblem(words.hint.studio.edit.failed); setBusy(false); }} data-test="marker-remove">{t('Remove Marker')}</button>
    <button type="button" className="btn" onClick={onClose}>{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={busy} onClick={() => void submit()} data-test="marker-done">{t('Done')}</button>
  </>}>
    <form className="marker-dialog" onSubmit={submit} data-test="marker-dialog" data-marker={shown.key}>
      <p className="caption marker-dialog-owner">{clip === null ? t('Timeline marker') : `${t('Clip marker')} · ${clip}`}</p>
      <label className="setting-name" htmlFor={`${id}-time`}>{t('Marker time')}</label>
      <input id={`${id}-time`} className="field mono" value={time} autoComplete="off" spellCheck={false}
        onChange={event => { setTime(event.target.value); setProblem(null); }} data-test="marker-time" />
      <label className="setting-name" htmlFor={`${id}-duration`}>{t('Marker duration')}</label>
      <input id={`${id}-duration`} className="field mono" value={duration} autoComplete="off" spellCheck={false}
        onChange={event => { setDuration(event.target.value); setProblem(null); }} data-test="marker-duration" />
      <label className="setting-name" htmlFor={`${id}-name`}>{t('Marker name')}</label>
      <input id={`${id}-name`} className="field" value={name} maxLength={LONGEST_MARKER_NAME} autoComplete="off" spellCheck={false} data-first
        onChange={event => setName(event.target.value)} data-test="marker-name" />
      <label className="setting-name" htmlFor={`${id}-note`}>{t('Notes')}</label>
      <textarea id={`${id}-note`} className="field" value={note} maxLength={LONGEST_MARKER_NOTE} rows={3} spellCheck={false}
        onChange={event => setNote(event.target.value)} data-test="marker-note" />
      <span className="setting-name">{t('Marker color')}</span>
      <MarkerColors value={color} label={t('Marker color')} onChange={setColor} />
      {problem && <p className="marker-dialog-problem" role="alert">{problem}</p>}
      {/* Enter in a line of the form is Done. */}
      <button type="submit" hidden />
    </form>
  </Sheet>;
}
