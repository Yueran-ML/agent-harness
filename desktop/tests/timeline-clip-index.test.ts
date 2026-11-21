/**
 * What the timeline looks up among all its clips (`clipIndex.ts`): each answer is held to what
 * going through every clip gives, on a timeline as long as a film, and what is kept is kept by
 * the list of clips and by the timeline, so that an edit of one track works out that track alone.
 */
import { describe, expect, it } from 'vitest';
import type { ClipTrack, SubtitleTrack, Timeline } from '../src/studio/engine';
import {
  editPointAfter, editPointBefore, editPoints, itemAt, itemEdges, itemNear, laneIndex, laneRange, mediaById, nearestClipEdge, nearestItem, snapFrames, stepClip,
} from '../src/studio/timeline/clipIndex';
import { duration, snapPoints, visible } from '../src/studio/timeline/geometry';
import { editCommand, nearestCut } from '../src/studio/timeline/editKeys';
import { clipLocations, editingSelection, linkedClips } from '../src/studio/timeline/selection';
import { snapCandidates, type Marks } from '../src/studio/timeline/snap';
import { clip, media, timeline } from './timeline-fixture';
import { clipCount, FILM_L, FILM_XL, filmTimeline } from './timeline-perf-fixture';

const NO_MARKS: Marks = { in: null, out: null };

/** The frames that a drag snaps to, as they were gathered before there was an index: every clip and subtitle gone through, and the whole put in order. */
function gathered(of: Timeline, excluded: readonly string[], playhead: number, marks: Marks): number[] {
  const skip = new Set(excluded);
  const points = new Set([0, playhead]);
  if (marks.in !== null) points.add(marks.in);
  if (marks.out !== null) points.add(marks.out);
  for (const marker of of.markers ?? []) points.add(marker.at);
  for (const track of of.tracks) for (const item of track.kind === 'subtitle' ? track.cues : track.clips) if (!skip.has(item.id)) {
    points.add(item.start); points.add(item.start + item.length);
  }
  return [...points].sort((a, b) => a - b);
}

/** The edit point nearest a frame, as it was found before: every clip of the tracks that are not locked gone through. */
function nearestGoneThrough(of: Timeline, frame: number): number {
  let best = 0;
  for (const track of of.tracks) {
    if (track.kind === 'subtitle' || track.locked) continue;
    for (const each of track.clips) for (const cut of [each.start, each.start + each.length]) {
      const distance = Math.abs(cut - frame);
      const old = Math.abs(best - frame);
      if (distance < old || (distance === old && cut < best)) best = cut;
    }
  }
  return best;
}

describe('the shapes of a film', () => {
  it('are the same at every run, have the clips and tracks of their size, and lie in order without overlapping', () => {
    for (const [shape, tracks] of [[FILM_L, 32], [FILM_XL, 60]] as const) {
      const film = filmTimeline(shape, 7);
      expect(film).toEqual(filmTimeline(shape, 7));
      expect(film).not.toEqual(filmTimeline(shape, 8));
      expect(clipCount(film)).toBe(shape.videoClips + shape.audioClips);
      expect(film.tracks.filter(track => track.kind !== 'subtitle')).toHaveLength(tracks);
      expect(duration(film)).toBeLessThanOrEqual(shape.frames);
      expect(duration(film)).toBeGreaterThan(shape.frames * 0.9);
      for (const track of film.tracks) {
        const items = track.kind === 'subtitle' ? track.cues : track.clips;
        expect(laneIndex(items).ordered).toBe(true);
        expect(items.every(item => item.length >= 1)).toBe(true);
      }
    }
  });
});

