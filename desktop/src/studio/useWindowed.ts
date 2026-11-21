import { useCallback, useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { pageOf, pixelWindow, type Stretch } from './windowing';

/** The size taken for an element that has none yet: one that is not laid out, as in the DOM of the tests. */
export const UNMEASURED = { width: 320, height: 600 } as const;

export interface Windowed<T extends HTMLElement> extends Stretch {
  /** For the element that scrolls. */
  ref: RefObject<T | null>;
  /** For its `onScroll`. */
  onScroll: () => void;
  /** What it shows of its content, in pixels, without its scroll bars. */
  width: number;
  height: number;
  /**
   * Scroll as little as shows the stretch `from`..`to` of the content, in pixels along the scroll;
   * `lead` pixels at the start of the view are covered by something that does not scroll (the heads
   * of columns). The window follows at once, without waiting for the element to tell of the scroll.
   */
  reveal: (from: number, to: number, lead?: number) => void;
  /** Scroll to `offset` pixels; the window follows at once. */
  scrollTo: (offset: number) => void;
}

interface Seen { width: number; height: number; page: number }

/**
 * The window of an element that scrolls along `axis` and draws only what can be seen of a long
 * content (`windowing.ts`). `from` and `to` are the pixels of the content to draw: they change only
 * when the scroll passes into another half view or the element changes its size, so a component
 * that reads them is drawn again that often and no more. An element without a size is taken to
 * have `UNMEASURED`, so that what is drawn is bounded there too.
 */
export function useWindowed<T extends HTMLElement = HTMLDivElement>(axis: 'x' | 'y' = 'y'): Windowed<T> {
  const ref = useRef<T | null>(null);
  const [seen, setSeen] = useState<Seen>({ ...UNMEASURED, page: 0 });
  const read = useCallback(() => {
    const element = ref.current;
    if (!element) return;
    const width = element.clientWidth || UNMEASURED.width;
    const height = element.clientHeight || UNMEASURED.height;
    const page = axis === 'y' ? pageOf(element.scrollTop, height) : pageOf(element.scrollLeft, width);
    setSeen(old => (old.width === width && old.height === height && old.page === page ? old : { width, height, page }));
  }, [axis]);
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return undefined;
    read();
    const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(read) : null;
    observer?.observe(element);
    return () => observer?.disconnect();
  }, [read]);
  const scrollTo = useCallback((offset: number) => {
    const element = ref.current;
    if (!element) return;
    const to = Math.max(0, offset);
    if (axis === 'y') { if (element.scrollTop !== to) element.scrollTop = to; }
    else if (element.scrollLeft !== to) element.scrollLeft = to;
    read();
  }, [axis, read]);
  const reveal = useCallback((from: number, to: number, lead = 0) => {
    const element = ref.current;
    if (!element) return;
    const offset = axis === 'y' ? element.scrollTop : element.scrollLeft;
    const extent = axis === 'y' ? element.clientHeight || UNMEASURED.height : element.clientWidth || UNMEASURED.width;
    if (from - lead < offset) scrollTo(from - lead);
    else if (to > offset + extent) scrollTo(to - extent);
  }, [axis, scrollTo]);
  const { from, to } = pixelWindow(seen.page, axis === 'y' ? seen.height : seen.width);
  return useMemo(() => ({ ref, onScroll: read, width: seen.width, height: seen.height, from, to, reveal, scrollTo }),
    [read, seen.width, seen.height, from, to, reveal, scrollTo]);
}
