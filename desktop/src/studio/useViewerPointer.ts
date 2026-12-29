/**
 * The pointer over the viewer, told to the engine's view where no event of the system reaches it:
 * on macOS the view is a layer that the shell lays over the page, and the page keeps every click
 * (engine/PROTOCOL.md, "Samples and the pointer", On macOS).
 *
 * While the engine says that the view of the monitor takes the pointer (`view.pointer_taken`),
 * what the mouse, a pen or a finger does over the view is the view's, as it is the view's window
 * on Windows: it is kept from the rest of the page and told to the engine (`view.input`), and the
 * cursor that the view asks for is shown over the viewer. A press over the view captures the
 * pointer until the last button is released, so that a drag goes on beyond the view; a capture
 * lost meanwhile, or a button released where the page did not hear it, ends the drag (`cancel`).
 * The wheel is told in units of 120 a detent, as on Windows. A press of the left button with
 * Control is told as one of the right button, with Control held as no key, as it is the right
 * click on a Mac, which opens the menu of the view. While the view does not take the pointer, the
 * page has it as it always did.
 *
 * Over the view is where the view is seen: within the pixels that the shell laid it on, while it
 * is shown (`viewShownOver`). A menu, a dialog or a panel over the viewer hides the view, and what
 * the pointer does over it stays the page's, as does a drag that the page began elsewhere and
 * that passes over the view.
 */
import { useEffect, type RefObject } from 'react';
import type { EngineBridge } from '../bridge';
import { contextClick } from './clicks';
import {
  callEngine, deviceRect, EngineError, viewPointerTakenOf,
  type Monitor, type PointerButton, type PointerCursor, type ViewInputEvent,
} from './engine';
import { viewShownOver } from './useViewerRect';
import { pinchZoom, WHEEL_UNITS } from './wheel';

/** What of the engine the pointer over the viewer needs. */
export type PointerBridge = Pick<EngineBridge, 'call' | 'onEvent'>;

/** The view takes the pointer for the page, in the session of an engine, showing a cursor. */
interface Taken {
  session: number;
  cursor: PointerCursor;
}

/** Whether the view of each monitor takes the pointer, as the engine last said, and who is told when that changes. */
interface Takes {
  now: Record<Monitor, Taken | null>;
  listeners: Set<() => void>;
}

const MONITORS: readonly Monitor[] = ['source', 'timeline'];

/** What each bridge's engine said of the pointer, followed for the life of the page. */
const takes = new WeakMap<object, Takes>();

/**
 * Whether the view of each monitor takes the pointer, as the engine of `bridge` says it: followed
 * from the first time it is asked for, for as long as the page lives, so that a viewer shown
 * again knows it.
 */
function takesOf(bridge: PointerBridge): Takes {
  const known = takes.get(bridge);
  if (known) return known;
  const made: Takes = { now: { source: null, timeline: null }, listeners: new Set() };
  bridge.onEvent((event) => {
    let changed = false;
    const told = viewPointerTakenOf(event);
    if (told) {
      made.now[told.monitor] = told.on ? { session: told.session, cursor: told.cursor ?? 'arrow' } : null;
      changed = true;
    } else if (event.kind === 'exited' || event.kind === 'opened') {
      // An engine that ended takes nothing; one opened anew takes nothing until it says so.
      for (const monitor of MONITORS) {
        const taken = made.now[monitor];
        if (taken && (event.kind === 'exited' ? taken.session === event.session : taken.session !== event.session)) {
          made.now[monitor] = null;
          changed = true;
        }
      }
    }
    if (changed) for (const listener of [...made.listeners]) listener();
  });
  takes.set(bridge, made);
  return made;
}

/**
 * Follow what the engine of `bridge` says of the pointer from now on, before any viewer is shown:
 * the shell tells a page that is loaded again whether a view takes the pointer as soon as the
 * studio is opened.
 */
export function followViewerPointer(bridge: PointerBridge): void {
  takesOf(bridge);
}

/** The cursor of the page for each cursor of the view. */
const CURSORS: Record<PointerCursor, string> = {
  arrow: 'default',
  crosshair: 'crosshair',
  move: 'move',
  resize_ew: 'ew-resize',
  resize_ns: 'ns-resize',
  none: 'none',
};

/** The buttons of the mouse as the page numbers them (`MouseEvent.button`), as the engine names them. */
const BUTTONS: Partial<Record<number, PointerButton>> = { 0: 'left', 1: 'middle', 2: 'right' };