describe('the index of a lane', () => {
  const film = filmTimeline(FILM_L, 3);
  const lane = (film.tracks[0] as ClipTrack).clips;

  it('gives the clips of a window that going through them all gives, at every zoom', () => {
    for (const wide of [1, 71, 4000, 216000]) for (let from = -50; from < 216000; from += 9973) {
      const { first, end } = laneRange(lane, from, from + wide);
      expect(lane.slice(first, end)).toEqual(lane.filter(each => each.start < from + wide && each.start + each.length > from));
      expect(lane.slice(first, end)).toEqual(visible(lane, from, from + wide));
    }
    expect(laneRange(lane, 500, 500)).toEqual({ first: 0, end: 0 });
  });

  it('finds the clip at a frame, none in a gap, and the nearest within reach of a press', () => {
    const items = [clip('a', 0, 10), clip('b', 10, 5), clip('c', 40, 10)];
    expect([0, 9, 9.99, 10, 14, 15, 39, 40, 49, 50].map(frame => itemAt(items, frame))).toEqual([0, 0, 0, 1, 1, -1, -1, 2, 2, -1]);
    // A press two frames after `b` ends is a press on `b` where it reaches that far, and on nothing where it does not.
    expect(itemNear(items, 17, 3)).toBe(1);
    expect(itemNear(items, 17, 1)).toBe(-1);
    expect(itemNear(items, 38, 3)).toBe(2);
    // Of two as near, the earlier.
    expect(itemNear(items, 27.5, 13)).toBe(1);
    expect(nearestItem(items, 1000)).toBe(2);
    expect(nearestItem([], 5)).toBe(-1);
    for (let frame = 0; frame < 216000; frame += 4999) {
      const at = itemAt(lane, frame);
      const found = lane.findIndex(each => each.start <= frame && frame < each.start + each.length);
      expect(at).toBe(found);
    }
  });

  it('is kept by the list of clips: the same list is not gone through twice, and another list is', () => {
    const items = [clip('a', 0, 10), clip('b', 10, 5)];
    expect(laneIndex(items)).toBe(laneIndex(items));
    expect(laneIndex([...items])).not.toBe(laneIndex(items));
    expect(laneIndex(items).edges).toEqual([0, 10, 15]);
  });

  it('says of a list that is out of order that it is, and still gives its edges in order', () => {
    const items = [clip('b', 100, 10), clip('a', 0, 10), clip('c', 5, 200)];
    const index = laneIndex(items);
    expect(index.ordered).toBe(false);
    expect(index.edges).toEqual([0, 5, 10, 100, 110, 205]);
  });
});

