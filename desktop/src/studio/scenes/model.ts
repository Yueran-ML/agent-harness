/**
 * What the Scene Detect window of the Media page and the dialog of Detect Scene Cuts work out without the page (spec of the video AI
 * round, §13.1 and §17.6; Reference Manual 20, pp. 458–464; PROTOCOL.md, "Scene cuts"): the frames of media as the engine counts
 * them, the runs of frames that its scene series holds, the probabilities read of it, the cut list that the threshold and the user's
 * own changes make of them (Add, Delete, Prune, a list loaded), the steps along the list, what the graph draws of a window of frames,
 * the cut list written to a file and read back, and the job of Detect Scene Cuts as its dialog sets it.
 *
 * A cut at frame `f` is the start of a shot: it lies between frames `f − 1` and `f`, as the engine's series holds it. So no cut is at
 * frame 0, and none at or past the end.
 */
import { mediaFrame } from '../color/keyFrames';
import type { ClipTrack, Media, Project, Rate, Timeline } from '../engine';
import { timecode, type Clock } from '../timecode';
import type { SceneMethod, VideoJobAsk } from '../videoAiEngine';

/** A run of frames, `[first, last]` inclusive, as the engine tells what a series holds. */
export type Run = [first: number, last: number];

/** The most frames that one `scene.probabilities` answers (PROTOCOL.md, "Scene cuts": 2^21). */
export const MOST_VALUES = 2 ** 21;
/** The most cuts that Add Cuts to Media Pool takes at once: the engine adds at most 4096 shots, which so many cuts make. */
export const MOST_CUTS = 4095;
/** The threshold of a cut where none is chosen: the engine's own (spec §7.2). */
export const DEFAULT_THRESHOLD = 0.5;
/** The fewest frames that the graph shows, zoomed in all the way. */
export const FEWEST_SHOWN = 50;
/** The steps of the Zoom slider, from the whole media (0) to the fewest frames. */
export const ZOOM_STEPS = 1000;
/** The most columns that the graph draws its probabilities in: a window of more frames is drawn by the highest of each column. */
export const MOST_COLUMNS = 1000;
/** How wide and how high the box of the graph's drawing is, in its own units. */
export const GRAPH_WIDTH = 1000;
export const GRAPH_HEIGHT = 100;

// --- Media.

/** Whether media has a picture that moves: not sound alone, not a still. */
export function hasMovingPicture(media: Media): boolean {
  const video = media.facts.video;
  return video !== null && video !== undefined && video.still !== true;
}

/**
 * How many frames the picture of media has, as the engine counts them (`frames_of` of the scenes' module: the frame of the last tick
 * of its duration, and one): 0 of media whose picture does not move, or of no length.
 */
export function frameCount(media: Media): number {
  const video = media.facts.video;
  const { duration } = media.facts;
  if (!hasMovingPicture(media) || video === null || video === undefined) return 0;
  if (!(duration.ticks > 0) || !(duration.scale > 0) || !(video.rate.num > 0) || !(video.rate.den > 0)) return 0;
  return mediaFrame(BigInt(Math.round(duration.ticks) - 1), video.rate, duration) + 1;
}

/** The rate that the frames of the picture of media are numbered at; 25 for media that has none. */
export function pictureRate(media: Media): Rate {
  return media.facts.video?.rate ?? { num: 25, den: 1 };
}

/** The clock that the frames of media are written by: its rate, from the timecode of its first frame where its file says one. */
export function mediaClock(media: Media): Clock {
  const rate = pictureRate(media);
  const start = media.facts.timecode;
  return start === undefined ? { num: rate.num, den: rate.den } : { num: rate.num, den: rate.den, start: { frame: start.frame, drop_frame: start.drop_frame ?? false } };
}

/** The timecode of a frame of media, by its clock. */
export function frameTimecode(frame: number, clock: Clock): string {
  return timecode(frame, clock);
}

