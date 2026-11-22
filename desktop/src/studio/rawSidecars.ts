/**
 * Whether the engine writes the sidecars of camera raw beside their files as the settings of media
 * change (PROTOCOL.md, "Camera raw"; the author's answer Q31 of the plan of phase 6: on, with a
 * switch in the settings). The engine keeps the switch only while it runs (`raw.configure`), and
 * writes until told otherwise; the choice is a preference of this computer, not of the project, so
 * it is kept here and sent again each time an engine is opened, as Display HDR On Viewers If
 * Available is (`viewerDisplay.ts`).
 */
import { useCallback, useSyncExternalStore } from 'react';
import type { EngineBridge } from '../bridge';
import { callEngine } from './engine';

const KEY = 'columbina-studio-raw-sidecars';

/** The choice kept: written, unless the user turned it off. */
export function storedRawSidecars(): boolean {
  try {
    return localStorage.getItem(KEY) !== 'false';
  } catch {
    return true;
  }
}

/** The choice for one engine: sent at each `opened`, and when it is changed. */
export class RawSidecars {
  private on = storedRawSidecars();
  private readonly listeners = new Set<() => void>();

  constructor(private readonly bridge: Pick<EngineBridge, 'call' | 'onEvent'>) {
    bridge.onEvent((event) => { if (event.kind === 'opened') this.send(); });
  }

  subscribe = (listener: () => void) => { this.listeners.add(listener); return () => { this.listeners.delete(listener); }; };
  getSnapshot = () => this.on;

  /** Have the sidecars written or not, now and by the engines opened after. */
  set(on: boolean): void {
    try {
      localStorage.setItem(KEY, String(on));
    } catch {
      // Without storage the choice holds while the page lives.
    }
    this.on = on;
    for (const listener of [...this.listeners]) listener();
    this.send();
  }

  private send(): void {
    // An engine that does not know the method (an older one, the replay of a browser) writes no sidecars: nothing is said of it.
    callEngine(this.bridge, 'raw.configure', { sidecars: this.on }).catch(() => {});
  }
}

const made = new WeakMap<object, RawSidecars>();
/** The choice for the engine the bridge reaches: made, and listening for it to open, the first time it is asked for. */
export function rawSidecarsOf(bridge: Pick<EngineBridge, 'call' | 'onEvent'>): RawSidecars {
  let sidecars = made.get(bridge);
  if (!sidecars) { sidecars = new RawSidecars(bridge); made.set(bridge, sidecars); }
  return sidecars;
}

/** The choice, drawn again as it changes, and what changes it. */
export function useRawSidecars(bridge: Pick<EngineBridge, 'call' | 'onEvent'>): { on: boolean; set: (on: boolean) => void } {
  const sidecars = rawSidecarsOf(bridge);
  const on = useSyncExternalStore(sidecars.subscribe, sidecars.getSnapshot, sidecars.getSnapshot);
  const set = useCallback((next: boolean) => sidecars.set(next), [sidecars]);
  return { on, set };
}
