/**
 * What the Scene Detect window and the dialog of Detect Scene Cuts follow (spec of the video AI round, §7.1, §13.1, §17.1 and §17.2):
 * the job that each asked among the jobs of the project (`ctx.jobs`, told to every connection, so that one asked by the agent is seen
 * too), the probabilities of the scene series of media as the engine holds them and as a job makes more of them, and whether the
 * model of scene cuts is installed (`ai.models`, asked once a window and again when what is installed changes).
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import type { AiContext } from '../ai/context';
import { subjectMedia, type VideoJob } from '../ai/useVideoJobs';
import { callEngine } from '../engine';
import type { SceneMethod, VideoJobAsk } from '../videoAiEngine';
import { joinRuns, runsMinus, withValues, type Probabilities, type Run } from './model';
import { readProbabilities, seriesHeld, type ReadValues, type SceneBridge } from './rpc';

/** The model that finds scene cuts (the registry's id): the classic method finds them where it is not installed. */
export const SCENE_MODEL = 'transnetv2';

/** The states of a model of `ai.models` that is in place and can be run. */
const PRESENT: ReadonlySet<string> = new Set(['installed', 'imported']);

/**
 * Whether a model is installed, by what `ai.models` answers: asked once, and again each time the engine says that what is installed
 * changed (`ai.changed`); null before it answers, or where it was refused.
 */
export function useModelInstalled(ctx: AiContext, model: string): boolean | null {
  const [installed, setInstalled] = useState<boolean | null>(null);
  const [changes, setChanges] = useState(0);
  const { bridge, session } = ctx;
  useEffect(() => bridge.onEvent((event) => {
    if (event.kind === 'notification' && event.session === session && event.method === 'ai.changed') setChanges(count => count + 1);
  }), [bridge, session]);
  useEffect(() => {
    let live = true;
    callEngine(bridge, 'ai.models', {}, { expectedSession: session }).then((listed) => {
      if (!live) return;
      const entry = Array.isArray(listed?.models) ? listed.models.find(each => each.id === model) : undefined;
      setInstalled(entry !== undefined && PRESENT.has(entry.state));
    }, () => { if (live) setInstalled(null); });
    return () => { live = false; };
  }, [bridge, session, model, changes]);
  return installed;
}

/** The job that a window asked, and how it goes and ends. */
export interface AskedJob {
  /** Its id, once the engine named it; none before, or where it was refused. */
  id: string | null;
  /** How it goes or how it ended, as the jobs of the project tell it; kept once they let it go. */
  job: VideoJob | null;
  /** Whether it is being asked, or waits or runs. */
  running: boolean;
  /** Ask a job through `ctx.jobs`, which shows it in the job bar too: its id, or null where it was refused (and said so). */
  ask: (job: VideoJobAsk) => Promise<string | null>;
  /** Stop it: it ends as cancelled. */
  cancel: () => void;
}

/**
 * The job that a window asks, read among the jobs of the project that `ctx.jobs` follows: one that ends before the engine's answer
 * names it is found there as it ended, and what was told last of it is kept once they let it go.
 */
export function useAskedJob(ctx: AiContext): AskedJob {
  const [id, setId] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const kept = useRef<VideoJob | null>(null);
  const now = useRef(ctx);
  now.current = ctx;
  const listed = id === null ? null : ctx.jobs.jobs.find(each => each.job === id) ?? null;
  const job = listed ?? (kept.current !== null && kept.current.job === id ? kept.current : null);

  useEffect(() => {
    if (listed !== null) kept.current = listed;
  }, [listed]);

  // The jobs of another session are not this window's.
  const { session } = ctx;
  useEffect(() => {
    kept.current = null;
    setId(null);
    setAsking(false);
  }, [session]);

  const ask = useCallback(async (wanted: VideoJobAsk): Promise<string | null> => {
    const at = now.current;
    kept.current = null;
    setId(null);
    setAsking(true);
    let named: string | null = null;
    try {
      named = await at.jobs.ask(wanted);
    } catch {
      named = null;
    }
    setAsking(false);
    // An answer of the engine of a session that is no longer open names no job of this one.
    if (now.current.session !== at.session) return null;
    setId(named);
    return named;
  }, []);

  const cancel = useCallback(() => {
    if (id !== null) now.current.jobs.cancel(id);
  }, [id]);

  const running = asking || (id !== null && (job === null || job.outcome === null));
  return { id, job, running, ask, cancel };
}

/** The job of Scene Cut Analysis that the Scene Detect window shows: the one it asked, else one of the media that another asked. */
export interface SceneJob extends AskedJob {
  /** The job shown: the window's own, else one of the media that waits or runs. */
  shown: VideoJob | null;
  /** Whether a job of the media waits or runs, whoever asked it. */
  busy: boolean;
  /** The runs that the series holds, as the job shown told them last; none before it told any. */
  told: Run[] | null;
}

/** The runs that a job told as held: those of its end where it ended done, else of its last progress. */
function toldOf(job: VideoJob | null): Run[] | null {
  if (job === null) return null;
  const ended = job.result?.done;
  if (Array.isArray(ended)) return joinRuns(ended);
  return Array.isArray(job.done) ? joinRuns(job.done) : null;
}

