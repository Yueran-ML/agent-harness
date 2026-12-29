import { useCallback, useEffect, useRef, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import { EngineError, callEngine, type SyncAnalysis } from '../engine';

/** How far a sync by sound is: the files whose sound was read and the pairs matched, of all. */
export interface SyncProgress { read: number; files: number; matched: number; pairs: number }

/** How a sync ended: what the method made (its answer, or what its job told as done), or that it was canceled. */
export type SyncEnded = { cancelled: true } | { cancelled: false; made: Record<string, unknown> };

/** The methods that sync media, which the engine runs as a job where they read sound. */
export type SyncMethod = 'multicam.create' | 'timeline.auto_align' | 'media.auto_sync_audio';

/** What follows the job of this page, if one runs. */
interface Following {
  job: string | null;
  /** Ends of jobs told before the engine answered which job is this page's. */
  early: Map<string, SyncAnalysis>;
  settle: ((ended: SyncAnalysis) => void) | null;
}

/**
 * A sync of media that the engine may run as a job (PROTOCOL.md, "Sync by sound as a job"): `run` calls the method, and where it
 * answers a job, follows the job's `sync.analysis` until it ends, `progress` telling how far it is meanwhile. `cancel` stops it
 * before anything is made, and a job of a page that goes away is cancelled. A job that failed is thrown as an error with the
 * engine's message.
 */
export function useSyncJob(bridge: Pick<EngineBridge, 'call' | 'onEvent'>, session: number) {
  const [progress, setProgress] = useState<SyncProgress | null>(null);
  const now = useRef<Following>({ job: null, early: new Map(), settle: null });

  useEffect(() => {
    const current = now.current;
    const interrupt = () => {
      current.settle?.({ state: 'failed', job: current.job ?? '', message: 'The engine connection ended.' });
    };
    // As the meters' analyses: a bridge of a test may tell nothing.
    const off = bridge.onEvent?.(event => {
      if (event.kind === 'exited' && event.session === session) { interrupt(); return; }
      if (event.kind !== 'notification' || event.session !== session || event.method !== 'sync.analysis') return;
      const told = event.params as SyncAnalysis;
      if (current.job !== told.job) {
        if (current.job === null && current.settle !== null && told.state !== 'running') current.early.set(told.job, told);
        return;
      }
      if (told.state === 'running') setProgress({ read: told.read, files: told.files, matched: told.matched, pairs: told.pairs });
      else current.settle?.(told);
    });
    return () => {
      off?.();
      interrupt();
      const job = current.job;
      if (job !== null) void callEngine(bridge, 'sync.cancel', { job }, { expectedSession: session }).catch(() => {});
    };
  }, [bridge, session]);

  const run = useCallback(async (method: SyncMethod, params: Record<string, unknown>): Promise<SyncEnded> => {
    const current = now.current;
    current.early.clear();
    const ended = new Promise<SyncAnalysis>(resolve => { current.settle = resolve; });
    let answer: unknown;
    try {
      answer = await callEngine(bridge, method, params, { expectedSession: session });
    } catch (failure) {
      current.settle = null;
      throw failure;
    }
    const job = (answer as { job?: unknown }).job;
    if (typeof job !== 'string') {
      current.settle = null;
      return { cancelled: false, made: answer as Record<string, unknown> };
    }
    current.job = job;
    setProgress({ read: 0, files: 0, matched: 0, pairs: 0 });
    const early = current.early.get(job);
    if (early !== undefined) current.settle?.(early);
    const told = await ended;
    current.job = null;
    current.settle = null;
    current.early.clear();
    setProgress(null);
    if (told.state === 'cancelled') return { cancelled: true };
    if (told.state === 'failed') throw new EngineError({ code: null, message: told.message, data: told.unsynced ? { unsynced: told.unsynced } : told.refused?.data });
    return { cancelled: false, made: told as unknown as Record<string, unknown> };
  }, [bridge, session]);

  const cancel = useCallback(() => {
    const job = now.current.job;
    if (job !== null) void callEngine(bridge, 'sync.cancel', { job }, { expectedSession: session }).catch(() => {});
  }, [bridge, session]);

  return { progress, run, cancel };
}
