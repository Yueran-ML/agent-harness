/**
 * Whether the engine reads ProRes RAW (PROTOCOL.md, "Camera raw"; the author's answer of the plan of
 * phase 6: ProRes RAW through FFmpeg's decoder, with a switch that turns it off, on by default).
 * Switched off, the engine refuses its files and tells its media unavailable, as it does those of a
 * plugin that is not installed. The engine keeps the switch only while it runs (`raw.configure`); the
 * choice is a preference of this computer, not of the project, so it is kept here and sent again each
 * time an engine is opened, as the switch of the sidecars is (`rawSidecars.ts`).
 */
import { useCallback, useSyncExternalStore } from 'react';
import type { EngineBridge } from '../bridge';
import { callEngine } from './engine';

const KEY = 'columbina-studio-raw-prores';

/** The choice kept: read, unless the user turned it off. */
export function storedRawProRes(): boolean {
  try {
    return localStorage.getItem(KEY) !== 'false';
  } catch {
    return true;
  }
}

/** The choice for one engine: sent at each `opened`, and when it is changed. */
export class RawProRes {
  private on = storedRawProRes();
  private readonly listeners = new Set<() => void>();

  constructor(private readonly bridge: Pick<EngineBridge, 'call' | 'onEvent'>) {
    bridge.onEvent((event) => { if (event.kind === 'opened') void this.send(); });
  }

  subscribe = (listener: () => void) => { this.listeners.add(listener); return () => { this.listeners.delete(listener); }; };
  getSnapshot = () => this.on;

  /** Have ProRes RAW read or not, now and by the engines opened after: settled once the engine has it. */
  set(on: boolean): Promise<void> {
    try {
      localStorage.setItem(KEY, String(on));
    } catch {
      // Without storage the choice holds while the page lives.
    }
    this.on = on;
    for (const listener of [...this.listeners]) listener();
    return this.send();
  }

  private send(): Promise<void> {
    // An engine that does not know the switch reads ProRes RAW as it can: nothing is said of it.
    return callEngine(this.bridge, 'raw.configure', { prores_raw: this.on }).then(() => {}, () => {});
  }
}

const made = new WeakMap<object, RawProRes>();
/** The choice for the engine the bridge reaches: made, and listening for it to open, the first time it is asked for. */
export function rawProResOf(bridge: Pick<EngineBridge, 'call' | 'onEvent'>): RawProRes {
  let proRes = made.get(bridge);
  if (!proRes) { proRes = new RawProRes(bridge); made.set(bridge, proRes); }
  return proRes;
}

/** The choice, drawn again as it changes, and what changes it. */
export function useRawProRes(bridge: Pick<EngineBridge, 'call' | 'onEvent'>): { on: boolean; set: (on: boolean) => Promise<void> } {
  const proRes = rawProResOf(bridge);
  const on = useSyncExternalStore(proRes.subscribe, proRes.getSnapshot, proRes.getSnapshot);
  const set = useCallback((next: boolean) => proRes.set(next), [proRes]);
  return { on, set };
}
