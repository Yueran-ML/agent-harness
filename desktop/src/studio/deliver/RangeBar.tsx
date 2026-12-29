import { useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { useWords } from '../../app/locale';
import type { Timeline } from '../engine';
import { clockOf, durationCode, enteredFrame, nominalFps, outFrame, timecode } from '../timecode';
import { useDeliverText } from './fields';

/** The part of a timeline that is rendered: from its frame `in` to the frame before `out` (half open, as the engine takes a range). */
export interface RenderRange { in: number; out: number }

/** A range held within a timeline of `frames` frames, of one frame at the least; the whole of it where there is none. */
export function heldRange(range: RenderRange | null, frames: number): RenderRange {
  if (range === null || frames <= 0) return { in: 0, out: Math.max(0, frames) };
  const from = Math.max(0, Math.min(frames - 1, Math.round(range.in)));
  return { in: from, out: Math.max(from + 1, Math.min(frames, Math.round(range.out))) };
}
/** A range with its In point at a frame: before its Out point, which moves after it where the In point passes it. */
export function withIn(range: RenderRange, frame: number, frames: number): RenderRange {
  const from = Math.max(0, Math.min(Math.max(0, frames - 1), Math.round(frame)));
  return { in: from, out: range.out > from ? range.out : Math.min(frames, from + 1) };
}
/** A range with its Out point on a frame, which is the last frame of it: after its In point, which moves before it where the Out point passes it. */
export function withOut(range: RenderRange, frame: number, frames: number): RenderRange {
  const last = Math.max(0, Math.min(Math.max(0, frames - 1), Math.round(frame)));
  return { in: Math.min(range.in, last), out: last + 1 };
}

/** A timecode of the range, typed: taken at Enter or when the field is left, as one typed into Go To Timecode, and put back where it is none. */
export function CodeField({ label, value, onCommit, disabled, test }: { label: string; value: string; onCommit: (text: string) => boolean; disabled: boolean; test: string }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [wrong, setWrong] = useState(false);
  const send = () => {
    if (draft === null) return;
    const taken = draft === value || onCommit(draft);
    setWrong(!taken);
    if (taken) setDraft(null);
  };
  return <label className="deliver-code">
    <span className="deliver-label">{label}</span>
    <input className="field mono" value={draft ?? value} disabled={disabled} aria-invalid={wrong || undefined} autoComplete="off" spellCheck={false}
      onChange={(event) => { setDraft(event.target.value); setWrong(false); }} onBlur={() => { send(); setDraft(null); setWrong(false); }}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === 'Enter') { event.preventDefault(); send(); }
        else if (event.key === 'Escape' && draft !== null) { event.preventDefault(); event.stopPropagation(); setDraft(null); setWrong(false); }
      }} data-test={test} />
  </label>;
}

/**
 * The render range of the Deliver page (DaVinci Resolve's Render menu above its timeline, Reference Manual 20, pp. 4059–4060):
 * the entire timeline, or the part from an In to an Out point. The points are typed as timecode of the timeline (from the
 * timecode that it starts at, dropping frames where it does), set at the playhead (I and O), and dragged along a strip that is
 * the whole timeline, on which the playhead is shown and moved by a press. The Out point is the last frame rendered.
 */