describe('what is kept of a timeline', () => {
  const film = filmTimeline(FILM_L, 5);

  it('has the edit points that going through every clip gives, and goes from one to the next as the arrow keys do', () => {
    expect([...editPoints(film)]).toEqual(snapPoints(film));
    expect(editPoints(film)).toBe(editPoints(film));
    const points = snapPoints(film);
    for (const frame of [0, 1, 777, 100000, 215999, 300000]) {
      expect(editPointBefore(film, frame)).toBe([...points].reverse().find(point => point < frame) ?? null);
      expect(editPointAfter(film, frame)).toBe(points.find(point => point > frame) ?? null);
    }
    const context = { timeline: film, revision: 1, selected: [], linked: true, targets: { video_track: 'v0', audio_track: 'a0' }, marks: NO_MARKS, frame: 777, focus: 'timeline' as const, source: null };
    expect(editCommand({ kind: 'cut', direction: 1 }, context)).toEqual({ kind: 'seek', monitor: 'timeline', frame: points.find(point => point > 777) });
    expect(editCommand({ kind: 'cut', direction: -1 }, context)).toEqual({ kind: 'seek', monitor: 'timeline', frame: [...points].reverse().find(point => point < 777) });
  });

  it('gives a drag the frames to snap to that going through every clip gives, with and without the clips dragged', () => {
    const marked: Timeline = { ...film, markers: [{ id: 'm1', at: 4321, length: 0, color: 'red', name: '', note: '' }] };
    const some = (marked.tracks[0] as ClipTrack).clips.slice(10, 14).map(each => each.id);
    const cue = (marked.tracks.at(-1) as SubtitleTrack).cues[3].id;
    for (const [excluded, playhead, marks] of [
      [[], 0, NO_MARKS], [[], 1234.5, { in: 100, out: 5000 }], [some, 99, NO_MARKS], [[...some, cue, 'nobody'], 5, { in: null, out: 77 }],
    ] as [string[], number, Marks][]) {
      expect(snapFrames(marked, excluded, playhead, marks)).toEqual(gathered(marked, excluded, playhead, marks));
      expect(snapCandidates(marked, excluded, playhead, marks)).toEqual(gathered(marked, excluded, playhead, marks));
    }
  });

  it('keeps an edge that a clip dragged shares with a clip that stays, and drops one that only it has', () => {
    const t = timeline([clip('a', 0, 10), clip('b', 10, 10), clip('c', 30, 10)]);
    expect(snapFrames(t, ['b'], 0, NO_MARKS)).toEqual([0, 10, 30, 40]);
    expect(snapFrames(t, ['c'], 0, NO_MARKS)).toEqual([0, 10, 20]);
    expect(snapFrames(t, ['a', 'b'], 7, NO_MARKS)).toEqual([0, 7, 30, 40]);
    // The list is made anew for each drag: changing it changes nothing that is kept.
    snapFrames(t, [], 0, NO_MARKS).length = 0;
    expect(snapFrames(t, [], 0, NO_MARKS)).toEqual([0, 10, 20, 30, 40]);
  });

  it('finds the edit point nearest the playhead that going through every clip finds, locked tracks left out', () => {
    const locked: Timeline = { ...film, tracks: film.tracks.map((track, at) => (at === 0 ? { ...track, locked: true } : track)) };
    for (const of of [film, locked]) for (let frame = 0; frame < 220000; frame += 3331) {
      expect(nearestClipEdge(of, frame)).toBe(nearestGoneThrough(of, frame));
      expect(nearestCut(of, frame)).toBe(nearestGoneThrough(of, frame));
    }
  });

  it('works out again only the track that an edit changed', () => {
    const before = film.tracks.map(track => laneIndex(track.kind === 'subtitle' ? track.cues : track.clips));
    const edges = itemEdges(film);
    // An edit makes a new timeline with a new track where the track changed, and every other track is the one it was.
    const changed = film.tracks[1] as ClipTrack;
    const edited: Timeline = { ...film, tracks: film.tracks.map(track => (track === changed ? { ...changed, clips: changed.clips.slice(1) } : track)) };
    const after = edited.tracks.map(track => laneIndex(track.kind === 'subtitle' ? track.cues : track.clips));
    expect(after.map((index, at) => index === before[at])).toEqual(film.tracks.map((_, at) => at !== 1));
    expect(itemEdges(edited)).not.toBe(edges);
    expect([...editPoints(edited)]).toEqual(snapPoints(edited));
    // A track that is locked, and no more, keeps its list of clips, and what is kept of it.
    const lockedOnly: Timeline = { ...film, tracks: film.tracks.map((track, at) => (at === 2 ? { ...track, locked: true } : track)) };
    expect(laneIndex((lockedOnly.tracks[2] as ClipTrack).clips)).toBe(before[2]);
  });

  it('finds media by its id as a search from the start does, and keeps the map for the list', () => {
    const list = [media, { ...media, id: 'm2', name: 'Second' }, { ...media, id: 'm2', name: 'Shadowed' }];
    expect(mediaById(list).get('m2')?.name).toBe('Second');
    expect(mediaById(list).get('nobody')).toBeUndefined();
    expect(mediaById(list)).toBe(mediaById(list));
  });
});

