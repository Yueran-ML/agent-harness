import { useMemo, useRef, type KeyboardEvent, type PointerEvent } from 'react';
import {
  columnsOf, columnsPath, cutsPath, foundAt, frameAtShare, GRAPH_HEIGHT, GRAPH_WIDTH, roundThreshold, valueAt, xOfFrame, type Probabilities, type Run,
} from './model';
import type { SceneWords } from './words';
import { contextClick } from '../clicks';
import { wheelSteps } from '../wheel';

/** The In and Out of the window (its own, for Prune), each a frame of the media, or none. */
export interface SceneMarks { in: number | null; out: number | null }

/** How far a key moves the threshold: a hundredth by the arrows, a tenth by Page Up and Page Down. */
const STEP = 0.01;
const PAGE = 0.1;

/** A share of the graph's box as a length of its style. */
const percent = (share: number) => `${Math.min(100, Math.max(0, share * 100))}%`;

/** Take the pointer for an element while it is held, where the browser can. */
function capture(event: PointerEvent<HTMLElement>): void {
  try {
    event.currentTarget.setPointerCapture(event.pointerId);
  } catch {
    // A pointer that cannot be taken is followed while it stays over the graph.
  }
}

/** The runs held within a window of frames, as the left and the width of each in the units of the graph's box. */
function heldBoxes(held: readonly Run[], start: number, span: number): [x: number, width: number][] {
  const end = start + span;
  return held.flatMap(([first, last]): [number, number][] => {
    const from = Math.max(first, start);
    const to = Math.min(last + 1, end);
    return to > from ? [[((from - start) / span) * GRAPH_WIDTH, ((to - from) / span) * GRAPH_WIDTH]] : [];
  });
}

/**
 * The Scene Detect Graph (Reference Manual 20, pp. 461–462): of a window of the frames of the media (all of them, or fewer as it is
 * zoomed), each found cut as an upright line as high as its probability, those at the threshold or above that the cut list holds
 * in green, those below it (and those deleted) in gray, and those added by hand at full height in the accent; the threshold as a
 * line across it, which is dragged (or moved by the arrows) to choose how likely a cut must be; the playhead, the In to Out of
 * Prune, and under it what of the media has been analysed. A press, or a drag, puts the playhead at the frame under the pointer;
 * the wheel moves the window along the media.
 */
