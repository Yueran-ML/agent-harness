/**
 * Which tracks of a timeline are drawn: those in the part of the timeline that is scrolled into
 * view, and a little above and below it. A film has thirty tracks or sixty and a view shows ten;
 * the rest are left out, and a gap as high as they are stands where they would be, so that
 * everything else lies where it lay.
 *
 * Tracks are of different heights (each has its own, and a track with keyframe tracks open is
 * higher by them), so where each lies is given, top and bottom, and the window is found among
 * them by halving. The window moves by steps of `TRACK_STEP` pixels, as the window of frames moves
 * by half a view: a scroll within a step draws nothing again.
 */
import { useCallback, useState, type RefObject } from 'react';

/** Where a track lies in the content that scrolls, in pixels: from its top to the top of the next. */
export interface Extent { top: number; bottom: number }

/** How far the scroll goes before the window of tracks moves, and how far the window reaches beyond the view on each side. */
export const TRACK_STEP = 96;
export const TRACK_OVERSCAN = 144;
/** How high the view is taken to be until it is measured. */
const UNMEASURED = 800;

/** The top of the step that a scroll position is in. */
export const trackStep = (top: number): number => Math.floor(Math.max(0, top) / TRACK_STEP) * TRACK_STEP;

/**
 * The tracks to draw, of those lying at `extents` in their order: from `first` up to, and not
 * with, `end`. `top` is where the view is scrolled to, at the start of its step, and `height` how
 * high the view is: null before it is measured, when a likely height is taken, and 0 where it has
 * none to speak of (a page that is not laid out, as in a test without a layout), when every track
 * is drawn, as all were before there was a window.
 */
export function trackWindow(extents: readonly Extent[], top: number, height: number | null): { first: number; end: number } {
  if (height !== null && !(height > 0)) return { first: 0, end: extents.length };
  const low = top - TRACK_OVERSCAN;
  const high = top + TRACK_STEP + (height ?? UNMEASURED) + TRACK_OVERSCAN;
  let a = 0;
  let b = extents.length;
  while (a < b) {
    const mid = (a + b) >>> 1;
    if (extents[mid].bottom <= low) a = mid + 1;
    else b = mid;
  }
  const first = a;
  b = extents.length;
  while (a < b) {
    const mid = (a + b) >>> 1;
    if (extents[mid].top < high) a = mid + 1;
    else b = mid;
  }
  return { first, end: a };
}

/**
 * Where the view of `scroll` stands among the tracks: the top of the step it is scrolled to, and
 * its height. `read` takes them from the element, and is called when it scrolls and when its size
 * changes; it draws again only where a step is crossed or the height changes. A page that keeps
 * the scroll position itself gives it as `given`, and the step is that of what it gives.
 */
export function useTrackWindow(scroll: RefObject<HTMLElement | null>, given?: number): { top: number; height: number | null; read: () => void } {
  const [seen, setSeen] = useState<{ top: number; height: number | null }>({ top: 0, height: null });
  const read = useCallback(() => {
    const element = scroll.current;
    if (!element) return;
    const top = trackStep(element.scrollTop);
    const height = element.clientHeight;
    setSeen(old => (old.top === top && old.height === height ? old : { top, height }));
  }, [scroll]);
  return { top: given === undefined ? seen.top : trackStep(given), height: seen.height, read };
}
