/**
 * What this computer keeps to for the caches of every project (PROTOCOL.md, "Render cache"; plan
 * of phase 6, Q34 and Q37): whether work done unasked is paused, the room of a project and what is
 * kept free on its disk. They are of the computer, not of the project, so they are kept here and
 * told to each engine as it is opened, as Display HDR On Viewers If Available is
 * (`viewerDisplay.ts`).
 */
import type { EngineBridge } from '../../bridge';
import { callEngine, type CacheStatus } from '../engine';

const KEY = 'columbina-studio-cache-machine';

/** A gibibyte, the unit that the room is set in. */
export const GIB = 1024 * 1024 * 1024;

/** What this computer keeps to. */
export interface CacheMachine {
  /** Whether work done unasked is paused. */
  paused: boolean;
  /** The room of a project, in GiB. */
  projectGib: number;
  /** What is kept free on the disk of a project, in GiB. */
  freeGib: number;
}

/** The room of a project and what is kept free unless they are set: 100 and 20 GiB. */
export const DEFAULT_MACHINE: CacheMachine = { paused: false, projectGib: 100, freeGib: 20 };

/** The least room of a project, and the most that may be kept free, in GiB, as the engine takes them. */
export const LEAST_PROJECT_GIB = 1;
export const MOST_FREE_GIB = 1024;

/** A number of GiB that may be set, or null. */
function gib(value: unknown, least: number, most: number): number | null {
  return typeof value === 'number' && Number.isFinite(value) && value >= least && value <= most ? value : null;
}

/** What is kept, each setting that is not there or not usable as its default. */
export function storedCacheMachine(): CacheMachine {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (kept === null || typeof kept !== 'object') return DEFAULT_MACHINE;
    const read = kept as Partial<Record<keyof CacheMachine, unknown>>;
    return {
      paused: read.paused === true,
      projectGib: gib(read.projectGib, LEAST_PROJECT_GIB, Number.MAX_SAFE_INTEGER / GIB) ?? DEFAULT_MACHINE.projectGib,
      freeGib: gib(read.freeGib, 0, MOST_FREE_GIB) ?? DEFAULT_MACHINE.freeGib,
    };
  } catch {
    return DEFAULT_MACHINE;
  }
}

/** Keep `machine`; without storage it holds while the page lives. */
export function storeCacheMachine(machine: CacheMachine): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(machine));
  } catch {
    // Nothing to do: the engine was told.
  }
}

/** The params of `cache.budget` for `machine`. */
export function budgetParams(machine: CacheMachine): { project_bytes: number; free_bytes: number } {
  return { project_bytes: Math.round(machine.projectGib * GIB), free_bytes: Math.round(machine.freeGib * GIB) };
}

/** Tell an engine what this computer keeps to: as it is opened, and when a setting changes. */
export async function tellMachine(bridge: Pick<EngineBridge, 'call'>, machine: CacheMachine): Promise<CacheStatus> {
  await callEngine(bridge, 'background.pause', { paused: machine.paused });
  return callEngine(bridge, 'cache.budget', budgetParams(machine));
}