/** A frame kept within media of `count` frames. */
export function clampFrame(frame: number, count: number): number {
  if (!Number.isFinite(frame) || count <= 0) return 0;
  return Math.min(count - 1, Math.max(0, Math.round(frame)));
}

/**
 * The media that the Scene Detect window shows: the one it was opened on, where it is in the project; else, opened on a timeline,
 * the media of the first clip of a moving picture on its tracks of picture. None where there is neither.
 */
export function mediaToDetect(project: Project, media: string | undefined, timeline: string | undefined): Media | null {
  if (media !== undefined) return project.media.find(each => each.id === media) ?? null;
  const shown = timeline === undefined ? undefined : project.timelines.find(each => each.id === timeline);
  if (shown === undefined) return null;
  for (const track of shown.tracks) {
    if (track.kind !== 'video') continue;
    for (const clip of track.clips) {
      if (clip.source.kind !== 'media') continue;
      const id = clip.source.media;
      const found = project.media.find(each => each.id === id);
      if (found !== undefined && hasMovingPicture(found)) return found;
    }
  }
  return null;
}

// --- Runs of frames.

/** Runs sorted, those that overlap or touch made one; runs that are no runs left out. */
export function joinRuns(runs: readonly (readonly [number, number])[]): Run[] {
  const kept = runs.filter(([first, last]) => Number.isFinite(first) && Number.isFinite(last) && last >= first)
    .map(([first, last]): Run => [first, last])
    .sort((a, b) => a[0] - b[0]);
  const joined: Run[] = [];
  for (const [first, last] of kept) {
    const end = joined.at(-1);
    if (end !== undefined && first <= end[1] + 1) end[1] = Math.max(end[1], last);
    else joined.push([first, last]);
  }
  return joined;
}

/** The frames of `runs` that `taken` does not hold, as runs. */
export function runsMinus(runs: readonly (readonly [number, number])[], taken: readonly (readonly [number, number])[]): Run[] {
  const left: Run[] = [];
  const holes = joinRuns(taken);
  for (const [first, last] of joinRuns(runs)) {
    let from = first;
    for (const [holeFirst, holeLast] of holes) {
      if (holeLast < from || holeFirst > last) continue;
      if (holeFirst > from) left.push([from, holeFirst - 1]);
      from = Math.max(from, holeLast + 1);
      if (from > last) break;
    }
    if (from <= last) left.push([from, last]);
  }
  return left;
}

/** How many frames runs hold. */
export function framesIn(runs: readonly (readonly [number, number])[]): number {
  return joinRuns(runs).reduce((sum, [first, last]) => sum + last - first + 1, 0);
}

/** Whether runs hold a frame. */
export function inRuns(runs: readonly (readonly [number, number])[], frame: number): boolean {
  return runs.some(([first, last]) => frame >= first && frame <= last);
}

// --- Probabilities.

/** What the window holds of the scene series of media: the probability of a cut at each source frame, and the runs read of it. */
export interface Probabilities { values: Float32Array; held: readonly Run[] }

/** The probabilities that `scene.probabilities` gives: the base64 of their `f32`, little endian. Those of a text that is no base64 are none. */
export function decodeValues(base64: string): Float32Array {
  let text: string;
  try {
    text = atob(base64);
  } catch {
    return new Float32Array(0);
  }
  const bytes = new Uint8Array(text.length);
  for (let at = 0; at < text.length; at += 1) bytes[at] = text.charCodeAt(at);
  const count = Math.floor(bytes.length / 4);
  const view = new DataView(bytes.buffer, 0, count * 4);
  const values = new Float32Array(count);
  for (let at = 0; at < count; at += 1) values[at] = view.getFloat32(at * 4, true);
  return values;
}

/** The probability of a cut at a frame: 0 of one that is not held, or not a number. */
export function valueAt(values: Float32Array, frame: number): number {
  if (frame < 0 || frame >= values.length) return 0;
  const value = values[frame];
  return Number.isFinite(value) ? value : 0;
}

