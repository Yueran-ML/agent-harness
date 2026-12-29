/**
 * Where the viewer lies, told to the shell, which lays the engine's view over it, and whether
 * the view is to be shown.
 *
 * The rectangle is in pixels of the screen (`deviceRect`), measured again whenever it may have
 * changed: the viewer is resized (a panel opened, the window resized), it moves without being
 * resized, the page is zoomed (its `devicePixelRatio` changes, and the shell says `measure`).
 * It is told at most once a frame, and only when it changed (or when the shell asked).
 *
 * The view is shown once the viewer has been told, and hidden while anything lies over the viewer
 * (see `useOverlay`: a sheet or a dialog lies over all of the page, a menu only where it says it
 * is; and a window that floats over the page, `useFloating`), while part of the viewer is cut off
 * by something around it that clips what overflows it (a page scrolled so that the viewer is
 * partly out of sight: the view, a window of the system, would be drawn over what lies beyond),
 * while the page is hidden, and when the viewer is no longer shown.
 */
import { useEffect, type RefObject } from 'react';
import type { EngineBridge } from '../bridge';
import { overlayCovers, subscribeOverlay } from '../app/overlay';
import { deviceRect, type Monitor, type ViewRect } from './engine';
import { floatingCovers, subscribeFloating } from './floating';

/** What of the engine the viewer needs. */
export type ViewBridge = Pick<EngineBridge, 'viewRect' | 'viewShow' | 'onEvent'>;

const same = (one: ViewRect, other: ViewRect) =>
  one.x === other.x && one.y === other.y && one.width === other.width && one.height === other.height && one.scale === other.scale;

/** Ask the shell something whose answer is nothing to the page: the view is the shell's to keep. */
function quietly(ask: () => Promise<void> | undefined): void {
  try {
    void ask()?.catch(() => {});
  } catch { /* A shell that is closing. */ }
}

/** Whether the view over each viewer was last told to be shown, while the viewer is told where it lies. */
const shownViews = new WeakMap<HTMLElement, boolean>();

/**
 * Whether the view laid over `viewer` is shown, as the shell was last told (`useViewerRect`): not
 * while anything lies over the viewer, or before the shell has been told where it lies.
 */
export function viewShownOver(viewer: HTMLElement): boolean {
  return shownViews.get(viewer) === true;
}

/** How far, in pixels of the page, the viewer may reach past what clips it and still be seen whole: rounding. */
const SLACK = 0.5;

/** Whether an overflow clips: any but visible (or none said, as where no style sheet is read). */
const clips = (overflow: string) => overflow !== '' && overflow !== 'visible';

/**
 * Whether the viewer, lying at `box`, is wholly within the box of each of its ancestors that
 * clips what overflows it (whose overflow is not visible), up to the body.
 */
function unclipped(element: HTMLElement, box: DOMRect): boolean {
  for (let each = element.parentElement; each !== null && each !== document.body && each !== document.documentElement; each = each.parentElement) {
    const style = getComputedStyle(each);
    if (!clips(style.overflowX) && !clips(style.overflowY)) continue;
    const outer = each.getBoundingClientRect();
    if (box.left < outer.left - SLACK || box.top < outer.top - SLACK || box.right > outer.right + SLACK || box.bottom > outer.bottom + SLACK) return false;
  }
  return true;
}

/** The ratio of pixels of the screen to those of the page, 1 where the page does not say. */
const ratio = () => (typeof window.devicePixelRatio === 'number' && window.devicePixelRatio > 0 ? window.devicePixelRatio : 1);

/**
 * Keep the shell told where `viewer` lies while `active` holds, and the view shown while nothing
 * lies over it. Once it is no longer active, the view is hidden.
 */
