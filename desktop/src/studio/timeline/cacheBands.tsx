import { memo, useCallback, useEffect, useRef, useState } from 'react';
import { X } from 'lucide-react';
import type { EngineBridge } from '../../bridge';
import { useWords } from '../../app/locale';
import type { CacheText } from '../../messages/cache';
import { callEngine, type CacheBands, type CacheJob, type CacheRun } from '../engine';
import { HEADER_WIDTH } from './geometry';

/**
 * The render cache on the timeline, as DaVinci Resolve shows it (Reference Manual 20, p. 202):
 * two thin bands under the ruler, blue over the frames that are cached and red over those that
 * the cache wants and lacks, as the engine tells them (`cache.changed`); and a render of the
 * cache asked for (`cache.render`), with how far it is and a button that stops it
 * (`cache.progress`, `cache.cancel`).
 */

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);

/** The runs of `value`, where it is a list of them as the engine tells them; none of anything else. */
function runsOf(value: unknown): CacheRun[] | null {
  if (!Array.isArray(value)) return null;
  const runs: CacheRun[] = [];
  for (const run of value) {
    if (!isRecord(run) || typeof run.from !== 'number' || typeof run.to !== 'number' || typeof run.cached !== 'boolean') return null;
    runs.push({ from: run.from, to: run.to, cached: run.cached });
  }
  return runs;
}

/** The bands that `value` is, where it is them as the engine tells them. */
export function bandsOf(value: unknown): CacheBands | null {
  if (!isRecord(value) || typeof value.timeline !== 'string' || typeof value.revision !== 'number') return null;
  const clip = runsOf(value.clip);
  const span = runsOf(value.span);
  return clip && span ? { timeline: value.timeline, revision: value.revision, clip, span } : null;
}

/** The job that `value` is, where it is one as the engine tells it. */
export function jobOf(value: unknown): CacheJob | null {
  if (!isRecord(value) || typeof value.job !== 'string' || typeof value.done !== 'number') return null;
  const states: CacheJob['state'][] = ['running', 'paused', 'done', 'cancelled', 'failed'];
  const state = states.find(each => each === value.state);
  if (!state) return null;
  return {
    job: value.job, state, done: value.done,
    ...(typeof value.failed === 'number' && { failed: value.failed }),
    total: typeof value.total === 'number' ? value.total : null,
    message: typeof value.message === 'string' ? value.message : null,
  };
}

/** The runs of `runs` that lie in the frames from `from` to the one before `to`, cut to them. */
export function runsIn(runs: readonly CacheRun[], from: number, to: number): CacheRun[] {
  return runs.filter(run => run.to > from && run.from < to)
    .map(run => ({ from: Math.max(run.from, from), to: Math.min(run.to, to), cached: run.cached }));
}

/**
 * The bands of the render cache of the timeline `timeline`: asked for when the engine opens, then
 * as the engine tells them. None of another timeline than the one that the engine tells of.
 */
export function useCacheBands(bridge: Pick<EngineBridge, 'call' | 'onEvent'>, session: number, timeline: string | null): CacheBands | null {
  const [bands, setBands] = useState<CacheBands | null>(null);
  useEffect(() => {
    let live = true;
    const ask = () => {
      callEngine(bridge, 'cache.bands').then(answer => { if (live) setBands(bandsOf(answer)); }, () => {});
    };
    ask();
    const stop = bridge.onEvent(event => {
      if (event.kind === 'notification' && event.method === 'cache.changed') {
        const told = bandsOf(event.params);
        if (told) setBands(told);
      } else if (event.kind === 'opened') ask();
    });
    return () => { live = false; stop(); };
  }, [bridge, session]);
  return bands !== null && bands.timeline === timeline ? bands : null;
}

/** The two bands under the ruler, of the frames from `from` to `to` that are drawn: the one after every layer above that of the clips. */
export const CacheBandsView = memo(function CacheBandsView({ bands, scale, from, to }: {
  bands: CacheBands | null; scale: number; from: number; to: number;
}) {
  const said = useWords().label.studio.cache;
  if (!bands) return null;
  const band = (runs: readonly CacheRun[], which: 'span' | 'clip', label: string) => runs.length === 0 ? null
    : <div className="timeline-cache-band" data-band={which} role="img" aria-label={label} data-test={`cache-band-${which}`}>
      {runsIn(runs, from, to).map(run => <span key={run.from} className="timeline-cache-run" data-cached={run.cached}
        title={run.cached ? said['Cached'] : said['Not cached yet']}
        style={{ left: HEADER_WIDTH + run.from * scale, width: Math.max(1, (run.to - run.from) * scale) }} />)}
    </div>;
  return <>
    {band(bands.span, 'span', said['Render cache after every layer'])}
    {band(bands.clip, 'clip', said['Render cache of the clips'])}
  </>;
});