/** The probabilities of `count` frames with those of `values` put in from `from`; those beyond the end left out. */
export function withValues(before: Float32Array, count: number, from: number, values: Float32Array): Float32Array {
  const merged = before.length === count ? before.slice() : new Float32Array(count);
  if (before.length !== count) merged.set(before.subarray(0, Math.min(before.length, count)));
  const room = Math.max(0, Math.min(values.length, count - from));
  if (from >= 0 && room > 0) merged.set(values.subarray(0, room), from);
  return merged;
}

// --- The cut list.

/** What the user changed of the cuts that the threshold makes, by frame: made a cut (Add, a list loaded), or none (Delete, Prune). */
export type Decisions = ReadonlyMap<number, boolean>;

/** Whether a frame is found to begin a shot at a threshold: its probability above nought, and the threshold or more. */
export function foundAt(values: Float32Array, frame: number, threshold: number): boolean {
  const value = valueAt(values, frame);
  return value > 0 && value >= threshold;
}

/**
 * The cut list (Reference Manual 20, p. 462), in order: the frames found at the threshold or above among those read that were not
 * deleted, and those added; none at frame 0, nor at or past the end.
 */
export function cutList(found: Probabilities, count: number, threshold: number, decided: Decisions): number[] {
  const cuts = new Set<number>();
  for (const [first, last] of found.held) {
    const end = Math.min(last, count - 1, found.values.length - 1);
    for (let frame = Math.max(1, first); frame <= end; frame += 1) {
      if (foundAt(found.values, frame, threshold) && decided.get(frame) !== false) cuts.add(frame);
    }
  }
  for (const [frame, cut] of decided) {
    if (cut && frame >= 1 && frame < count) cuts.add(frame);
  }
  return [...cuts].sort((a, b) => a - b);
}

/** The changes with a cut at a frame (Add): a cut whatever the threshold. */
export function withCut(decided: Decisions, frame: number): Map<number, boolean> {
  const next = new Map(decided);
  next.set(frame, true);
  return next;
}

/** The changes without the cut at a frame (Delete): no cut whatever the threshold. */
export function withoutCut(decided: Decisions, frame: number): Map<number, boolean> {
  const next = new Map(decided);
  next.set(frame, false);
  return next;
}

/**
 * The changes with the cuts from `from` to `to` (both in) pruned (p. 461): of each group of cuts that lie within one frame of the
 * next, the most likely stays (of equal ones, the first), and the others are deleted.
 */
export function pruned(decided: Decisions, cuts: readonly number[], values: Float32Array, from: number, to: number): Map<number, boolean> {
  const next = new Map(decided);
  const [low, high] = from <= to ? [from, to] : [to, from];
  let group: number[] = [];
  const settle = () => {
    if (group.length > 1) {
      let kept = group[0];
      for (const frame of group) if (valueAt(values, frame) > valueAt(values, kept)) kept = frame;
      for (const frame of group) if (frame !== kept) next.set(frame, false);
    }
    group = [];
  };
  for (const frame of cuts) {
    if (frame < low || frame > high) continue;
    const last = group.at(-1);
    if (last !== undefined && frame - last > 1) settle();
    group.push(frame);
  }
  settle();
  return next;
}

/**
 * The changes that make the cut list the one loaded, at its threshold: each of its cuts a cut, and each frame found at that threshold
 * that it does not hold none.
 */
export function decisionsOfLoaded(found: Probabilities, count: number, threshold: number, cuts: readonly number[]): Map<number, boolean> {
  const listed = new Set(cuts);
  const next = new Map<number, boolean>();
  for (const frame of cutList(found, count, threshold, new Map())) if (!listed.has(frame)) next.set(frame, false);
  for (const frame of cuts) next.set(frame, true);
  return next;
}

/** The first cut after a frame (N, the Down Arrow), or none. */
export function nextCut(cuts: readonly number[], frame: number): number | null {
  let low = 0;
  let high = cuts.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (cuts[middle] <= frame) low = middle + 1;
    else high = middle;
  }
  return low < cuts.length ? cuts[low] : null;
}