/** The bit of each button in `MouseEvent.buttons`, which the engine reads alike. */
const BITS: Record<PointerButton, number> = { left: 1, right: 2, middle: 4 };

/** The bits of the three buttons that the view follows. */
const THREE = 7;

/** The buttons held, by name, from the bits of `MouseEvent.buttons`. */
const held = (bits: number): PointerButton[] => (['left', 'right', 'middle'] as const).filter(name => (bits & BITS[name]) !== 0);

/** How many events are told at most at once, as the engine takes them. */
export const INPUT_MOST = 256;

/** How many events wait at most while the engine is slow: moves beyond it are dropped. */
const WAITING_MOST = 4096;

const clamp = (value: number, least: number, most: number) => Math.min(most, Math.max(least, value));

/** The ratio of pixels of the screen to those of the page, 1 where the page does not say. */
const ratio = () => (typeof window.devicePixelRatio === 'number' && window.devicePixelRatio > 0 ? window.devicePixelRatio : 1);

/**
 * The keys held, as the engine reads them. The pointer is told to the engine on a Mac alone
 * (`Viewer.tsx`), where ⌘ is taken for Ctrl, as most keys of the page take it there. Where the
 * left button is held as the right one (`asRight`), Control is held as no key, as it makes that
 * button the right one.
 */
const keys = (event: MouseEvent, asRight = false) => ({ shift: event.shiftKey, ctrl: (event.ctrlKey && !asRight) || event.metaKey, alt: event.altKey });

/** No key held, as a cancel is told. */
const NO_KEYS = { shift: false, ctrl: false, alt: false };

/** What a pen tells of itself, or a finger (a pen that presses fully and stands upright). */
function penOf(event: PointerEvent): NonNullable<ViewInputEvent['pen']> {
  if (event.pointerType === 'touch') return { pressure: 1, tilt: [0, 0], eraser: false, barrel: false };
  const number = (value: number | undefined, fallback: number) => (typeof value === 'number' && Number.isFinite(value) ? value : fallback);
  return {
    pressure: clamp(number(event.pressure, 1), 0, 1),
    tilt: [clamp(number(event.tiltX, 0), -90, 90), clamp(number(event.tiltY, 0), -90, 90)],
    eraser: (event.buttons & 32) !== 0 || event.button === 5,
    barrel: (event.buttons & 2) !== 0,
  };
}

/** Every place that the browser put together into one move, oldest first; the move itself where it says none. */
function places(event: PointerEvent): PointerEvent[] {
  const coalesced = typeof event.getCoalescedEvents === 'function' ? event.getCoalescedEvents() : [];
  return coalesced.length > 0 ? coalesced : [event];
}

/**
 * Tell the engine's view of `monitor` what the pointer does over `viewer` while the view takes
 * the pointer, where `bridge` is given (on macOS) and `active` holds; and show its cursor there.
 */
