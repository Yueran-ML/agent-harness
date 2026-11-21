import { memo, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from 'react';
import { itemNear, type Item } from './clipIndex';
import { COARSE, paintLane } from './coarse';
import { spanStyle } from './geometry';
import { laneColors, useThemeVersion } from './laneColors';

/** A mark on a coarse lane: a transition at its cut (`chosen` where it is the one chosen), or a marker of a clip in its colour. */
export interface LaneTick { at: number; where: 'middle' | 'top'; color?: string; chosen?: boolean }

/** The widest that the canvas of a lane is made, in its own pixels: wider, and it is drawn at fewer pixels than the screen has. */
const WIDEST = 8192;

/**
 * What a lane shows of its clips, or its subtitles, where they are drawn coarsely (see
 * `coarse.ts`): one canvas for the window of frames that is drawn, in place of an element for
 * each. Nothing of it is pressed as an element: the timeline finds what is under a press from
 * where the press is (`useEditing`), and the lane, which stays a list with a name, says in that
 * name how many things it has.
 *
 * What the pointer is over is outlined by an element laid over the canvas, and named in the tip
 * of the canvas, so that the canvas is not painted again as the pointer moves. The thing that the
 * keyboard chose last (`active`) is in the list as an option that is not seen, for what reads
 * the page aloud.
 *
 * It does not know what a clip shows: `kind` names the colours of each thing (`--clip-<kind>` in
 * the style sheet, else those of `otherwise`) and `title` what it is called.
 */
export const CoarseLane = memo(function CoarseLane({ items, from, to, scale, height, kind, otherwise, selected, dimmed, ticks, title, active }: {
  items: readonly Item[]; from: number; to: number; scale: number; height: number;
  kind: (item: Item) => string; otherwise: string;
  selected: ReadonlySet<string>;
  dimmed?: (item: Item) => boolean;
  ticks: readonly LaneTick[];
  title: (item: Item) => string;
  active: string | null;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const theme = useThemeVersion();
  const [pointed, setPointed] = useState<{ id: string; at: number } | null>(null);
  const wide = Math.max(1, Math.round((to - from) * scale));
  // Painted before the page is shown again, so that a lane that goes from one drawing to the other is never seen empty.
  useLayoutEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const ratio = Math.min(window.devicePixelRatio || 1, WIDEST / wide);
    const width = Math.max(1, Math.round(wide * ratio));
    const high = Math.max(1, Math.round(height * ratio));
    if (element.width !== width) element.width = width;
    if (element.height !== high) element.height = high;
    let brush: CanvasRenderingContext2D | null = null;
    try { brush = element.getContext('2d'); } catch { /* A canvas that cannot draw. */ }
    if (!brush) return;
    const colors = laneColors(element);
    paintLane(brush, {
      items, from, perFrame: scale * ratio, width, height: high, ratio,
      tone: item => colors.tone(kind(item), otherwise), chosen: item => selected.has(item.id), dimmed, chosenColor: colors.chosen,
      ticks: ticks.map(tick => ({ at: tick.at, where: tick.where, color: tick.color ?? (tick.chosen ? colors.accent : colors.mark) })),
    });
  }, [items, from, wide, scale, height, kind, otherwise, selected, dimmed, ticks, theme]);
  const over = pointed !== null && items[pointed.at]?.id === pointed.id ? items[pointed.at] : null;
  const chosen = useMemo(() => (active === null ? null : items.find(item => item.id === active) ?? null), [items, active]);
  return <>
    <canvas ref={canvas} className="timeline-coarse" aria-hidden="true" title={over ? title(over) : undefined}
      style={{ left: from * scale, width: wide, height } as CSSProperties}
      onPointerMove={event => {
        const at = itemNear(items, from + (event.clientX - event.currentTarget.getBoundingClientRect().left) / scale, COARSE.hitPx / scale);
        setPointed(old => (at < 0 ? null : old !== null && old.at === at && old.id === items[at].id ? old : { id: items[at].id, at }));
      }}
      onPointerLeave={() => setPointed(null)} />
    {over && <span className="timeline-coarse-over" data-coarse-over={over.id} aria-hidden="true" style={spanStyle(over.start, over.length)} />}
    {chosen && <span className="sr-only" role="option" aria-selected={selected.has(chosen.id)} data-coarse-active={chosen.id}>{title(chosen)}</span>}
  </>;
});
