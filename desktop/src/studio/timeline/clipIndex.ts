/**
 * What the timeline looks up among all the clips of a timeline, worked out once for each lane and
 * each timeline, not at every draw or pointer move.
 *
 * The page's copy of the project is never changed in place: an operation makes a new timeline,
 * with a new track where the track changed and a new list of clips where its clips did, and every
 * other object is the one it was (`applyOp` in `engine.ts`). So what is worked out of a list of
 * clips is kept by that list (`laneIndex`), and what is worked out of a timeline by that timeline:
 * an edit of one track works out that track again, and the rest is found as it was.
 *
 * Clips and subtitles lie on their lanes in the order of their starts and do not overlap (see
 * `visible` in `geometry.ts`), so where one lies is found by halving. A list that is not so, which
 * the engine never gives, is still answered rightly where it matters (`ordered`).
 *
 * Nothing here knows what a clip shows: a thing on a lane has an id, a start and a length.
 */
import type { ClipTrack, Media, Timeline, Track } from '../engine';
import type { Located } from './selection';
import { clipLocations } from './selection';
import type { Marks } from './snap';

/** A thing on a lane: a clip or a subtitle. */
export interface Item { id: string; start: number; length: number }

/** What is kept of a lane. */
export interface LaneIndex {
  /** Where each of its things begins, and the frame after its last, in the order of the lane. */
  starts: Float64Array;
  ends: Float64Array;
  /** The frames at which one begins or ends, each once, from the first to the last. */
  edges: readonly number[];
  /** Whether they lie in the order of their starts without overlapping, as the engine keeps them. */
  ordered: boolean;
}

const lanes = new WeakMap<readonly Item[], LaneIndex>();

/** The index of a lane, kept for as long as its list of things is the same list. */
export function laneIndex(items: readonly Item[]): LaneIndex {
  const kept = lanes.get(items);
  if (kept) return kept;
  const starts = new Float64Array(items.length);
  const ends = new Float64Array(items.length);
  let edges: number[] = [];
  let ordered = true;
  let last = -Infinity;
  for (let at = 0; at < items.length; at++) {
    const start = items[at].start;
    const end = start + items[at].length;
    starts[at] = start;
    ends[at] = end;
    if (start < last) ordered = false;
    if (start !== last) edges.push(start);
    if (end !== start) edges.push(end);
    last = end;
  }
  if (!ordered) edges = [...new Set(edges)].sort((a, b) => a - b);
  const made = { starts, ends, edges, ordered };
  lanes.set(items, made);
  return made;
}

/** The first of a lane that ends after `frame`: the number of those that end at it or before. */
function endingAfter(index: LaneIndex, frame: number): number {
  let low = 0;
  let high = index.ends.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (index.ends[mid] <= frame) low = mid + 1;
    else high = mid;
  }
  return low;
}

/** The first of a lane that begins at `frame` or after it: the number of those that begin before. */
function startingFrom(index: LaneIndex, frame: number): number {
  let low = 0;
  let high = index.starts.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (index.starts[mid] < frame) low = mid + 1;
    else high = mid;
  }
  return low;
}

/**
 * Which things of a lane lie in the frames `from`–`to`, wholly or in part: from the first of
 * them up to, and not with, `end`. The same things as `visible` gives, as places in the lane.
 */
export function laneRange(items: readonly Item[], from: number, to: number): { first: number; end: number } {
  if (!(to > from)) return { first: 0, end: 0 };
  const index = laneIndex(items);
  const first = endingAfter(index, from);
  return { first, end: Math.max(first, startingFrom(index, to)) };
}

/** The place in its lane of the thing that covers `frame` (a frame, or a place between two frames), or -1 where none does. */
export function itemAt(items: readonly Item[], frame: number): number {
  const index = laneIndex(items);
  const at = endingAfter(index, frame);
  return at < items.length && index.starts[at] <= frame ? at : -1;
}

/**
 * The place in its lane of the thing at `frame`, or of the nearest one that begins or ends no
 * more than `reach` frames from it (of two as near, the earlier); -1 where there is none.
 */
export function itemNear(items: readonly Item[], frame: number, reach: number): number {
  const index = laneIndex(items);
  const after = endingAfter(index, frame);
  if (after < items.length && index.starts[after] <= frame) return after;
  const behind = after > 0 ? frame - index.ends[after - 1] : Infinity;
  const ahead = after < items.length ? index.starts[after] - frame : Infinity;
  if (Math.min(behind, ahead) > reach) return -1;
  return behind <= ahead ? after - 1 : after;
}

