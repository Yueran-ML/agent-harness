import { memo, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from 'react';
import { contextClick } from '../clicks';
import type { Timeline } from '../engine';
import { timecode, type Clock } from '../timecode';
import { HEADER_WIDTH } from './geometry';
import { clipOf, colorName, MARKER_HEX, type ShownMarker } from './markers';
import { useMarkerText } from './markerWords';
import { snap } from './snap';

/** A marker being dragged: by its pin to another frame, or by its end (or its pin with Alt) to another length. */
interface Drag {
  key: string; part: 'move' | 'length'; x: number; pointer: number; from: number; span: number;
  /** The first frame that it may be shown from, and the frame after the last that it may cover. */
  low: number; high: number;
  /** The frames that it snaps to, worked out once for the drag; null where snapping is off. */
  candidates: number[] | null;
  moved: boolean;
}

/** How far the pointer goes before a press is a drag, in pixels. */
const SLOP_PX = 3;

/**
 * The markers of a timeline as they are drawn (Reference Manual 20, pp. 866–871): those of the
 * timeline in the ruler (`where: 'ruler'`), and those of its clips on their clips, at the top of
 * the track of each (`where: 'clips'`, with `rows`). One that lasts has a bar as long as it lasts.
 *
 * A press chooses a marker, a double click or Enter opens its dialog, Delete takes it away. A
 * drag moves it, snapping as a clip does where snapping is on, a marker of a clip within what
 * its clip shows; a drag of the end of its bar, or of its pin with Alt, makes it last longer or
 * shorter. Nothing is sent until the pointer is let go.
 */
export const MarkerMarks = memo(function MarkerMarks({ where, markers, timeline, clock, scale, from, to, rows, chosen, disabled, snapping, candidates, onChoose, onOpen, onMove, onRemove, coarse }: {
  where: 'ruler' | 'clips'; markers: readonly ShownMarker[]; timeline: Timeline; clock: Clock; scale: number;
  /** The frames of the timeline that are drawn. */
  from: number; to: number;
  /** Where each track lies, for the markers of clips. */
  rows?: ReadonlyMap<string, { top: number; height: number }>;
  /** The tracks whose lanes are drawn coarsely: the markers of their clips are ticks of the lane (`CoarseLane`), not pins here. */
  coarse?: ReadonlySet<string>;
  chosen: string | null;
  /** Whether the markers are drawn and no more: nothing of them is pressed. */
  disabled: boolean;
  snapping: boolean;
  /** The frames that a marker dragged snaps to, but for itself; asked for once at the start of a drag. */
  candidates: (except: string) => number[];
  onChoose: (key: string) => void; onOpen: (key: string) => void;
  onMove: (key: string, from: number, span: number) => void; onRemove: (keys: readonly string[]) => void;
}) {
  const t = useMarkerText();
  const drag = useRef<Drag | null>(null);
  // Where the marker dragged would be, until it is let go.
  const [preview, setPreview] = useState<{ key: string; from: number; span: number } | null>(null);
  useEffect(() => {
    const cancel = (event: globalThis.KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      if (event.key !== 'Escape' || !drag.current) return;
      drag.current = null;
      setPreview(null);
      event.preventDefault();
      event.stopPropagation();
    };
    window.addEventListener('keydown', cancel, true);
    return () => window.removeEventListener('keydown', cancel, true);
  }, []);
  const down = (event: PointerEvent<HTMLElement>, shown: ShownMarker, part: 'move' | 'length') => {
    // On a Mac the left button pressed with Control is the right one, which opens the menu of the marker: it does not drag it.
    if (event.button !== 0 || contextClick(event) || disabled) return;
    // A press on a marker is the marker's: the timeline neither moves its playhead nor chooses a clip.
    // It begins a drag anew: one whose pointer was lost on the way is given up.
    event.stopPropagation();
    const clip = shown.clip === null ? null : clipOf(timeline, shown.clip)?.clip ?? null;
    drag.current = {
      key: shown.key, part: event.altKey ? 'length' : part, x: event.clientX, pointer: event.pointerId, from: shown.from, span: shown.span,
      low: clip ? clip.start : 0, high: clip ? clip.start + clip.length : Number.MAX_SAFE_INTEGER,
      candidates: snapping ? candidates(shown.key) : null, moved: false,
    };
    event.currentTarget.setPointerCapture?.(event.pointerId);
  };
  const moveTo = (event: PointerEvent<HTMLElement>) => {
    const dragged = drag.current;
    if (!dragged || dragged.pointer !== event.pointerId) return;
    event.stopPropagation();
    if (!dragged.moved && Math.abs(event.clientX - dragged.x) < SLOP_PX) return;
    dragged.moved = true;
    const raw = Math.round((event.clientX - dragged.x) / scale);
    if (dragged.part === 'move') {
      const anchors = dragged.span > 0 ? [dragged.from, dragged.from + dragged.span] : [dragged.from];
      const by = dragged.candidates ? snap(raw, anchors, dragged.candidates, scale).delta : raw;
      // It stays where it may be shown; one of a clip that would end after its clip ends with it.
      const at = Math.max(dragged.low, Math.min(dragged.high - 1, dragged.from + by));
      setPreview({ key: dragged.key, from: at, span: Math.min(dragged.span, dragged.high - at) });
    } else {
      const ends = dragged.from + dragged.span;
      const by = dragged.candidates ? snap(raw, [ends], dragged.candidates, scale).delta : raw;
      setPreview({ key: dragged.key, from: dragged.from, span: Math.max(0, Math.min(dragged.high, ends + by) - dragged.from) });
    }
  };
  const end = (event: PointerEvent<HTMLElement>, cancelled = false) => {
    const dragged = drag.current;
    if (!dragged || dragged.pointer !== event.pointerId) return;
    event.stopPropagation();
    drag.current = null;
    if (event.currentTarget.hasPointerCapture?.(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    const put = preview;
    setPreview(null);
    if (cancelled) return;
    if (!dragged.moved) { onChoose(dragged.key); return; }
    if (put && put.key === dragged.key && (put.from !== dragged.from || put.span !== dragged.span)) onMove(dragged.key, put.from, put.span);
  };
  const key = (event: KeyboardEvent, shown: ShownMarker) => {
    if (disabled || event.nativeEvent.isComposing || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); event.stopPropagation(); onChoose(shown.key); onOpen(shown.key); }
    else if (event.key === 'Delete' || event.key === 'Backspace') { event.preventDefault(); event.stopPropagation(); onRemove([shown.key]); }
  };
  return <>{markers.map(each => {
    if ((where === 'ruler') !== (each.clip === null)) return null;
    const row = each.track === null ? undefined : rows?.get(each.track);
    if (where === 'clips' && !row) return null;
    if (where === 'clips' && each.track !== null && coarse?.has(each.track)) return null;
    const drawn = preview?.key === each.key ? preview : each;
    if (drawn.from + drawn.span < from || drawn.from > to) return null;
    const color = t(colorName(each.marker.color));
    const label = [t(each.clip === null ? 'Timeline marker' : 'Clip marker'), color, each.marker.name, timecode(drawn.from, clock)].filter(part => part !== '').join(', ');
    const title = [each.marker.name, each.marker.note].filter(part => part !== '').join('\n') || label;
    return <div key={each.key} className="timeline-marker" data-marker={each.key} data-owner={each.clip === null ? 'timeline' : 'clip'} data-color={each.marker.color}
      data-frame={drawn.from} data-span={drawn.span} data-chosen={each.key === chosen || undefined} data-dragged={preview?.key === each.key || undefined}
      style={{ left: HEADER_WIDTH + drawn.from * scale, top: row ? row.top + 4 : undefined, '--marker': MARKER_HEX[each.marker.color] } as CSSProperties}>
      {drawn.span > 0 && <span className="timeline-marker-span" style={{ width: drawn.span * scale }} aria-hidden="true" />}
      <button type="button" className="timeline-marker-pin" aria-label={label} title={title} aria-pressed={each.key === chosen} disabled={disabled}
        onPointerDown={event => down(event, each, 'move')} onPointerMove={moveTo} onPointerUp={end} onPointerCancel={event => end(event, true)}
        onLostPointerCapture={event => end(event, true)}
        onDoubleClick={event => { event.stopPropagation(); if (!disabled) onOpen(each.key); }} onKeyDown={event => key(event, each)} />
      {/* The end stays while it is dragged, down to no length, so that the drag is not lost with it. */}
      {(drawn.span > 0 || preview?.key === each.key) && !disabled && <span className="timeline-marker-end" style={{ left: drawn.span * scale }} title={t('Change marker duration')} aria-hidden="true"
        onPointerDown={event => down(event, each, 'length')} onPointerMove={moveTo} onPointerUp={end} onPointerCancel={event => end(event, true)}
        onLostPointerCapture={event => end(event, true)} />}
    </div>;
  })}</>;
});