/** The last cut before a frame (P, the Up Arrow), or none. */
export function previousCut(cuts: readonly number[], frame: number): number | null {
  let low = 0;
  let high = cuts.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (cuts[middle] < frame) low = middle + 1;
    else high = middle;
  }
  return low > 0 ? cuts[low - 1] : null;
}

/** The last cut of the list within runs of frames (what Auto Cue goes to as cuts are found), or none. */
export function lastCutWithin(cuts: readonly number[], runs: readonly (readonly [number, number])[]): number | null {
  for (let at = cuts.length - 1; at >= 0; at -= 1) if (inRuns(runs, cuts[at])) return cuts[at];
  return null;
}

// --- What the graph draws.

/** How many frames the graph shows at a step of the Zoom slider: all of them at 0, the fewest at the last step, evenly between by ratio. */
export function shownSpan(count: number, zoom: number): number {
  if (count <= FEWEST_SHOWN) return Math.max(1, count);
  const step = Math.min(ZOOM_STEPS, Math.max(0, zoom));
  const factor = (count / FEWEST_SHOWN) ** (step / ZOOM_STEPS);
  return Math.min(count, Math.max(FEWEST_SHOWN, Math.round(count / factor)));
}

/** The first frame that the graph shows so that `frame` is shown: where it is, where `frame` is shown already, else `frame` in the middle. */
export function startFor(start: number, span: number, count: number, frame: number): number {
  const latest = Math.max(0, count - span);
  if (frame >= start && frame < start + span) return Math.min(latest, Math.max(0, start));
  return Math.min(latest, Math.max(0, Math.round(frame - span / 2)));
}

/** A threshold kept from 0 to 1 and rounded to a hundredth, as the line of the graph sets it. */
export function roundThreshold(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_THRESHOLD;
  return Math.round(Math.min(1, Math.max(0, value)) * 100) / 100;
}

/** The first frame that the graph shows with `frame` in the middle. */
export function centredOn(frame: number, span: number, count: number): number {
  return Math.min(Math.max(0, count - span), Math.max(0, Math.round(frame - span / 2)));
}

/** The frame at a share of the width of the graph (0 at its left, 1 at its right), within the media. */
export function frameAtShare(share: number, start: number, span: number, count: number): number {
  return clampFrame(Math.floor(start + Math.min(1, Math.max(0, share)) * span), count);
}

/** Where a frame lies across the graph, in the units of its box: the middle of its column. */
export function xOfFrame(frame: number, start: number, span: number): number {
  return ((frame - start + 0.5) / Math.max(1, span)) * GRAPH_WIDTH;
}

/**
 * The highest probability of each column of the window of frames from `start` that the graph shows, of the frames read that are not
 * cuts (the gray lines below the threshold, and those deleted): as many columns as frames shown, at most `MOST_COLUMNS`.
 */
export function columnsOf(found: Probabilities, start: number, span: number, cuts: ReadonlySet<number>): Float32Array {
  const columns = Math.max(1, Math.min(MOST_COLUMNS, span));
  const highest = new Float32Array(columns);
  const end = start + span;
  for (const [first, last] of found.held) {
    const from = Math.max(first, start);
    const to = Math.min(last, end - 1);
    for (let frame = from; frame <= to; frame += 1) {
      if (cuts.has(frame)) continue;
      const column = Math.min(columns - 1, Math.floor(((frame - start) * columns) / span));
      const value = valueAt(found.values, frame);
      if (value > highest[column]) highest[column] = value;
    }
  }
  return highest;
}

/** A number of the drawing, as short as it can be written to a hundredth. */
function unit(value: number): string {
  return String(Math.round(value * 100) / 100);
}