/** The place in its lane of the thing at `frame`, or of the one nearest to it; -1 on an empty lane. */
export function nearestItem(items: readonly Item[], frame: number): number {
  return itemNear(items, frame, Infinity);
}

/** Two lists of numbers in order, as one in order with each number once. */
function merged(a: readonly number[], b: readonly number[]): number[] {
  const all: number[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    const next = j >= b.length || (i < a.length && a[i] <= b[j]) ? a[i++] : b[j++];
    if (all.length === 0 || all[all.length - 1] !== next) all.push(next);
  }
  return all;
}

/** Lists of numbers in order, as one: merged two by two, so that each number is passed over as many times as halving the lists takes. */
function mergedAll(lists: readonly (readonly number[])[]): readonly number[] {
  if (lists.length === 0) return [];
  let level = lists;
  while (level.length > 1) {
    const next: (readonly number[])[] = [];
    for (let at = 0; at < level.length; at += 2) next.push(at + 1 < level.length ? merged(level[at], level[at + 1]) : level[at]);
    level = next;
  }
  return level[0];
}

const laneOf = (track: Track): readonly Item[] => (track.kind === 'subtitle' ? track.cues : track.clips);

const edgesOf = new WeakMap<Timeline, readonly number[]>();

/**
 * The frames at which a clip or a subtitle of a timeline begins or ends, each once and in order.
 * Kept by the timeline; what is read of each lane is kept by the lane.
 */
export function itemEdges(timeline: Timeline): readonly number[] {
  let edges = edgesOf.get(timeline);
  if (!edges) {
    edges = mergedAll(timeline.tracks.map(track => laneIndex(laneOf(track)).edges));
    edgesOf.set(timeline, edges);
  }
  return edges;
}

const pointsOf = new WeakMap<Timeline, readonly number[]>();

/**
 * The edit points of a timeline: its first frame and every frame at which a clip or a subtitle
 * begins or ends, as `snapPoints` gives them, but kept by the timeline. It is not to be changed.
 */
export function editPoints(timeline: Timeline): readonly number[] {
  let points = pointsOf.get(timeline);
  if (!points) {
    points = merged([0], itemEdges(timeline));
    pointsOf.set(timeline, points);
  }
  return points;
}

/** How many of `points`, which are in order, are less than `frame`. */
function below(points: readonly number[], frame: number): number {
  let low = 0;
  let high = points.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (points[mid] < frame) low = mid + 1;
    else high = mid;
  }
  return low;
}

/** The last edit point before `frame`, or null where there is none. */
export function editPointBefore(timeline: Timeline, frame: number): number | null {
  const points = editPoints(timeline);
  const at = below(points, frame);
  return at > 0 ? points[at - 1] : null;
}

/** The first edit point after `frame`, or null where there is none. */
export function editPointAfter(timeline: Timeline, frame: number): number | null {
  const points = editPoints(timeline);
  let at = below(points, frame);
  while (at < points.length && points[at] <= frame) at++;
  return at < points.length ? points[at] : null;
}

/**
 * The start or end of a clip nearest `frame` on the tracks of picture and sound that are not
 * locked, or the first frame of the timeline where that is nearer; of two as near, the earlier.
 */
export function nearestClipEdge(timeline: Timeline, frame: number): number {
  let best = 0;
  const take = (cut: number) => {
    const distance = Math.abs(cut - frame);
    const old = Math.abs(best - frame);
    if (distance < old || (distance === old && cut < best)) best = cut;
  };
  for (const track of timeline.tracks) {
    if (track.kind === 'subtitle' || track.locked) continue;
    const { edges } = laneIndex(track.clips);
    const at = below(edges, frame);
    if (at > 0) take(edges[at - 1]);
    if (at < edges.length) take(edges[at]);
  }
  return best;
}

const countsOf = new WeakMap<Timeline, ReadonlyMap<number, number>>();

/** How many clips and subtitles of a timeline begin or end at each frame at which one does. */
function edgeCounts(timeline: Timeline): ReadonlyMap<number, number> {
  let counts = countsOf.get(timeline);
  if (!counts) {
    const made = new Map<number, number>();
    for (const track of timeline.tracks) for (const item of laneOf(track)) {
      made.set(item.start, (made.get(item.start) ?? 0) + 1);
      const end = item.start + item.length;
      made.set(end, (made.get(end) ?? 0) + 1);
    }
    countsOf.set(timeline, made);
    counts = made;
  }
  return counts;
}