/** The job of Scene Cut Analysis of media that the window asks or sees (spec §7.2: `scene_cuts`). */
export function useSceneJob(ctx: AiContext, media: string): SceneJob {
  const asked = useAskedJob(ctx);
  const other = ctx.jobs.jobs.find(each => each.kind === 'scene_cuts' && each.outcome === null && each.job !== asked.id
    && subjectMedia(each.subject).includes(media)) ?? null;
  const shown = asked.running || other === null ? asked.job ?? other : other;
  return { ...asked, shown, busy: asked.running || other !== null, told: toldOf(shown) };
}

/** What the window holds of the scene series of media, and how its reading stands. */
export interface SceneValues {
  /** Reading at first, read, or failed before anything was read. */
  state: 'reading' | 'read' | 'failed';
  /** Why the last reading failed, where one did. */
  failure: unknown;
  found: Probabilities;
  /** The method that made what is held; none before anything is. */
  method: SceneMethod | null;
  /** The runs held by the last reading that were not held before it, and a number that is another at each reading: what Auto Cue goes by. */
  fresh: { runs: Run[]; serial: number };
}

/** What a window holds of a series before anything is read. */
function nothingOf(count: number): SceneValues {
  return { state: 'reading', failure: null, found: { values: new Float32Array(count), held: [] }, method: null, fresh: { runs: [], serial: 0 } };
}

/** What a window has read, kept beside its state so that the next reading is planned from it at once. */
interface Held { values: Float32Array; held: Run[]; method: SceneMethod | null; serial: number }

/**
 * The probabilities of the scene series of media of `count` frames, as the engine holds them: first the runs that the series of the
 * job of Auto Scene Detect holds (`video.series`), read whole; then, as a job tells more runs held (`told`), those frames only. One
 * reading at a time, the next planned from what is held by then. Where the series that the engine reads is of another method than
 * the one before (the model installed meanwhile), what was held of the other is let go.
 */
export function useSceneValues(bridge: SceneBridge, session: number, media: string, count: number, told: readonly Run[] | null, madeBy?: unknown): SceneValues {
  const [scene, setScene] = useState<SceneValues>(() => nothingOf(count));
  const now = useRef<Held>({ values: new Float32Array(count), held: [], method: null, serial: 0 });
  const queue = useRef<{ busy: boolean; waiting: Run[] }>({ busy: false, waiting: [] });
  // Bumped at each start, so that an answer to a reading of before is let go.
  const generation = useRef(0);

  const merge = useCallback((got: ReadValues, of: number) => {
    if (generation.current !== of) return;
    const before = now.current;
    const same = before.method === null || got.method === null || before.method === got.method;
    const values = withValues(same ? before.values : new Float32Array(count), count, got.from, got.values);
    const was = same ? before.held : [];
    const held = joinRuns([...was, ...got.held]);
    const method = got.method ?? before.method;
    const serial = before.serial + 1;
    now.current = { values, held, method, serial };
    setScene({ state: 'read', failure: null, found: { values, held }, method, fresh: { runs: runsMinus(got.held, was), serial } });
  }, [count]);

  const failed = useCallback((failure: unknown, of: number) => {
    if (generation.current !== of) return;
    setScene(old => ({ ...old, state: old.state === 'reading' ? 'failed' : old.state, failure }));
  }, []);

  const pump = useCallback((of: number) => {
    const waiting = queue.current;
    if (waiting.busy || generation.current !== of) return;
    const runs = runsMinus(waiting.waiting, now.current.held);
    waiting.waiting = [];
    if (runs.length === 0) return;
    waiting.busy = true;
    const from = runs[0][0];
    const to = runs[runs.length - 1][1] + 1;
    void readProbabilities(bridge, session, media, from, to)
      .then(got => merge(got, of), failure => failed(failure, of))
      .finally(() => {
        if (generation.current !== of) return;
        waiting.busy = false;
        pump(of);
      });
  }, [bridge, session, media, merge, failed]);

  const read = useCallback((runs: readonly Run[], of: number) => {
    queue.current.waiting = joinRuns([...queue.current.waiting, ...runs]);
    pump(of);
  }, [pump]);

  // What the series holds when the window opens, or when its media or session changes.
  useEffect(() => {
    generation.current += 1;
    const of = generation.current;
    now.current = { values: new Float32Array(count), held: [], method: null, serial: 0 };
    queue.current = { busy: false, waiting: [] };
    setScene(nothingOf(count));
    seriesHeld(bridge, session, media).then((held) => {
      if (generation.current !== of) return;
      if (held.length === 0) setScene(old => ({ ...old, state: old.state === 'reading' ? 'read' : old.state }));
      else read(held, of);
    }, failure => failed(failure, of));
    return () => { generation.current += 1; };
  }, [bridge, session, media, count, read, failed]);

  // What a job tells as held since.
  const toldKey = told === null ? '' : JSON.stringify(told);
  useEffect(() => {
    if (toldKey === '') return;
    const runs = JSON.parse(toldKey) as Run[];
    if ((madeBy === 'model' || madeBy === 'classic') && madeBy !== now.current.method) {
      generation.current += 1;
      queue.current = { busy: false, waiting: [] };
      now.current = { values: new Float32Array(count), held: [], method: madeBy, serial: now.current.serial };
      setScene(nothingOf(count));
    }
    if (runs.length > 0) read(runs, generation.current);
  }, [toldKey, read, madeBy, count]);

  return scene;
}