export function useViewerRect(viewer: RefObject<HTMLElement | null>, bridge: ViewBridge | null, active: boolean, monitor: Monitor = 'source'): void {
  useEffect(() => {
    const element = viewer.current;
    if (!active || bridge === null || element === null) return undefined;
    let ended = false;
    let told: ViewRect | null = null;
    let frame: number | null = null;
    // Whether the next measure is told even where nothing changed: the first, and those the shell asks for.
    let again = true;
    // Whether the viewer has been told once since it became active: the view is shown only after.
    let measured = false;
    let shown: boolean | null = null;

    const showAsItIs = () => {
      // Where the viewer lies is read now, not as it was last told: a menu is asked where it lies now too.
      const box = element.getBoundingClientRect();
      const show = measured && document.visibilityState !== 'hidden' && !overlayCovers(box) && !floatingCovers(box)
        && unclipped(element, box);
      shownViews.set(element, show);
      if (show === shown) return;
      shown = show;
      quietly(() => bridge.viewShow(show, monitor));
    };

    const measure = () => {
      frame = null;
      if (ended) return;
      const scale = ratio();
    const rect = { ...deviceRect(element.getBoundingClientRect(), scale), ...(scale !== 1 ? { scale } : {}) };
      const asked = again;
      again = false;
      // Watched again from where it lies now, whether or not that is another pixel.
      watchMoves();
      // Not moved, but what is around it may have been resized, or scrolled, to cut it off.
      if (!asked && told !== null && same(told, rect)) { showAsItIs(); return; }
      told = rect;
      quietly(() => bridge.viewRect(rect, monitor));
      // A viewer that moved may have come under a menu that is open, or out from under it.
      measured = true;
      showAsItIs();
    };
    /** Measure at the next frame, once however often it is asked for before. */
    const schedule = (tell = false) => {
      if (tell) again = true;
      if (frame === null && !ended) frame = requestAnimationFrame(measure);
    };

    // A change of size.
    const sized = typeof ResizeObserver === 'function' ? new ResizeObserver(() => schedule()) : null;
    sized?.observe(element);
    const resized = () => schedule();
    window.addEventListener('resize', resized);
    // Something around it scrolled: it may have moved partly out of sight, or back.
    window.addEventListener('scroll', resized, true);

    // A change of the ratio of pixels: the page was zoomed, or the window went to another screen.
    let resolution: MediaQueryList | null = null;
    const ratioChanged = () => {
      watchRatio();
      schedule(true);
    };
    const watchRatio = () => {
      resolution?.removeEventListener?.('change', ratioChanged);
      resolution = typeof matchMedia === 'function' ? matchMedia(`(resolution: ${ratio()}dppx)`) : null;
      resolution?.addEventListener?.('change', ratioChanged);
    };
    watchRatio();

    // A move without a change of size: the viewer is watched in a frame of its own size, which
    // it fills; as it moves, it fills less of it.
    let moves: IntersectionObserver | null = null;
    function watchMoves(threshold = 1) {
      moves?.disconnect();
      moves = null;
      if (ended || typeof IntersectionObserver !== 'function') return;
      const box = element!.getBoundingClientRect();
      if (box.width < 1 || box.height < 1) return;
      const root = document.documentElement;
      const inset = [box.top, root.clientWidth - box.right, root.clientHeight - box.bottom, box.left]
        .map(edge => `${-Math.floor(edge)}px`).join(' ');
      let first = true;
      moves = new IntersectionObserver(([entry]) => {
        const seen = entry?.intersectionRatio ?? threshold;
        const firstSeen = first;
        first = false;
        if (seen === threshold) return;
        // The frame did not fit to the pixel: what is seen at first is where it lies.
        if (firstSeen) watchMoves(seen > 0 ? seen : 1e-7);
        else schedule();
      }, { rootMargin: inset, threshold: Math.min(1, Math.max(0, threshold)) });
      moves.observe(element!);
    }

    // The shell asks for it: the pixels of the screen that the viewer covers changed.
    const unheard = bridge.onEvent((event) => { if (event.kind === 'measure') schedule(true); });

    const overlaid = subscribeOverlay(showAsItIs);
    const floated = subscribeFloating(showAsItIs);
    document.addEventListener('visibilitychange', showAsItIs);

    showAsItIs();
    schedule(true);

    return () => {
      ended = true;
      if (frame !== null) cancelAnimationFrame(frame);
      sized?.disconnect();
      moves?.disconnect();
      window.removeEventListener('resize', resized);
      window.removeEventListener('scroll', resized, true);
      resolution?.removeEventListener?.('change', ratioChanged);
      unheard();
      overlaid();
      floated();
      document.removeEventListener('visibilitychange', showAsItIs);
      shownViews.delete(element);
      if (shown !== false) quietly(() => bridge.viewShow(false, monitor));
    };
  }, [active, bridge, viewer, monitor]);
}
