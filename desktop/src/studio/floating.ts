/**
 * The windows that float over the studio's pages and leave their keys to the page beside them
 * (the Transcription window). They are not overlays (`useOverlay`), which would hold the keys of
 * the page while they are open; but the engine's view, a window of the system laid over the
 * viewer, would cover what of them lies over it, so the viewer hides its view while one does.
 */
import { useLayoutEffect, type RefObject } from 'react';
import type { OverlayBox } from '../app/overlay';

const panels = new Set<HTMLElement>();
const listeners = new Set<() => void>();

function tell(): void {
  for (const listener of [...listeners]) listener();
}

const area = (box: OverlayBox) => box.right > box.left && box.bottom > box.top;

/** Whether a floating window lies over `box` (the viewer) now. One with no area yet lies over nothing. */
export function floatingCovers(box: OverlayBox): boolean {
  if (!area(box)) return false;
  for (const panel of panels) {
    const each = panel.getBoundingClientRect();
    if (!area(each)) continue;
    if (each.left < box.right && each.right > box.left && each.top < box.bottom && each.bottom > box.top) return true;
  }
  return false;
}

/** Hear whenever a floating window comes or goes. */
export function subscribeFloating(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

/** Say that the element of `panel` floats over the page while it is drawn. */
export function useFloating(panel: RefObject<HTMLElement | null>): void {
  useLayoutEffect(() => {
    const element = panel.current;
    if (element === null) return undefined;
    panels.add(element);
    tell();
    const resize = typeof ResizeObserver === 'function' ? new ResizeObserver(tell) : null;
    resize?.observe(element);
    const move = typeof MutationObserver === 'function' ? new MutationObserver(tell) : null;
    move?.observe(element, { attributes: true, attributeFilter: ['style'] });
    return () => { move?.disconnect(); resize?.disconnect(); panels.delete(element); tell(); };
  }, [panel]);
}
