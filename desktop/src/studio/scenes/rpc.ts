/**
 * What the Scene Detect window asks of the engine (spec of the video AI round, §6.2, §13.1 and §19; PROTOCOL.md, "Scene cuts"): the
 * runs that the scene series of media holds (`video.series` of the job that Auto Scene Detect asks, which is not run), the
 * probabilities of its frames (`scene.probabilities`, as many as one answer holds at a time), a media of each shot between the cuts
 * (`scene.add_to_pool`), and the pictures of its three viewers (`media.thumbnail`). Every call names the session of the window, so
 * that an answer of another engine is never taken for this one's.
 */
import type { EngineBridge } from '../../bridge';
import { callEngine } from '../engine';
import type { SceneAdded, SceneMethod } from '../videoAiEngine';
import { decodeValues, joinRuns, MOST_VALUES, type Run } from './model';

/** What the window reaches the engine by. */
export type SceneBridge = Pick<EngineBridge, 'call'>;

/** Runs as the engine tells them, those that are not pairs of numbers left out. */
function runsOf(told: unknown): Run[] {
  if (!Array.isArray(told)) return [];
  return joinRuns(told.filter((run): run is [number, number] => Array.isArray(run) && run.length === 2
    && typeof run[0] === 'number' && typeof run[1] === 'number'));
}

/** The runs of source frames that the scene series of media holds: that of the job of Auto Scene Detect, as `video.series` names it. */
export async function seriesHeld(bridge: SceneBridge, session: number, media: string): Promise<Run[]> {
  const answer = await callEngine(bridge, 'video.series', { job: { kind: 'scene_cuts', media } }, { expectedSession: session });
  const series = Array.isArray(answer?.series) ? answer.series : [];
  return joinRuns(series.filter(each => each?.media === media).flatMap(each => runsOf(each.done)));
}

/**
 * The probabilities of frames read: from which frame, each frame's from there, the runs held among them, and the method that made
 * them (none where no frame was asked).
 */
export interface ReadValues { from: number; values: Float32Array; held: Run[]; method: SceneMethod | null }

/** The method that an answer names: the model's, or the classic one. */
function methodOf(told: unknown): SceneMethod {
  return told === 'model' ? 'model' : 'classic';
}

/**
 * The probabilities of the frames `from` up to `to` (the frame after the last) of media, as many at a time as the engine answers;
 * 0 of a frame that the series does not hold. The method is that of the last answer: the engine reads one series of a media for all.
 */
export async function readProbabilities(bridge: SceneBridge, session: number, media: string, from: number, to: number): Promise<ReadValues> {
  const first = Math.max(0, Math.floor(from));
  const end = Math.max(first, Math.floor(to));
  const values = new Float32Array(end - first);
  const held: Run[] = [];
  let method: SceneMethod | null = null;
  for (let at = first; at < end; at += MOST_VALUES) {
    const answer = await callEngine(bridge, 'scene.probabilities', { media, from: at, to: Math.min(end, at + MOST_VALUES) }, { expectedSession: session });
    const given = decodeValues(typeof answer?.values === 'string' ? answer.values : '');
    const start = typeof answer?.from === 'number' ? answer.from : at;
    const room = Math.max(0, Math.min(given.length, end - start));
    if (start >= first && room > 0) values.set(given.subarray(0, room), start - first);
    held.push(...runsOf(answer?.done));
    method = methodOf(answer?.method);
  }
  return { from: first, values, held: joinRuns(held), method };
}

/** Add Cuts to Media Pool: a media of each shot between the cuts, in the media's bin, as one step; the media made, in order. */
export async function addCutsToPool(bridge: SceneBridge, session: number, media: string, cuts: readonly number[]): Promise<SceneAdded> {
  return callEngine(bridge, 'scene.add_to_pool', { media, cuts: [...cuts] }, { expectedSession: session });
}

/** The heights of the pictures of the viewers: the main one, and the two small ones beside it. */
export const MAIN_HEIGHT = 180;
export const SIDE_HEIGHT = 90;
/** How many pictures of frames a window keeps, the last asked kept longest. */
const KEPT_PICTURES = 120;

/** A picture that a viewer asked for and has not been given yet. */
interface Wanted { key: string; frame: number; height: number; show: (image: string | null) => void }
/** What a viewer has asked: whether a picture of it is being read, and the last one it wants. */
interface Slot { busy: boolean; wanted: Wanted | null }

/**
 * The pictures of the frames of one media for the viewers of the window (`media.thumbnail`, frames counted at the media's own rate):
 * each viewer has one picture read at a time and is given only the last that it asked for, so that a viewer that follows a playhead
 * which runs ahead of the engine shows the newest picture it can, and skips the others. Pictures read are kept, so that a step back
 * shows one at once.
 */
export class FramePictures {
  private readonly kept = new Map<string, string>();
  private readonly slots = new Map<string, Slot>();

  constructor(private readonly bridge: SceneBridge, private readonly session: number, private readonly media: string) {}

  /** Give the viewer `slot` the picture of `frame`, `height` high, now where it is kept, else once it is read (null where it cannot be). */
  want(slot: string, frame: number, height: number, show: (image: string | null) => void): void {
    const key = `${frame}/${height}`;
    const state = this.slotOf(slot);
    const kept = this.kept.get(key);
    if (kept !== undefined) {
      state.wanted = null;
      show(kept);
      return;
    }
    state.wanted = { key, frame, height, show };
    this.next(state);
  }

  /** The state of a viewer, made the first time it asks. */
  private slotOf(slot: string): Slot {
    let state = this.slots.get(slot);
    if (state === undefined) {
      state = { busy: false, wanted: null };
      this.slots.set(slot, state);
    }
    return state;
  }

  /** Read the picture that a viewer wants last, where it reads none now. */
  private next(state: Slot): void {
    const wanted = state.wanted;
    if (state.busy || wanted === null) return;
    const kept = this.kept.get(wanted.key);
    if (kept !== undefined) {
      state.wanted = null;
      wanted.show(kept);
      return;
    }
    state.busy = true;
    const given = (image: string | null) => {
      if (state.wanted === wanted) {
        state.wanted = null;
        wanted.show(image);
      }
    };
    void callEngine(this.bridge, 'media.thumbnail', { media: this.media, frame: wanted.frame, height: wanted.height }, { expectedSession: this.session })
      .then((answer) => {
        const image = typeof answer?.png === 'string' && answer.png !== '' ? `data:image/png;base64,${answer.png}` : null;
        if (image !== null) this.keep(wanted.key, image);
        given(image);
      }, () => given(null))
      .finally(() => {
        state.busy = false;
        this.next(state);
      });
  }

  /** Keep a picture read, the first kept let go once there are too many. */
  private keep(key: string, image: string): void {
    this.kept.delete(key);
    this.kept.set(key, image);
    if (this.kept.size > KEPT_PICTURES) {
      const first = this.kept.keys().next();
      if (first.done !== true) this.kept.delete(first.value);
    }
  }
}
