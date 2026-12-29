/**
 * The render queue and the render presets as the Deliver page follows them (PROTOCOL.md, "The render queue" and "Render
 * presets"): the table of jobs, kept by what the engine tells of it (`render.queue.changed`, of which the one of the greatest
 * serial is the latest, whatever order they come in), how far the job that renders is (`render.queue.progress`), and the
 * presets, listed again whenever the library changes (`render.presets.changed`). It is made when the Deliver page is first
 * shown, and asks the engine nothing before; from then on it is kept for as long as the page lives, not for as long as the
 * Deliver page shows: a run goes on while the user edits, and is found as it is when the page is shown again.
 */
import type { EngineBridge } from '../../bridge';
import { callEngine, type EngineEvent } from '../engine';
import { latestQueue, type RenderPreset, type RenderQueue, type RenderQueueProgress, type UnusableRenderPreset } from '../render/queue';

export interface DeliverSnapshot {
  /** The session of the engine that the queue is of; null before one is open. */
  session: number | null;
  /** The queue; null until the engine has answered. */
  queue: RenderQueue | null;
  following?: readonly string[];
  /** What the export of each job that renders told last, by the id of its job. */
  progress: ReadonlyMap<string, RenderQueueProgress>;
  presets: readonly RenderPreset[];
  unusable: readonly UnusableRenderPreset[];
  /** What the engine said where the queue or the presets could not be read. */
  problem: string | null;
}

const EMPTY: DeliverSnapshot = { session: null, queue: null, progress: new Map(), presets: [], unusable: [], problem: null };
const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);
/** A queue as the engine answers it, or null for what is none. */
const queueOf = (value: unknown): RenderQueue | null => (isObject(value) && Array.isArray(value.jobs) && typeof value.serial === 'number' ? value as unknown as RenderQueue : null);

export class Deliver {
  private snapshot: DeliverSnapshot = EMPTY;
  private readonly listeners = new Set<() => void>();
  /** Counts the listings asked for: an answer to one that another followed is not taken. */
  private asked = 0;
  private following = new Set<string>();

  /** Runs are snapshots. Save explicit follow-up choices in this session even when Deliver is hidden. */
  follow(jobs: readonly string[]) {
    this.following = new Set(jobs);
    this.set({ following: [...this.following] });
  }

  constructor(private readonly bridge: Pick<EngineBridge, 'call' | 'onEvent'>) {
    bridge.onEvent(event => this.heard(event));
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  readonly getSnapshot = (): DeliverSnapshot => this.snapshot;

  private set(change: Partial<DeliverSnapshot>): void {
    this.snapshot = { ...this.snapshot, ...change };
    for (const listener of [...this.listeners]) listener();
  }

  /**
   * Read the queue and the presets of the engine that is open: as the page is shown, and whenever another engine is. What the
   * engine told of the queue meanwhile stands where it is later.
   */
  async refresh(session: number): Promise<void> {
    const asked = ++this.asked;
    if (this.snapshot.session !== session) this.set({ ...EMPTY, session });
    try {
      const [queue, listed] = await Promise.all([
        callEngine(this.bridge, 'render.queue.list', {}, { expectedSession: session }),
        callEngine(this.bridge, 'render.presets.list', {}, { expectedSession: session }),
      ]);
      if (asked !== this.asked || this.snapshot.session !== session) return;
      const read = queueOf(queue);
      this.set({
        queue: read === null ? this.snapshot.queue : latestQueue(this.snapshot.queue, read),
        presets: Array.isArray(listed?.presets) ? listed.presets : [], unusable: Array.isArray(listed?.unusable) ? listed.unusable : [], problem: null,
      });
    } catch (failure) {
      if (asked === this.asked && this.snapshot.session === session) this.set({ problem: failure instanceof Error ? failure.message : String(failure) });
    }
  }

  /** List the presets again: the library changed. */
  private async presets(session: number): Promise<void> {
    try {
      const listed = await callEngine(this.bridge, 'render.presets.list', {}, { expectedSession: session });
      if (this.snapshot.session === session && Array.isArray(listed?.presets)) this.set({ presets: listed.presets, unusable: Array.isArray(listed.unusable) ? listed.unusable : [] });
    } catch {
      // The engine ended meanwhile: the next that opens is asked again.
    }
  }

  private heard(event: EngineEvent): void {
    if (event.kind === 'opened') {
      // The serial of a queue counts from the start of its engine: that of another engine is no later than this one's.
      if (this.snapshot.session !== event.session) {
        this.following.clear();
        this.set({ ...EMPTY, session: event.session });
      }
      void this.refresh(event.session);
      return;
    }
    if (event.kind === 'exited') {
      if (this.snapshot.session === event.session) {
        this.following.clear();
        this.set({ progress: new Map(), following: [] });
      }
      return;
    }
    if (event.kind !== 'notification' || (this.snapshot.session !== null && event.session !== this.snapshot.session)) return;
    const told = event.method === 'render.queue.changed' ? queueOf(event.params) : null;
    if (told !== null) {
      const queue = latestQueue(this.snapshot.queue, told);
      // What a job told while it rendered is kept only while it renders: its table says how it ended.
      const rendering = new Set(queue.jobs.filter(job => job.status === 'rendering').map(job => job.id));
      const progress = new Map([...this.snapshot.progress].filter(([job]) => rendering.has(job)));
      const wasRunning = this.snapshot.queue?.running;
      for (const id of queue.run ?? []) this.following.delete(id);
      this.set({ queue, progress, session: event.session, following: [...this.following] });
      if (wasRunning && !queue.running && this.following.size) {
        const jobs = queue.jobs.filter(job => job.status === 'queued' && this.following.has(job.id)).map(job => job.id);
        this.follow([]);
        if (jobs.length) void callEngine(this.bridge, 'render.queue.start', { jobs }, { expectedSession: event.session }).catch(error => {
          if (this.snapshot.session === event.session) this.set({ problem: error instanceof Error ? error.message : String(error) });
        });
      }
    } else if (event.method === 'render.queue.progress' && isObject(event.params) && typeof event.params.job === 'string') {
      const step = event.params as unknown as RenderQueueProgress;
      const progress = new Map(this.snapshot.progress);
      if (step.state === 'running') progress.set(step.job, step);
      else progress.delete(step.job);
      this.set({ progress });
    } else if (event.method === 'render.presets.changed' && this.snapshot.session !== null) {
      void this.presets(this.snapshot.session);
    }
  }
}

const made = new WeakMap<object, Deliver>();

/** The queue and the presets of the page, for the engine of the studio that the bridge reaches. */
export function deliverOf(bridge: Pick<EngineBridge, 'call' | 'onEvent'>): Deliver {
  let deliver = made.get(bridge);
  if (!deliver) {
    deliver = new Deliver(bridge);
    made.set(bridge, deliver);
  }
  return deliver;
}
