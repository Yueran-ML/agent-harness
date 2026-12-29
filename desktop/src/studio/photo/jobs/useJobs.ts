import { useCallback, useEffect, useRef } from 'react';
import { pageState, usePageState } from '../../pageState';
import type { EngineBridge } from '../../../bridge';
import { callEngine } from '../../engine';
import type { PhotoJobFinished, PhotoJobOutcome, PhotoJobProgress, PhotoJobResult, PhotoJobSpec } from '../../photoEngine';

/** A job on a photo as the page shows it: what it is of, its stage and how far it has come, and how it ended. */
export interface PhotoJob {
  job: string;
  /** The photo and the kind, once the engine has told them (or the page asked for it). */
  photo: string | null;
  kind: string | null;
  /** The stage it is in (`queued` first) and how far it has come, 0..1. */
  stage: string;
  share: number;
  ahead?: number;
  running?: PhotoJobProgress['running'];
  /** How it ended; null while it runs. */
  outcome: PhotoJobOutcome | null;
  reason?: string;
  message?: string;
  result?: PhotoJobResult;
  revision?: number;
  /** Whether it was asked to stop, and has not ended yet. */
  cancelling: boolean;
}

/** The jobs on photos of the page (see {@link useJobs}). */
export interface PhotoJobs {
  /** Those running, in the order they were first heard of, and the last that ended, until they are put away. */
  jobs: readonly PhotoJob[];
  /** Ask the engine for a job on a photo (`photo.job`): its id, or null where it was refused (and said so). */
  start: (photo: string, job: PhotoJobSpec, given?: { name?: string; revision?: number }) => Promise<string | null>;
  /** A job that a tool started, named by `photo.tool.state` `job`: shown before its first news. */
  adopt: (job: string) => void;
  /** Stop a job (`photo.job.cancel`): it ends as cancelled. */
  cancel: (job: string) => void;
  /** Put away a job that has ended. */
  dismiss: (job: string) => void;
}

/** How many jobs that have ended the page goes on showing: the latest. */
export const MOST_ENDED = 3;

/** A job heard of before anything is known of it. */
function heardOf(job: string): PhotoJob {
  return { job, photo: null, kind: null, stage: 'queued', share: 0, outcome: null, cancelling: false };
}

/** The jobs shown: every one that runs, and the latest `MOST_ENDED` of those that have ended. */
function kept(jobs: readonly PhotoJob[]): PhotoJob[] {
  const ended = jobs.filter(each => each.outcome !== null);
  const dropped = new Set(ended.slice(0, Math.max(0, ended.length - MOST_ENDED)).map(each => each.job));
  return jobs.filter(each => !dropped.has(each.job));
}

/** A share told by the engine, within 0 and 1 (0 where it is no number). */
function shareOf(share: unknown): number {
  return typeof share === 'number' && Number.isFinite(share) ? Math.min(1, Math.max(0, share)) : 0;
}

/**
 * The jobs on photos that this connection asked for (PROTOCOL.md, "Jobs on photos"): asked by `photo.job`, by a tool (named by
 * `photo.tool.state` `job`), or by another part of the page; each told by `photo.job.progress` and ended by `photo.job.finished`,
 * which the engine tells only to the connection that asked, so that every job heard of is the page's. A job heard of before its
 * answer, or ended before its first news, is shown all the same. News of the engine of another session is not the page's.
 */
export function useJobs({ bridge, session, onFinished, onFailure, enabled = true }: {
  enabled?: boolean;
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  /** A job ended, as the engine told it: the page may act on its outcome (a missing model opens the panel of the models). */
  onFinished?: (finished: PhotoJobFinished) => void;
  /** Say that the engine refused a job or its cancelling. */
  onFailure: (failure: unknown) => void;
}): PhotoJobs {
  const [jobs, setJobs] = usePageState<PhotoJob[]>(pageState(bridge, session, 'photo-jobs'), 'jobs', []);
  const now = useRef({ bridge, session, onFinished, onFailure });
  now.current = { bridge, session, onFinished, onFailure };

  /** Change the job `job`, heard of now where it was not. */
  const heard = useCallback((job: string, change: (old: PhotoJob) => PhotoJob) => {
    setJobs((old) => {
      const at = old.findIndex(each => each.job === job);
      const next = change(at < 0 ? heardOf(job) : old[at]);
      return kept(at < 0 ? [...old, next] : old.map((each, place) => (place === at ? next : each)));
    });
  }, []);

  useEffect(() => !enabled ? undefined : bridge.onEvent((event) => {
    if (event.kind === 'exited' && event.session === now.current.session) {
      setJobs(old => old.map(job => job.outcome !== null ? job : { ...job, outcome: 'failed', reason: 'disconnected', cancelling: false }));
      return;
    }
    if (event.kind !== 'notification' || event.session !== now.current.session) return;
    if (event.method === 'photo.job.progress') {
      const told = event.params as PhotoJobProgress | null;
      if (told === null || typeof told !== 'object' || typeof told.job !== 'string') return;
      // News that comes after the end, out of its order, changes nothing.
      heard(told.job, old => (old.outcome !== null ? old : {
        ...old, photo: told.photo ?? old.photo, kind: told.kind ?? old.kind, stage: typeof told.stage === 'string' ? told.stage : old.stage,
        share: shareOf(told.share), ahead: told.ahead, running: told.running,
      }));
    } else if (event.method === 'photo.job.finished') {
      const told = event.params as PhotoJobFinished | null;
      if (told === null || typeof told !== 'object' || typeof told.job !== 'string') return;
      heard(told.job, old => ({
        ...old, photo: told.photo ?? old.photo, kind: told.kind ?? old.kind, outcome: told.outcome,
        share: told.outcome === 'done' ? 1 : old.share, reason: told.reason, message: told.message, result: told.result,
        revision: told.revision, cancelling: false,
      }));
      now.current.onFinished?.(told);
    }
  }), [bridge, heard, enabled]);

  const start = useCallback(async (photo: string, job: PhotoJobSpec, given: { name?: string; revision?: number } = {}) => {
    const at = now.current;
    try {
      const answer = await callEngine(at.bridge, 'photo.job', { photo, job, ...given }, { expectedSession: at.session });
      if (typeof answer?.job !== 'string') return null;
      heard(answer.job, old => ({ ...old, photo: old.photo ?? photo, kind: old.kind ?? job.kind }));
      return answer.job;
    } catch (failure) {
      now.current.onFailure(failure);
      return null;
    }
  }, [heard]);

  const adopt = useCallback((job: string) => { heard(job, old => old); }, [heard]);

  const cancel = useCallback((job: string) => {
    const at = now.current;
    heard(job, old => (old.outcome === null ? { ...old, cancelling: true } : old));
    callEngine(at.bridge, 'photo.job.cancel', { job }, { expectedSession: at.session }).catch((failure: unknown) => {
      heard(job, old => ({ ...old, cancelling: false }));
      now.current.onFailure(failure);
    });
  }, [heard]);

  const dismiss = useCallback((job: string) => {
    setJobs(old => old.filter(each => each.job !== job || each.outcome === null));
  }, []);

  return { jobs, start, adopt, cancel, dismiss };
}