/**
 * What a render of the cache asks of the engine (`cache.render`): the pictures of these clips, of the frames from `from` to the one before
 * `to`, or both; with `span`, the frames from `from` to the one before `to` as the timeline shows them once every layer is on them.
 */
export type CacheAsk = { clips?: string[]; from?: number; to?: number; span?: boolean };

/** The In and the Out of the timeline, the Out the frame after the last. */
type InOut = { in: number | null; out: number | null };

/**
 * Render Sequence Cache (PROTOCOL.md, "Render cache"): the frames between the In and the Out, from the In to the end or from the start to the
 * Out where only one is set, or the whole timeline where neither is, cached as the timeline shows them once every layer is on them. None where
 * the Out is not after the In.
 */
export function sequenceAsk({ in: from, out: to }: InOut): CacheAsk | null {
  if (from !== null && to !== null && to <= from) return null;
  return { span: true, ...(from === null ? {} : { from }), ...(to === null ? {} : { to }) };
}

/** What Render Sequence Cache is called: between In and Out where either is set, else of the whole timeline. */
export function sequenceLabel({ in: from, out: to }: InOut): CacheText {
  return from !== null || to !== null ? 'Render Sequence Cache Between In and Out' : 'Render Sequence Cache for the Whole Timeline';
}

/** A render of the cache asked for: what is asked of the engine, and how far the last one is. */
export interface CacheRendering {
  /** The render asked for last, as the engine last told it; none once it is put away. */
  job: CacheJob | null;
  /** Ask for a render of the cache of these clips, or of these frames, or of the spans of these frames. */
  render: (asked: CacheAsk) => Promise<void>;
  /** Stop the render that runs. */
  cancel: () => void;
  /** Put away a render that ended. */
  dismiss: () => void;
}

/** The render of the cache asked for from this page, as the engine tells it (`cache.progress`). */
export function useCacheRendering(bridge: Pick<EngineBridge, 'call' | 'onEvent'>, session: number): CacheRendering {
  const [job, setJob] = useState<CacheJob | null>(null);
  const now = useRef<CacheJob | null>(null);
  now.current = job;
  useEffect(() => {
    setJob(null);
    return bridge.onEvent(event => {
      if (event.kind !== 'notification' || event.method !== 'cache.progress') return;
      const told = jobOf(event.params);
      if (told) setJob(old => (old === null || old.job === told.job ? told : old));
    });
  }, [bridge, session]);
  const render = useCallback(async (asked: CacheAsk) => {
    const started = jobOf(await callEngine(bridge, 'cache.render', asked));
    if (started) setJob(started);
  }, [bridge]);
  const cancel = useCallback(() => {
    const running = now.current;
    if (!running) return;
    callEngine(bridge, 'cache.cancel', { job: running.job }).then(told => { const stopped = jobOf(told); if (stopped) setJob(stopped); }, () => {});
  }, [bridge]);
  const dismiss = useCallback(() => setJob(null), []);
  return { job, render, cancel, dismiss };
}

/** How far the render of the cache asked for is, and what stops it or puts it away. */
export const CacheJobBar = memo(function CacheJobBar({ rendering }: { rendering: CacheRendering }) {
  const words = useWords();
  const said = words.label.studio.cache;
  const { job } = rendering;
  if (!job || job.state === 'cancelled') return null;
  const ended = job.state === 'done' || job.state === 'failed';
  const what = job.state === 'paused' ? said['Waiting for the studio to come to the front']
    : job.state === 'done' ? said['Render cache completed']
      : job.state === 'failed' ? said['Render cache could not be rendered'] : said['Rendering cache'];
  const count = job.total === null ? `${job.done}` : `${job.done} / ${job.total}`;
  return <div className="timeline-cache-job" role="status" data-state={job.state} data-test="cache-job">
    <span>{what}</span>
    {!!job.failed && <span>{said['Frames not cached']} · {job.failed}</span>}
    {job.message && <span role="alert">{job.message === 'the render cache is full'
      ? said['The cache is full'] + ' · ' + words.label.studio.cache['Render Cache'] : job.message}</span>}
    {job.state !== 'failed' && <span className="timeline-cache-count">{count}</span>}
    {job.total !== null && job.total > 0 && <progress max={job.total} value={job.done} />}
    {ended
      ? <button type="button" className="icon-btn" aria-label={words.label.close} onClick={rendering.dismiss}><X size={14} /></button>
      : <button type="button" className="btn" onClick={rendering.cancel} data-test="cache-job-stop">{said['Stop rendering cache']}</button>}
  </div>;
});
