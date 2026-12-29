/**
 * Whether the user is at the studio, as the engine is told of it (`app.presence`, PROTOCOL.md,
 * "Render cache"; plan of phase 6, Q34). The engine makes proxies and fills the render cache of
 * itself only while the window of the studio is in front, the user did something in it in the
 * last 3 minutes and nothing in the last 5 seconds, and the work is not paused; it cannot see
 * any of that, and takes the user to be gone when it is told nothing for a minute.
 *
 * So the page tells it every 2 seconds, and at once when the window comes to the front or leaves
 * it and when the user does something after a quiet moment: whether the window is in front (it
 * has the focus and is shown), and how long it has been since the last pointer, key or wheel
 * event in it. What this computer keeps to (`settings/cacheMachine.ts`) is told as the engine is
 * opened.
 */
import { useEffect } from 'react';
import type { EngineBridge } from '../bridge';
import { callEngine } from './engine';
import { storedCacheMachine, tellMachine } from './settings/cacheMachine';

/** How often the engine is told, in milliseconds. */
export const TELL_EVERY_MS = 2000;

/** An input after this long without one is told at once, in milliseconds. */
export const QUIET_MS = 1000;

/** What is told: whether the window is in front, and for how long the user has done nothing. */
export interface Seen { front: boolean; idle_ms: number }

/** What is told at `now` of a window whose last input was at `lastInput` (both of `performance.now()`). */
export function seenAt(now: number, lastInput: number, page: Pick<Document, 'hasFocus' | 'visibilityState'>): Seen {
  return { front: page.visibilityState === 'visible' && page.hasFocus(), idle_ms: Math.max(0, Math.round(now - lastInput)) };
}

/** The events that are the user doing something in the window. */
const INPUTS = ['pointerdown', 'pointermove', 'keydown', 'wheel'] as const;

/** Tell the engine of `session` whether the user is there, for as long as the session is open. */
export function usePresence(bridge: Pick<EngineBridge, 'call'> & Partial<Pick<EngineBridge, 'onEvent'>>, session: number | null): void {
  useEffect(() => {
    if (session === null) return undefined;
    let lastInput = performance.now();
    const tell = () => {
      // An engine that does not know the method (an older one, the stand-in of the browser) is told nothing more.
      void callEngine(bridge, 'app.presence', { ...seenAt(performance.now(), lastInput, document) }).catch(() => {});
    };
    const input = () => {
      const now = performance.now();
      const afterQuiet = now - lastInput > QUIET_MS;
      lastInput = now;
      if (afterQuiet) tell();
    };
    const stop = bridge.onEvent?.(event => {
      if (event.kind === 'notification' && event.session === session && event.method === 'view.pointer') input();
    });
    void tellMachine(bridge, storedCacheMachine()).catch(() => {});
    tell();
    const timer = window.setInterval(tell, TELL_EVERY_MS);
    for (const name of INPUTS) window.addEventListener(name, input, { capture: true, passive: true });
    window.addEventListener('focus', tell);
    window.addEventListener('blur', tell);
    document.addEventListener('visibilitychange', tell);
    return () => {
      stop?.();
      window.clearInterval(timer);
      for (const name of INPUTS) window.removeEventListener(name, input, { capture: true });
      window.removeEventListener('focus', tell);
      window.removeEventListener('blur', tell);
      document.removeEventListener('visibilitychange', tell);
    };
  }, [bridge, session]);
}