/** The frames at which only things that are `excluded` begin or end; null where there are none. */
function edgesOfExcluded(timeline: Timeline, excluded: readonly string[]): ReadonlySet<number> | null {
  if (excluded.length === 0) return null;
  const skip = new Set(excluded);
  const taken = new Map<number, number>();
  const take = (item: Item) => {
    taken.set(item.start, (taken.get(item.start) ?? 0) + 1);
    const end = item.start + item.length;
    taken.set(end, (taken.get(end) ?? 0) + 1);
  };
  const locations = clipLocations(timeline);
  let found = 0;
  for (const id of skip) {
    const here = locations.get(id);
    if (here) { take(here.clip); found++; }
  }
  // What is left to find is a subtitle, which has no place among the clips.
  if (found < skip.size) for (const track of timeline.tracks) if (track.kind === 'subtitle') for (const cue of track.cues) if (skip.has(cue.id)) take(cue);
  const counts = edgeCounts(timeline);
  const gone = new Set<number>();
  for (const [frame, count] of taken) if (counts.get(frame) === count) gone.add(frame);
  return gone.size > 0 ? gone : null;
}

/**
 * The frames that something dragged on a timeline snaps to, in order and each once: its first
 * frame, the playhead, the In and Out points, the markers of the timeline, and the starts and
 * ends of every clip and subtitle but those `excluded` (what is dragged does not snap to where it
 * was). The starts and ends are read from what is kept of the timeline; only the list given back
 * is made anew.
 */
export function snapFrames(timeline: Timeline, excluded: readonly string[], playhead: number, marks: Marks): number[] {
  const others = [0, playhead];
  if (marks.in !== null) others.push(marks.in);
  if (marks.out !== null) others.push(marks.out);
  for (const marker of timeline.markers ?? []) others.push(marker.at);
  others.sort((a, b) => a - b);
  const gone = edgesOfExcluded(timeline, excluded);
  const edges = itemEdges(timeline);
  const all: number[] = [];
  const put = (frame: number) => { if (all.length === 0 || all[all.length - 1] !== frame) all.push(frame); };
  let i = 0;
  let j = 0;
  while (i < edges.length || j < others.length) {
    if (j >= others.length || (i < edges.length && edges[i] <= others[j])) {
      const edge = edges[i++];
      if (!gone?.has(edge)) put(edge);
    } else put(others[j++]);
  }
  return all;
}

const mediaOf = new WeakMap<readonly Media[], ReadonlyMap<string, Media>>();

/** The media of a project by its id, kept for as long as the list of media is the same list. */
export function mediaById(media: readonly Media[]): ReadonlyMap<string, Media> {
  let byId = mediaOf.get(media);
  if (!byId) {
    const made = new Map<string, Media>();
    // The first of an id is the one, as a search from the start finds it.
    for (const item of media) if (!made.has(item.id)) made.set(item.id, item);
    mediaOf.set(media, made);
    byId = made;
  }
  return byId;
}

/** Where the keyboard moves the choice of a clip to. */
export type ClipStep = 'previous' | 'next' | 'above' | 'below';

/**
 * The clip that the keyboard goes to from the clip `from`, as DaVinci Resolve moves a selection
 * with Command and the arrow keys (Reference Manual 20, "Selecting clips using the keyboard or
 * menu commands"): the clip before it or after it on its track, or the clip of the track above
 * or below, as the tracks are shown (`order`), that lies where it begins, or nearest to there.
 * Tracks that are locked or empty are passed over. From no clip, it is the clip at `frame`, the
 * playhead, or nearest to it, on the first track that has one there, else on the first with
 * clips. At an end it stays where it is; null where no clip can be chosen.
 */
export function stepClip(order: readonly Track[], locations: ReadonlyMap<string, Located>, from: string | null, to: ClipStep, frame: number): Located | null {
  const open = order.filter((track): track is ClipTrack => track.kind !== 'subtitle' && !track.locked && track.clips.length > 0);
  if (open.length === 0) return null;
  const on = (track: ClipTrack, at: number): Located => {
    const index = nearestItem(track.clips, at);
    return { clip: track.clips[index], track, index };
  };
  const here = from === null ? undefined : locations.get(from);
  if (!here) return on(open.find(track => itemAt(track.clips, frame) >= 0) ?? open[0], frame);
  if (to === 'previous' || to === 'next') {
    const index = here.index + (to === 'next' ? 1 : -1);
    const clip = here.track.clips[index];
    return clip ? { clip, track: here.track, index } : here;
  }
  // The tracks that can be gone to, by where they are shown: the nearest of them on that side.
  const row = order.findIndex(track => track.id === here.track.id);
  let beyond: ClipTrack | undefined;
  for (const track of open) {
    const at = order.indexOf(track);
    if (to === 'below' ? at > row && beyond === undefined : at < row) beyond = track;
  }
  return beyond ? on(beyond, here.clip.start) : here;
}