export function useViewerPointer(viewer: RefObject<HTMLElement | null>, bridge: PointerBridge | null, active: boolean, monitor: Monitor): void {
  useEffect(() => {
    const element = viewer.current;
    if (!active || bridge === null || element === null) return undefined;
    const known = takesOf(bridge);
    let ended = false;
    let taken: Taken | null = null;
    // The buttons of the mouse pressed over the view and not released since, a bit each.
    let pressed = 0;
    // Whether the left button held over the view was pressed with Control on a Mac, which makes it the right button there, as
    // Blink makes it for the page (`contextClick`): it is told as the right one until it is released, Control held or not by then.
    let asRight = false;
    // The pen or the finger that touches the view.
    let contact: number | null = null;
    // The pointer captured by the viewer, and whether its release is under way (its capture is
    // then let go as it should be).
    let captured: number | null = null;
    let releasing = false;
    // The kind of the pointer of the last pointer event: the events of the mouse that a pen or a
    // finger makes follow theirs, and are not the mouse's.
    let lastType = 'mouse';
    // Whether the last button of a press of the view's was just released: the click that the
    // page makes of it, at once, is not the page's.
    let clicking = false;
    let clicked: ReturnType<typeof setTimeout> | null = null;
    // What is left of the wheel below a unit, kept for the next turn.
    let wheelRest = 0;
    // Where the pointer was last told to be on the view.
    let last = { x: 0, y: 0 };
    // What waits to be told, the request that is under way, and whether the engine refuses them all.
    let waiting: ViewInputEvent[] = [];
    let flying = false;
    let refused = false;

    const flush = () => {
      if (ended || flying || refused || taken === null || waiting.length === 0) return;
      const events = waiting.splice(0, INPUT_MOST);
      flying = true;
      callEngine(bridge, 'view.input', { monitor, events }, { expectedSession: taken.session })
        .catch((error: unknown) => {
          // An engine that reads the pointer itself (on Windows) is told nothing more.
          if (error instanceof EngineError && error.code === -32003 && (error.data as { reason?: unknown } | null)?.reason === 'unsupported') refused = true;
        })
        .finally(() => {
          flying = false;
          flush();
        });
    };
    const tell = (event: ViewInputEvent) => {
      if (refused || taken === null) return;
      last = { x: event.x, y: event.y };
      if (waiting.length >= WAITING_MOST) {
        const oldest = waiting.findIndex(each => each.kind === 'move');
        if (event.kind === 'move' || oldest < 0) return;
        waiting.splice(oldest, 1);
      }
      waiting.push(event);
      flush();
    };
    /**
     * Where a point of the page is on the view, in whole device pixels from its top left corner
     * as the shell laid it, and whether it is over the view: within it, while it is shown.
     */
    const at = (clientX: number, clientY: number) => {
      const scale = ratio();
      const rect = deviceRect(element.getBoundingClientRect(), scale);
      const x = Math.floor(clientX * scale) - rect.x;
      const y = Math.floor(clientY * scale) - rect.y;
      return { x, y, over: x >= 0 && y >= 0 && x < rect.width && y < rect.height && viewShownOver(element) };
    };
    const where = (event: MouseEvent) => {
      const { x, y } = at(event.clientX, event.clientY);
      return { x, y };
    };
    const over = (event: MouseEvent) => at(event.clientX, event.clientY).over;
    /** Whether the page holds a button of its own: its drag goes on over the view. */
    const pageHolds = (event: MouseEvent, button?: PointerButton) => (event.buttons & THREE & ~(button ? BITS[button] : 0)) !== 0;
    /** The bits of the buttons held, as the view takes them: the left button held as the right one is the right one. */
    const viewBits = (bits: number) => (asRight && (bits & BITS.left) !== 0 ? (bits & ~BITS.left) | BITS.right : bits);
    const capture = (pointer: number) => {
      try {
        element.setPointerCapture?.(pointer);
        captured = pointer;
      } catch { /* A pointer that is no longer there. */ }
    };
    const letCaptureGo = () => {
      const pointer = captured;
      captured = null;
      if (pointer === null) return;
      try {
        if (element.hasPointerCapture?.(pointer)) element.releasePointerCapture(pointer);
      } catch { /* Let go already. */ }
    };
    /** Keep an event from the rest of the page, which never has it while the view takes the pointer. */
    const keep = (event: Event, cancel = true) => {
      event.stopPropagation();
      if (cancel && event.cancelable) event.preventDefault();
    };
    /** The drag of the mouse ends where it is, with nothing held: the view lost it. */
    const loseMouse = (event: MouseEvent) => {
      if (pressed === 0) return;
      pressed = 0;
      asRight = false;
      tell({ kind: 'cancel', buttons: [], ...where(event), ...NO_KEYS });
      letCaptureGo();
    };

    const mouseDown = (event: MouseEvent) => {
      if (taken === null) return;
      if (lastType !== 'mouse') {
        // Made of a pen or a finger, which is told as it is.
        if (contact !== null || over(event)) keep(event);
        return;
      }
      const pushed = BUTTONS[event.button];
      // Not over the view, or another button of the page's held: the page's.
      if (pressed === 0 && (!over(event) || pageHolds(event, pushed))) return;
      keep(event);
      if (pushed === undefined) return;
      // On a Mac the left button pressed with Control is the right one, whatever else is held: the view opens its menu.
      if (pushed === 'left') asRight = contextClick(event);
      const button = pushed === 'left' && asRight ? 'right' : pushed;
      pressed |= BITS[button];
      // The second, fourth, ... press of a run of clicks makes a double click, as on Windows.
      const clicks = event.detail > 0 && event.detail % 2 === 0 ? 2 : 1;
      tell({ kind: 'down', button, buttons: held(viewBits(event.buttons) | BITS[button]), ...where(event), clicks, ...keys(event, asRight) });
    };
    const mouseUp = (event: MouseEvent) => {
      if (taken === null) return;
      if (lastType !== 'mouse') {
        if (contact !== null || over(event)) keep(event);
        return;
      }
      const pushed = BUTTONS[event.button];
      if (pushed === undefined) {
        if (pressed !== 0 || (over(event) && !pageHolds(event))) keep(event);
        return;
      }
      // The left button held as the right one is released as the right one.
      const button = pushed === 'left' && asRight ? 'right' : pushed;
      // Pressed elsewhere, released here: not a gesture of the view's.
      if ((pressed & BITS[button]) === 0) return;
      keep(event);
      pressed &= ~BITS[button];
      const up: ViewInputEvent = { kind: 'up', button, buttons: held(viewBits(event.buttons) & ~BITS[button]), ...where(event), ...keys(event, asRight) };
      if (button !== pushed) asRight = false;
      tell(up);
      if (pressed !== 0) return;
      letCaptureGo();
      clicking = true;
      if (clicked !== null) clearTimeout(clicked);
      clicked = setTimeout(() => {
        clicked = null;
        clicking = false;
      }, 0);
    };
    const mouseMove = (event: MouseEvent) => {
      // The moves that follow the pointer's are the view's where those are.
      if (taken !== null && (pressed !== 0 || contact !== null || (over(event) && !pageHolds(event)))) event.stopPropagation();
    };
    const pointerDown = (event: PointerEvent) => {
      lastType = event.pointerType || 'mouse';
      if (taken === null) return;
      if (lastType === 'mouse') {
        // The press itself is told with the mouse's own event, which counts its clicks.
        if (pressed === 0 && !over(event)) return;
        event.stopPropagation();
        releasing = false;
        if (captured === null) capture(event.pointerId);
        return;
      }
      if (contact !== null) {
        // A second finger, while one touches, is not followed, and not the page's either.
        if (contact !== event.pointerId) keep(event);
        return;
      }
      if (!over(event)) return;
      // Cancelled, so that no event of the mouse is made of it.
      keep(event);
      contact = event.pointerId;
      releasing = false;
      capture(event.pointerId);
      tell({ kind: 'down', button: 'left', buttons: ['left'], ...where(event), clicks: 1, ...keys(event), pen: penOf(event) });
    };
    const pointerMove = (event: PointerEvent) => {
      lastType = event.pointerType || 'mouse';
      if (taken === null) return;
      if (lastType === 'mouse') {
        if (pressed === 0 && (!over(event) || pageHolds(event))) return;
        event.stopPropagation();
        // A button pressed or released while another is held: told by the mouse's own event.
        if (event.button !== -1) return;
        // A button of the view's released where the page did not hear it (another window took
        // the mouse meanwhile): the drag ends, as it does where the capture is lost.
        if ((viewBits(event.buttons) & pressed) !== pressed) {
          loseMouse(event);
          return;
        }
        for (const place of places(event)) {
          tell({ kind: 'move', buttons: held(viewBits(place.buttons)), ...where(place), ...keys(place, asRight) });
        }
        return;
      }
      const touching = contact === event.pointerId;
      // A pen that hovers within reach over the view moves there, with nothing held.
      if (!touching && (contact !== null || event.pointerType === 'touch' || !over(event))) return;
      keep(event);
      for (const place of places(event)) {
        tell({ kind: 'move', buttons: touching ? ['left'] : [], ...where(place), ...keys(place), pen: penOf(place) });
      }
    };
    const pointerUp = (event: PointerEvent) => {
      lastType = event.pointerType || 'mouse';
      if (taken === null) return;
      if (lastType === 'mouse') {
        // Released by the mouse's own event; the capture then ends as it should.
        if (pressed !== 0) {
          releasing = true;
          event.stopPropagation();
        }
        return;
      }
      if (contact !== event.pointerId) return;
      keep(event);
      contact = null;
      releasing = true;
      tell({ kind: 'up', button: 'left', buttons: [], ...where(event), ...keys(event), pen: penOf(event) });
    };
    /** The drag ends where it is, with nothing held: the pointer was lost to the view. */
    const cancel = (event: PointerEvent) => {
      if (taken === null) return;
      if (event.pointerType === 'mouse') {
        loseMouse(event);
        return;
      }
      if (contact !== event.pointerId) return;
      contact = null;
      tell({ kind: 'cancel', buttons: [], ...where(event), ...NO_KEYS, pen: penOf(event) });
    };
    const pointerLeave = (event: PointerEvent) => {
      if (taken !== null && pressed === 0 && contact === null) {
        tell({ kind: 'leave', buttons: [], ...where(event), ...keys(event) });
      }
    };
    const pointerCancel = (event: PointerEvent) => {
      lastType = event.pointerType || 'mouse';
      cancel(event);
    };
    const lostCapture = (event: PointerEvent) => {
      if (captured === event.pointerId) captured = null;
      if (releasing) {
        releasing = false;
        return;
      }
      cancel(event);
    };
    const wheel = (event: WheelEvent) => {
      if (taken === null) return;
      if (pressed === 0 && (!over(event) || pageHolds(event))) return;
      keep(event);
      // Shift turns a wheel sideways on macOS; on Windows it is told as the wheel with Shift held.
      const turned = event.deltaY === 0 && event.shiftKey ? event.deltaX : event.deltaY;
      const pinch = pinchZoom(event);
    wheelRest += pinch === null ? -turned * (WHEEL_UNITS[event.deltaMode] ?? WHEEL_UNITS[0]) : 120 * Math.log(pinch) / Math.log(1.1);
      const delta = Math.trunc(wheelRest);
      if (delta === 0) return;
      wheelRest -= delta;
      tell({ kind: 'wheel', buttons: held(viewBits(event.buttons)), ...where(event), delta: clamp(delta, -32767, 32767), ...keys(event, asRight) });
    };
    /** What the page would make of a press of the view's (a menu, a click) is not made. */
    const quiet = (event: MouseEvent) => {
      if (taken === null) return;
      if (clicking || pressed !== 0 || contact !== null || (over(event) && !pageHolds(event))) keep(event, event.type === 'contextmenu');
    };

    // On the window, as they are first dispatched, so that what the view takes reaches no one of
    // the page: React hears them at the root, after the window. Only while the view takes the
    // pointer, so that the page scrolls without waiting for a listener of the wheel otherwise.
    const listened: [string, EventListener, AddEventListenerOptions][] = [
      ['pointerdown', pointerDown as EventListener, { capture: true }],
      ['pointermove', pointerMove as EventListener, { capture: true }],
      ['pointerup', pointerUp as EventListener, { capture: true }],
      ['pointercancel', pointerCancel as EventListener, { capture: true }],
      ['mousedown', mouseDown as EventListener, { capture: true }],
      ['mousemove', mouseMove as EventListener, { capture: true }],
      ['mouseup', mouseUp as EventListener, { capture: true }],
      ['wheel', wheel as EventListener, { capture: true, passive: false }],
      ['contextmenu', quiet as EventListener, { capture: true }],
      ['click', quiet as EventListener, { capture: true }],
      ['auxclick', quiet as EventListener, { capture: true }],
      ['dblclick', quiet as EventListener, { capture: true }],
    ];
    let listening = false;
    const listen = (on: boolean) => {
      if (on === listening) return;
      listening = on;
      for (const [type, listener, options] of listened) {
        if (on) window.addEventListener(type, listener, options);
        else window.removeEventListener(type, listener, options);
      }
      if (on) element.addEventListener('pointerleave', pointerLeave);
      else element.removeEventListener('pointerleave', pointerLeave);
      if (on) element.addEventListener('lostpointercapture', lostCapture as EventListener);
      else element.removeEventListener('lostpointercapture', lostCapture as EventListener);
    };

    /** The view takes the pointer, with another cursor, or no longer does: what this viewer held of it is let go. */
    const follow = () => {
      const now = known.now[monitor];
      if (now?.session === taken?.session && now?.cursor === taken?.cursor) return;
      taken = now;
      element.style.cursor = now ? CURSORS[now.cursor] : '';
      element.style.touchAction = now ? 'none' : '';
      if (now === null) {
        pressed = 0;
        asRight = false;
        contact = null;
        waiting = [];
        wheelRest = 0;
        releasing = false;
        clicking = false;
        letCaptureGo();
        listen(false);
      } else {
        // The kind of the pointer is heard anew: a pen may have come meanwhile.
        if (!listening) lastType = 'mouse';
        listen(true);
        flush();
      }
    };
    known.listeners.add(follow);
    follow();

    return () => {
      // A drag that the viewer can no longer follow (it is gone, or no longer shown) ends where
      // it was, after what waited to be told.
      if (taken !== null && !refused && (pressed !== 0 || contact !== null)) {
        const events: ViewInputEvent[] = [...waiting.slice(1 - INPUT_MOST), { kind: 'cancel', buttons: [], ...last, ...NO_KEYS }];
        callEngine(bridge, 'view.input', { monitor, events }, { expectedSession: taken.session }).catch(() => {});
      }
      ended = true;
      known.listeners.delete(follow);
      listen(false);
      if (clicked !== null) clearTimeout(clicked);
      letCaptureGo();
      element.style.cursor = '';
      element.style.touchAction = '';
    };
  }, [active, bridge, viewer, monitor]);
}