/** The lines of the columns of the graph, each upright from its foot to its height, as the path of an SVG of the graph's box. */
export function columnsPath(columns: Float32Array): string {
  const parts: string[] = [];
  for (let column = 0; column < columns.length; column += 1) {
    const value = Math.min(1, columns[column]);
    if (!(value > 0)) continue;
    parts.push(`M${unit(((column + 0.5) / columns.length) * GRAPH_WIDTH)} ${GRAPH_HEIGHT}V${unit(GRAPH_HEIGHT * (1 - value))}`);
  }
  return parts.join('');
}

/** The lines of the cuts shown of a window of frames, each as high as `height` says (0 to 1), as the path of an SVG of the graph's box. */
export function cutsPath(cuts: readonly number[], start: number, span: number, height: (frame: number) => number): string {
  const parts: string[] = [];
  for (const frame of cuts) {
    if (frame < start || frame >= start + span) continue;
    const value = Math.min(1, Math.max(0, height(frame)));
    parts.push(`M${unit(xOfFrame(frame, start, span))} ${GRAPH_HEIGHT}V${unit(GRAPH_HEIGHT * (1 - value))}`);
  }
  return parts.join('');
}

// --- The cut list in a file (spec §13.1: the `.sc` of Resolve is not public).

/** The cut list as the window writes it: its version, its kind, the identity digest of its media, the rate, the threshold and the cuts. */
export interface CutFile { version: 1; kind: 'scene_cuts'; media: string; rate: Rate; threshold: number; cuts: number[] }

/** The text of the file of a cut list of media. */
export function cutFileText(media: Media, threshold: number, cuts: readonly number[]): string {
  const rate = pictureRate(media);
  const file: CutFile = { version: 1, kind: 'scene_cuts', media: media.identity.digest, rate: { num: rate.num, den: rate.den }, threshold, cuts: [...cuts] };
  return `${JSON.stringify(file)}\n`;
}

/** The name that Save offers for the cut list of media: its name without the ending of its file, as a file of the kind's. */
export function cutFileName(media: Media): string {
  const stem = media.name.replace(/\.[A-Za-z0-9]{1,5}$/, '').trim();
  return `${stem === '' ? 'scene cuts' : stem}.json`;
}

/** Why a file read is not taken as the cut list of the media open. */
export type CutFileRefusal = 'not_cuts' | 'other_media' | 'other_rate';
/** A file of a cut list read: its threshold and cuts (those within the media, in order, each once), or why it is not taken. */
export type CutFileRead = { ok: true; threshold: number; cuts: number[] } | { ok: false; why: CutFileRefusal };

/** Whether a value is a whole number of at least `least`. */
const whole = (value: unknown, least: number): value is number => typeof value === 'number' && Number.isInteger(value) && value >= least;

/**
 * The cut list that a file holds, for media of `count` frames: refused where it is not one (no JSON of the version and kind of the
 * window, no threshold from 0 to 1, a cut that is not a whole number), where it is of other media (another identity digest), or where
 * it was made at another rate. Cuts outside the media are left out.
 */
export function readCutFile(text: string, media: Media, count: number): CutFileRead {
  let read: unknown;
  try {
    read = JSON.parse(text);
  } catch {
    return { ok: false, why: 'not_cuts' };
  }
  if (read === null || typeof read !== 'object' || Array.isArray(read)) return { ok: false, why: 'not_cuts' };
  const file = read as Partial<Record<keyof CutFile, unknown>>;
  if (file.version !== 1 || file.kind !== 'scene_cuts' || typeof file.media !== 'string') return { ok: false, why: 'not_cuts' };
  const rate = file.rate !== null && typeof file.rate === 'object' ? file.rate as { num?: unknown; den?: unknown } : null;
  const num = rate?.num;
  const den = rate?.den;
  if (!whole(num, 1) || !whole(den, 1)) return { ok: false, why: 'not_cuts' };
  const threshold = file.threshold;
  if (typeof threshold !== 'number' || !Number.isFinite(threshold) || threshold < 0 || threshold > 1) return { ok: false, why: 'not_cuts' };
  const listed = file.cuts;
  if (!Array.isArray(listed) || !listed.every(cut => whole(cut, 0))) return { ok: false, why: 'not_cuts' };
  if (file.media !== media.identity.digest) return { ok: false, why: 'other_media' };
  const own = pictureRate(media);
  if (num * own.den !== own.num * den) return { ok: false, why: 'other_rate' };
  const cuts = [...new Set((listed as number[]).filter(cut => cut >= 1 && cut < count))].sort((a, b) => a - b);
  return { ok: true, threshold, cuts };
}