describe('a choice of thousands of clips', () => {
  it('takes in the clips linked to it as it did, in the same order', () => {
    const t = timeline([clip('a', 0, 10, { link: 'g1' }), clip('b', 10, 10), clip('c', 20, 10, { link: 'g2' })]);
    t.tracks.push({ id: 'a1', kind: 'audio', name: 'A1', enabled: true, locked: false, transitions: [],
      clips: [clip('sa', 0, 10, { link: 'g1' }), clip('sc', 20, 10, { link: 'g2' }), clip('sd', 40, 10)] });
    expect(linkedClips(t, ['c', 'a'], true)).toEqual(['c', 'a', 'sa', 'sc']);
    expect(linkedClips(t, ['b', 'b', 'nobody'], true)).toEqual(['b']);
    expect(linkedClips(t, ['a'], false)).toEqual(['a']);
    expect(editingSelection(t, ['a', 'sd'])).toEqual(['a', 'sd']);
  });

  it('is linked and kept in a time that grows with it, not with its square', () => {
    // Every clip is linked to the clips at its place on the other tracks: the clips of the track that has the most, chosen, take in all the others.
    const plain = filmTimeline(FILM_XL, 2);
    const film: Timeline = { ...plain, tracks: plain.tracks.map(track => (track.kind === 'subtitle' ? track
      : { ...track, clips: track.clips.map((each, at) => ({ ...each, link: `l${at}` })) })) };
    const every = [...clipLocations(film).keys()];
    const fullest = film.tracks.flatMap(track => (track.kind === 'subtitle' ? [] : [track.clips])).sort((a, b) => b.length - a.length)[0];
    const began = performance.now();
    expect(linkedClips(film, fullest.map(each => each.id), true)).toHaveLength(every.length);
    expect(editingSelection(film, every)).toHaveLength(every.length);
    // Twenty thousand clips, each asked of a list of twenty thousand, would be four hundred million comparisons: seconds, not this.
    expect(performance.now() - began).toBeLessThan(1500);
  });
});

describe('the choice moved by the keyboard', () => {
  const t = timeline([clip('a', 0, 10), clip('b', 10, 10), clip('c', 50, 10)]);
  t.tracks.push({ id: 'v2', kind: 'video', name: 'V2', enabled: true, locked: false, transitions: [], clips: [clip('d', 5, 10), clip('e', 48, 4)] });
  t.tracks.push({ id: 'v3', kind: 'video', name: 'V3', enabled: true, locked: true, transitions: [], clips: [clip('f', 0, 100)] });
  t.tracks.push({ id: 'v4', kind: 'video', name: 'V4', enabled: true, locked: false, transitions: [], clips: [] });
  t.tracks.push({ id: 'a1', kind: 'audio', name: 'A1', enabled: true, locked: false, transitions: [], clips: [clip('g', 52, 30)] });
  // As the timeline shows them: the tracks of picture from the last to the first, then those of sound.
  const order = [t.tracks[3], t.tracks[2], t.tracks[1], t.tracks[0], t.tracks[4]];
  const go = (from: string | null, to: Parameters<typeof stepClip>[3], frame = 0) => stepClip(order, clipLocations(t), from, to, frame)?.clip.id ?? null;

  it('goes to the clip before and after on its track, and stays at the ends', () => {
    expect([go('b', 'previous'), go('b', 'next'), go('a', 'previous'), go('c', 'next')]).toEqual(['a', 'c', 'a', 'c']);
  });

  it('goes to the clip of the track above or below that lies where it begins, or nearest, past tracks that are locked or empty', () => {
    expect(go('c', 'above')).toBe('e');
    expect(go('a', 'above')).toBe('d');
    expect(go('d', 'below')).toBe('a');
    expect(go('c', 'below')).toBe('g');
    expect(go('g', 'below')).toBe('g');
    // V3 is locked and V4 has no clip: there is nothing above V2 to go to.
    expect(go('d', 'above')).toBe('d');
  });

  it('begins, with no clip chosen, at the clip under the playhead on the first track that has one there', () => {
    expect(go(null, 'next', 7)).toBe('d');
    expect(go(null, 'next', 30)).toBe('d');
    expect(go(null, 'previous', 55)).toBe('c');
    expect(stepClip([order[0], order[1]], clipLocations(t), null, 'next', 0)).toBeNull();
  });
});
