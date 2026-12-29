import { useCallback, useMemo } from 'react';
import { useWindowed, type Windowed } from './useWindowed';
import { itemsIn, type Stretch } from './windowing';

/**
 * A strip of items laid side by side that scrolls across, of which only what can be seen is drawn:
 * the thumbnail timeline of the Color page, its strip of photos, and the videostrip of the Photo
 * page. A film has a thousand clips or more and an album thousands of photos; a strip shows ten.
 *
 * Its items are all as wide (`StripSize`), so where each lies is a product. The window is that of
 * `useWindowed` (two views, moving by half a view); the items in it are drawn, and with them the
 * items that must be there wherever the strip is scrolled (`kept`: the current one, which has the
 * keyboard and is gone to by the keys). The items that are not drawn are stood for by spaces as
 * wide as they are, so that every item drawn lies where it would lie were all of them drawn, and
 * the strip scrolls as far as before.
 */

/** How a strip lays its items out, in pixels, as its style sheet does: how wide an item is, the gap after it, and the padding before the first. */
export interface StripSize { item: number; gap: number; pad: number }

/** A piece of a strip as it is drawn: an item, by its place among all of them, or a space standing for the items that are not drawn. */
export type StripPiece = { kind: 'item'; at: number } | { kind: 'space'; width: number; key: string };

/**
 * The pieces of a strip of `count` items: those `shown` (places, as `itemsIn` gives them) and those
 * `kept`, in their order, and a space for each run of items between them that is not drawn. A
 * space and the gap after it are as wide as its items and their gaps: n items, `pitch` pixels from
 * one to the next (an item and its gap), take n × pitch less the last gap.
 */
export function stripPieces(count: number, shown: Stretch, kept: readonly number[], pitch: number, gap: number): StripPiece[] {
  const drawn = new Set<number>();
  for (let at = Math.max(0, shown.from); at < Math.min(count, shown.to); at++) drawn.add(at);
  for (const at of kept) if (at >= 0 && at < count) drawn.add(at);
  const order = [...drawn].sort((a, b) => a - b);
  const pieces: StripPiece[] = [];
  let next = 0;
  for (const at of order) {
    if (at > next) pieces.push({ kind: 'space', width: (at - next) * pitch - gap, key: `space-${next}` });
    pieces.push({ kind: 'item', at });
    next = at + 1;
  }
  if (count > next) pieces.push({ kind: 'space', width: (count - next) * pitch - gap, key: `space-${next}` });
  return pieces;
}

export interface Strip<T extends HTMLElement> {
  /** For the element that scrolls: its `ref` and `onScroll`. */
  windowed: Windowed<T>;
  /** What is drawn, in order. */
  pieces: StripPiece[];
  /** Scroll as little as shows the item at place `at`; the window follows at once, and the item is drawn. */
  reveal: (at: number) => void;
}

/** The window of a strip of `count` items laid out as `size` says, which draws `kept` (places) wherever it is scrolled. */
export function useStrip<T extends HTMLElement>(count: number, size: StripSize, kept: readonly number[]): Strip<T> {
  const windowed = useWindowed<T>('x');
  const pitch = size.item + size.gap;
  const shown = itemsIn({ from: windowed.from - size.pad, to: windowed.to - size.pad }, pitch, count);
  const keptKey = kept.join(',');
  const pieces = useMemo(() => stripPieces(count, shown, kept, pitch, size.gap),
    // `kept` is a new array at each draw of its owner: what it holds is what matters.
    [count, shown.from, shown.to, keptKey, pitch, size.gap]);
  const { reveal: show } = windowed;
  const reveal = useCallback((at: number) => {
    const left = size.pad + at * pitch;
    show(left, left + size.item);
  }, [show, size.pad, size.item, pitch]);
  return { windowed, pieces, reveal };
}

/** The space that stands for the items of a strip that are not drawn: nothing that is read aloud or chosen. */
export function StripSpace({ width }: { width: number }) {
  return <li role="presentation" aria-hidden="true" className="strip-space" data-strip-space="" style={{ flex: 'none', width }} />;
}

/** The space that stands for the rows of a grid that are not drawn: a row of its own across every column, as high as they are. */
export function GridSpace({ height }: { height: number }) {
  return <li role="presentation" aria-hidden="true" className="strip-space" data-strip-space="" style={{ gridColumn: '1 / -1', height }} />;
}