export function RangeBar({ timeline, frames, frame, whole, range, onWhole, onRange, onSeek }: {
  timeline: Timeline; frames: number; frame: number;
  /** Whether the entire timeline is rendered, whatever the range is. */
  whole: boolean; range: RenderRange;
  onWhole: (whole: boolean) => void; onRange: (range: RenderRange) => void; onSeek: (frame: number, scrubbing: boolean) => void;
}) {
  const t = useDeliverText();
  const words = useWords().label.studio.render;
  const clock = clockOf(timeline);
  const strip = useRef<HTMLDivElement>(null);
  const dragging = useRef<{ edge: 'in' | 'out'; x: number; range: RenderRange; whole: boolean; moved: boolean; pointer: number } | null>(null);
  const cancelDrag = () => {
    const was = dragging.current;
    dragging.current = null;
    if (was?.moved) { onRange(was.range); onWhole(was.whole); }
  };
  const empty = frames <= 0;
  const share = (at: number) => `${frames > 0 ? Math.max(0, Math.min(1, at / frames)) * 100 : 0}%`;
  const under = (event: { clientX: number }) => {
    const box = strip.current?.getBoundingClientRect();
    return box && box.width > 0 ? Math.max(0, Math.min(frames, Math.round(((event.clientX - box.left) / box.width) * frames))) : 0;
  };
  const move = (edge: 'in' | 'out', to: number) => {
    onWhole(false);
    onRange(edge === 'in' ? withIn(range, to, frames) : withOut(range, to - 1, frames));
  };
  const thumb = (edge: 'in' | 'out') => {
    // The Out thumb stands after the last frame rendered, where the range ends; its value is that last frame.
    const at = edge === 'in' ? range.in : range.out;
    const value = edge === 'in' ? range.in : outFrame(range.out);
    return <div className="deliver-range-thumb" data-edge={edge} role="slider" tabIndex={empty ? -1 : 0} aria-label={edge === 'in' ? t('In point') : t('Out point')}
      aria-valuemin={0} aria-valuemax={Math.max(0, frames - 1)} aria-valuenow={value} aria-valuetext={timecode(value, clock)} aria-disabled={empty || undefined}
      style={{ left: share(at) }}
      onPointerDown={(event: PointerEvent<HTMLDivElement>) => {
        if (event.button !== 0 || empty) return;
        event.preventDefault(); event.stopPropagation();
        dragging.current = { edge, x: event.clientX, range, whole, moved: false, pointer: event.pointerId };
        event.currentTarget.setPointerCapture?.(event.pointerId);
        event.currentTarget.focus();
      }}
      onPointerMove={event => {
        const held = dragging.current;
        if (!held || held.edge !== edge || held.pointer !== event.pointerId) return;
        const width = strip.current?.getBoundingClientRect().width;
        const by = event.clientX - held.x;
        if (!width || (!held.moved && Math.abs(by) < 3)) return;
        held.moved = true;
        const next = held.range[edge] + Math.round(by * frames / width);
        onWhole(false);
        onRange(edge === 'in' ? withIn(held.range, next, frames) : withOut(held.range, next - 1, frames));
      }}
      onPointerUp={(event) => { dragging.current = null; if (event.currentTarget.hasPointerCapture?.(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId); }}
      onPointerCancel={cancelDrag} onLostPointerCapture={cancelDrag} onBlur={cancelDrag}
      onKeyDown={(event: KeyboardEvent) => {
        if (empty) return;
        if (event.key === 'Escape' && dragging.current) { event.preventDefault(); event.stopPropagation(); cancelDrag(); return; }
        const by = event.shiftKey ? nominalFps(timeline.rate) : 1;
        const to = event.key === 'ArrowLeft' ? at - by : event.key === 'ArrowRight' ? at + by : event.key === 'Home' ? 0 : event.key === 'End' ? frames : null;
        if (to === null) return;
        event.preventDefault(); event.stopPropagation();
        move(edge, edge === 'out' ? Math.max(1, to) : to);
      }} data-test={`deliver-range-${edge}`} />;
  };
  return <div className="deliver-range" role="group" aria-label={t('Render range')} data-test="deliver-range">
    <div className="deliver-range-row">
      <label className="deliver-tick"><input type="radio" name="deliver-range" checked={whole} onChange={() => onWhole(true)} data-test="deliver-range-whole" /><span>{words.whole}</span></label>
      <label className="deliver-tick"><input type="radio" name="deliver-range" checked={!whole} disabled={empty} onChange={() => onWhole(false)} data-test="deliver-range-marked" /><span>{words.marked}</span></label>
      <CodeField label={t('In point')} value={empty ? '' : timecode(range.in, clock)} disabled={empty} test="deliver-in"
        onCommit={(text) => { const to = enteredFrame(text, range.in, clock); if (to === null) return false; move('in', to); return true; }} />
      <CodeField label={t('Out point')} value={empty ? '' : timecode(outFrame(range.out), clock)} disabled={empty} test="deliver-out"
        onCommit={(text) => { const to = enteredFrame(text, outFrame(range.out), clock); if (to === null) return false; move('out', to + 1); return true; }} />
      <span className="caption mono" data-test="deliver-range-duration">{t('Duration')} {durationCode(whole ? frames : range.out - range.in, clock)}</span>
      <button type="button" className="btn btn-quiet" disabled={empty} title="I" onClick={() => move('in', frame)} data-test="deliver-mark-in">{t('Mark In')}</button>
      <button type="button" className="btn btn-quiet" disabled={empty} title="O" onClick={() => move('out', frame + 1)} data-test="deliver-mark-out">{t('Mark Out')}</button>
    </div>
    <div ref={strip} className="deliver-range-strip" data-whole={whole || undefined}
      onPointerDown={(event) => { if (event.button === 0 && !empty) onSeek(Math.min(Math.max(0, frames - 1), under(event)), false); }}>
      <span className="deliver-range-span" style={{ left: share(whole ? 0 : range.in), width: share(whole ? frames : range.out - range.in) }} aria-hidden="true" />
      <span className="deliver-range-playhead" style={{ left: share(frame) }} aria-hidden="true" />
      {thumb('in')}
      {thumb('out')}
    </div>
  </div>;
}