export function SceneGraph({ found, count, cuts, cutSet, threshold, frame, start, span, marks, words, onSeek, onThreshold, onScroll }: {
  found: Probabilities;
  count: number;
  /** The cut list, in order, and the same as a set. */
  cuts: readonly number[];
  cutSet: ReadonlySet<number>;
  threshold: number;
  /** The frame of the playhead. */
  frame: number;
  /** The first frame shown, and how many are shown. */
  start: number;
  span: number;
  marks: SceneMarks;
  words: SceneWords;
  onSeek: (frame: number) => void;
  onThreshold: (threshold: number) => void;
  onScroll: (start: number) => void;
}) {
  const { labels } = words;
  const box = useRef<HTMLDivElement>(null);
  const drag = useRef<'seek' | 'threshold' | null>(null);
  const initial = useRef(threshold);
  const cancel = () => {
    if (drag.current === 'threshold') onThreshold(initial.current);
    drag.current = null;
  };
  // What the wheel has turned that is no step of the scroll yet, on macOS (`wheelSteps`).
  const wheelRest = useRef(0);
  const columns = useMemo(() => columnsOf(found, start, span, cutSet), [found, start, span, cutSet]);
  const below = useMemo(() => columnsPath(columns), [columns]);
  const detected = useMemo(() => cutsPath(cuts.filter(cut => foundAt(found.values, cut, threshold)), start, span, cut => valueAt(found.values, cut)),
    [cuts, found, threshold, start, span]);
  const added = useMemo(() => cutsPath(cuts.filter(cut => !foundAt(found.values, cut, threshold)), start, span, () => 1), [cuts, found, threshold, start, span]);
  const held = useMemo(() => heldBoxes(found.held, start, span), [found, start, span]);

  /** Where the pointer is across and down the graph, as shares of it; none where the graph has no size (it is not laid out). */
  const shareAt = (event: PointerEvent<HTMLElement>): { x: number; y: number } | null => {
    const rect = box.current?.getBoundingClientRect();
    if (rect === undefined || !(rect.width > 0) || !(rect.height > 0)) return null;
    return { x: (event.clientX - rect.left) / rect.width, y: (event.clientY - rect.top) / rect.height };
  };
  const follow = (event: PointerEvent<HTMLElement>) => {
    const at = shareAt(event);
    if (at === null) return;
    if (drag.current === 'seek') onSeek(frameAtShare(at.x, start, span, count));
    else if (drag.current === 'threshold') onThreshold(roundThreshold(1 - at.y));
  };
  const keyOfThreshold = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Escape' && drag.current === 'threshold') {
      event.preventDefault(); event.stopPropagation(); cancel(); return;
    }
    const moves: Readonly<Record<string, number>> = { ArrowUp: STEP, ArrowRight: STEP, ArrowDown: -STEP, ArrowLeft: -STEP, PageUp: PAGE, PageDown: -PAGE };
    const to = event.key === 'Home' ? 0 : event.key === 'End' ? 1 : Object.hasOwn(moves, event.key) ? threshold + moves[event.key] : null;
    if (to === null) return;
    event.preventDefault();
    event.stopPropagation();
    onThreshold(roundThreshold(to));
  };

  const [markIn, markOut] = [marks.in, marks.out];
  const marked = markIn !== null || markOut !== null;
  const markFrom = Math.min(markIn ?? 0, markOut ?? count - 1);
  const markTo = Math.max(markIn ?? 0, markOut ?? count - 1) + 1;
  const markLeft = Math.max(0, (markFrom - start) / span);
  const markRight = Math.min(1, (markTo - start) / span);
  return <div className="scene-graph-side">
    <div ref={box} className="scene-graph" role="group" aria-label={labels['Probability of a cut']} data-start={start} data-span={span}
      onPointerDown={(event) => {
        if (event.button !== 0 || contextClick(event)) return;
        drag.current = 'seek';
        capture(event);
        follow(event);
      }}
      onPointerMove={(event) => { if (drag.current !== null) follow(event); }}
      onPointerUp={() => { drag.current = null; }}
      onPointerCancel={cancel} onLostPointerCapture={cancel}
      onWheel={(event) => {
        const delta = Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY;
        if (delta === 0 || span >= count) return;
        // A tenth of the frames shown for each event, and on macOS for each detent that a swipe adds up to (`wheelSteps`).
        const steps = wheelSteps(delta, event.deltaMode, wheelRest);
        if (steps !== 0) onScroll(start - steps * Math.max(1, Math.round(span / 10)));
      }}
      data-test="scene-graph">
      {marked && markRight > markLeft && <span className="scene-graph-marked" style={{ left: percent(markLeft), width: percent(markRight - markLeft) }}
        data-test="scene-graph-marked" />}
      <svg className="scene-graph-plot" viewBox={`0 0 ${GRAPH_WIDTH} ${GRAPH_HEIGHT}`} preserveAspectRatio="none" aria-hidden="true">
        <path className="scene-graph-below" d={below} vectorEffect="non-scaling-stroke" data-test="scene-graph-below" />
        <path className="scene-graph-cuts" d={detected} vectorEffect="non-scaling-stroke" data-test="scene-graph-cuts" />
        <path className="scene-graph-added" d={added} vectorEffect="non-scaling-stroke" data-test="scene-graph-added" />
      </svg>
      <span className="scene-graph-playhead" style={{ left: percent(xOfFrame(frame, start, span) / GRAPH_WIDTH) }} aria-hidden="true"
        data-test="scene-graph-playhead" />
      <div className="scene-graph-threshold" role="slider" tabIndex={0} aria-label={labels['Cut threshold']} aria-orientation="vertical"
        aria-valuemin={0} aria-valuemax={1} aria-valuenow={threshold} aria-valuetext={threshold.toFixed(2)} style={{ top: percent(1 - threshold) }}
        onPointerDown={(event) => {
          if (event.button !== 0 || contextClick(event)) return;
          event.stopPropagation();
          initial.current = threshold; event.currentTarget.focus(); drag.current = 'threshold';
          capture(event);
        }}
        onKeyDown={keyOfThreshold} data-test="scene-threshold" />
    </div>
    <svg className="scene-graph-held" viewBox={`0 0 ${GRAPH_WIDTH} 1`} preserveAspectRatio="none" role="img" aria-label={labels.Analyzed}
      data-test="scene-graph-held">
      {held.map(([x, width]) => <rect key={x} x={x} y={0} width={width} height={1} />)}
    </svg>
  </div>;
}