// --- Detect Scene Cuts.

/** A track of picture of a timeline, as the dialog of Detect Scene Cuts offers it: whether it is locked, and its clips of moving pictures. */
export interface PictureTrack { id: string; name: string; locked: boolean; clips: number }

/** How many clips of a track show media of a moving picture. */
function movingClips(project: Project, track: ClipTrack): number {
  let found = 0;
  for (const clip of track.clips) {
    if (clip.source.kind !== 'media') continue;
    const id = clip.source.media;
    const media = project.media.find(each => each.id === id);
    if (media !== undefined && hasMovingPicture(media)) found += 1;
  }
  return found;
}

/** The tracks of picture of a timeline, in its order, each with its clips of moving pictures. */
export function pictureTracks(project: Project, timeline: Timeline): PictureTrack[] {
  return timeline.tracks.flatMap((track): PictureTrack[] => (track.kind === 'video'
    ? [{ id: track.id, name: track.name, locked: track.locked, clips: movingClips(project, track) }] : []));
}

/** The tracks that the Auto Track Selector of the dialog has on at first: every track of picture that is not locked. */
export function tracksOnAtFirst(tracks: readonly PictureTrack[]): string[] {
  return tracks.filter(track => !track.locked).map(track => track.id);
}

/** How many clips of moving pictures the tracks chosen hold, locked ones left out as the job leaves them. */
export function clipsToCut(tracks: readonly PictureTrack[], chosen: ReadonlySet<string>): number {
  return tracks.reduce((sum, track) => sum + (chosen.has(track.id) && !track.locked ? track.clips : 0), 0);
}

/** A threshold typed: a number from 0 to 1 (a comma taken for the point), else none. */
export function typedThreshold(text: string): number | null {
  const trimmed = text.trim().replace(',', '.');
  if (trimmed === '') return null;
  const value = Number(trimmed);
  return Number.isFinite(value) && value >= 0 && value <= 1 ? value : null;
}

/** A range of frames of a timeline: `from` is in it, `to` is the frame after it. */
export interface FrameRange { from: number; to: number }

/** The range that a window was opened with (its `from` and `to`), where it is one. */
export function givenRange(from: number | undefined, to: number | undefined): FrameRange | null {
  if (from === undefined || to === undefined || !Number.isInteger(from) || !Number.isInteger(to) || !(to > from) || from < 0) return null;
  return { from, to };
}

/** What the dialog of Detect Scene Cuts asks. */
export interface DetectSetup {
  /** The tracks of picture chosen, in the order of the timeline. */
  tracks: readonly string[];
  threshold: number;
  method: SceneMethod;
  /** The In to Out of the timeline, or none for all of it. */
  range: FrameRange | null;
}

/** The job `detect_cuts` of a timeline as its dialog sets it (spec §7.2). */
export function detectCutsJob(timeline: string, setup: DetectSetup): VideoJobAsk {
  return {
    kind: 'detect_cuts', timeline, tracks: [...setup.tracks], threshold: setup.threshold, method: setup.method,
    ...(setup.range === null ? {} : { from: setup.range.from, to: setup.range.to }),
  };
}

/** The cuts that a job of Detect Scene Cuts made (`result.cuts`), and the media whose files it could not read (`result.unread`). */
export function detectedOf(result: unknown): { cuts: number; unread: number } {
  const told = result !== null && typeof result === 'object' ? result as { cuts?: unknown; unread?: unknown } : {};
  return { cuts: Array.isArray(told.cuts) ? told.cuts.length : 0, unread: Array.isArray(told.unread) ? told.unread.length : 0 };
}
