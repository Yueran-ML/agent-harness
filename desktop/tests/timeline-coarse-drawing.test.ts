/**
 * The coarse drawing of a lane as it is worked out, with no page (`coarse.ts`, `useTrackWindow.ts`):
 * which lanes are drawn so and when they come back, what is painted, what a rubber band takes,
 * and which tracks the window of tracks holds.
 */
import { describe, expect, it } from 'vitest';
import type { Track } from '../src/studio/engine';
import { bandClips, COARSE, drawings, laneLoad, paintLane, trackAtY, type Brush, type LaneLoad, type LanePainting, type TimelineLayout } from '../src/studio/timeline/coarse';
import { TRACK_OVERSCAN, TRACK_STEP, trackStep, trackWindow, type Extent } from '../src/studio/timeline/useTrackWindow';
import { clip, timeline } from './timeline-fixture';

const NONE: ReadonlySet<string> = new Set();
const lane = (id: string, count: number, each: number): LaneLoad => ({ id, count, each });

/** A brush that writes down what it is asked to fill. */
function recording(): Brush & { filled: { x: number; y: number; wide: number; high: number; color: string; alpha: number }[]; cleared: number } {
  const brush = {
    fillStyle: '' as string | CanvasGradient | CanvasPattern, globalAlpha: 1, cleared: 0,
    filled: [] as { x: number; y: number; wide: number; high: number; color: string; alpha: number }[],
    clearRect() { brush.cleared++; brush.filled.length = 0; },
    fillRect(x: number, y: number, wide: number, high: number) { brush.filled.push({ x, y, wide, high, color: String(brush.fillStyle), alpha: brush.globalAlpha }); },
  };
  return brush;
}

const TONE = { body: 'body', edge: 'edge' };
const painting = (given: Partial<LanePainting> & Pick<LanePainting, 'items'>): LanePainting => ({
  from: 0, perFrame: 1, width: 1000, height: 72, ratio: 1, tone: () => TONE, chosen: () => false, chosenColor: 'chosen', ...given,
});

describe('which lanes are drawn coarsely', () => {
  it('counts what a lane has in the window, and the pixels that each has there', () => {
    const items = Array.from({ length: 1000 }, (_, i) => clip(`c${i}`, i * 30, 20));
    expect(laneLoad('v1', items, 0, 3000, 2)).toEqual({ id: 'v1', count: 100, each: (2990 - 0) * 2 / 100 });
    expect(laneLoad('v1', items, 40000, 50000, 2)).toEqual({ id: 'v1', count: 0, each: Infinity });
    // A long clip that begins before the window and ends after it is as wide as the window, not as itself.
    expect(laneLoad('v1', [clip('long', 0, 100000)], 500, 1500, 1)).toEqual({ id: 'v1', count: 1, each: 1000 });
  });

  it('takes a lane with many narrow clips, and neither one with few nor one whose clips are wide', () => {
    expect([...drawings(NONE, [lane('many', 400, 3), lane('few', COARSE.enterCount, 0.01), lane('wide', 100, COARSE.enterPx)])]).toEqual(['many']);
  });

  it('never takes a lane with sixty-four clips or fewer in the window, however far the timeline is zoomed out', () => {
    // What a short timeline has: all its few clips, at any zoom.
    for (const each of [1e-6, 0.5, 4, 40]) for (const count of [1, 20, 48, COARSE.enterCount]) {
      expect(drawings(NONE, [lane('v1', count, each)])).toBe(NONE);
    }
  });

  it('keeps a lane as it is between the two thresholds, so that a step of zoom out and one back change it at most once', () => {
    // Eighty clips of under thirty-two pixels each: more than sixty-four, and narrow.
    const coarse = drawings(NONE, [lane('v1', 80, 31.9)]);
    expect([...coarse]).toEqual(['v1']);
    // Zoomed in by a quarter: sixty-four clips of under forty-eight pixels each, it stays coarse; and a lane that was never coarse stays fine there.
    expect(drawings(coarse, [lane('v1', 64, 31.9 * 1.25)])).toBe(coarse);
    expect(drawings(NONE, [lane('v1', 64, 31.9 * 1.25)])).toBe(NONE);
    expect([...drawings(coarse, [lane('v1', 50, 48.1)])]).toEqual([]);
    // It comes back too where few are left in the window, however narrow.
    expect([...drawings(coarse, [lane('v1', COARSE.leaveCount - 1, 2)])]).toEqual([]);
    expect(drawings(coarse, [lane('v1', COARSE.leaveCount, 2)])).toBe(coarse);
  });

  it('holds what is drawn as elements under the budget: the lanes with the most go coarse, whatever they say of themselves', () => {
    // Twelve lanes of twenty to thirty-one clips of forty pixels each: none has many, none is narrow, and together they are 306 elements.
    const lanes = Array.from({ length: 12 }, (_, at) => lane(`a${at}`, 20 + at, 40));
    const coarse = drawings(NONE, lanes);
    const elements = lanes.filter(each => !coarse.has(each.id)).reduce((sum, each) => sum + each.count, 0);
    expect(elements).toBeLessThanOrEqual(COARSE.budget);
    expect([...coarse].sort()).toEqual(['a10', 'a11', 'a9']);
    // Looked at again with nothing changed, nothing changes: no lane goes back and forth.
    expect(drawings(coarse, lanes)).toBe(coarse);
    // They come back only where there is room for them well under the budget.
    // With a2 to a8 as elements, 175 of them, there is none; with a8 alone, there is for all three.
    expect(drawings(coarse, lanes.slice(2))).toBe(coarse);
    expect([...drawings(coarse, lanes.slice(8))]).toEqual([]);
  });

  it('is the same looked at twice, for any lanes: what it decides is settled', () => {
    let seed = 11;
    const next = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
    for (let round = 0; round < 200; round++) {
      const lanes = Array.from({ length: 1 + Math.floor(next() * 20) }, (_, at) => lane(`t${at}`, Math.floor(next() * 500), next() * 30));
      const before = new Set(lanes.filter(() => next() < 0.3).map(each => each.id));
      const once = drawings(before, lanes);
      expect(drawings(once, lanes)).toBe(once);
      const fine = lanes.filter(each => !once.has(each.id)).reduce((sum, each) => sum + each.count, 0);
      expect(fine).toBeLessThanOrEqual(COARSE.budget);
    }
  });

  it('leaves a lane that a pointer is pressed on as it is, coarse or not', () => {
    const coarse = drawings(NONE, [lane('v1', 400, 3), lane('v2', 400, 3)]);
    expect([...drawings(coarse, [lane('v1', 20, 60), lane('v2', 20, 60)], new Set(['v1']))]).toEqual(['v1']);
    expect([...drawings(NONE, [lane('v1', 400, 3), lane('v2', 400, 3)], new Set(['v1']))]).toEqual(['v2']);
  });
});

describe('what is painted of a lane', () => {
  it('paints a wide clip as a block with an edge, between four pixels from the top and four from the bottom', () => {
    const brush = recording();
    paintLane(brush, painting({ items: [clip('a', 10, 100)] }));
    expect(brush.cleared).toBe(1);
    expect(brush.filled).toEqual([
      { x: 10, y: 4, wide: 100, high: 64, color: 'edge', alpha: 1 },
      { x: 11, y: 5, wide: 98, high: 62, color: 'body', alpha: 1 },
    ]);
  });

  it('runs together the clips narrower than a few pixels where they touch, as one line in the colour of their edge', () => {
    const brush = recording();
    // A thousand clips of a frame each at a tenth of a pixel a frame, then a gap, then two more that touch.
    const items = [...Array.from({ length: 1000 }, (_, i) => clip(`c${i}`, i, 1)), clip('x', 2000, 5), clip('y', 2005, 5)];
    const filled = paintLane(brush, painting({ items, perFrame: 0.1 }));
    expect(filled).toBe(2);
    expect(brush.filled).toEqual([
      // Each is drawn at least a pixel wide, so the run ends a pixel after the last of them begins.
      { x: 0, y: 4, wide: 101, high: 64, color: 'edge', alpha: 1 },
      { x: 200, y: 4, wide: 2, high: 64, color: 'edge', alpha: 1 },
    ]);
  });

  it('paints only what lies in the canvas, and cuts a clip off at its sides', () => {
    const brush = recording();
    const items = [clip('before', 0, 50), clip('across', 90, 40), clip('in', 300, 20), clip('after', 5000, 100)];
    paintLane(brush, painting({ items, from: 100, width: 400 }));
    expect(brush.filled.map(({ x, wide, color }) => [x, wide, color])).toEqual([[0, 30, 'edge'], [0, 29, 'body'], [200, 20, 'edge'], [201, 18, 'body']]);
  });

  it('outlines a wide clip that is chosen and paints a narrow one whole in the colour of the choice, over the run that it is in', () => {
    const brush = recording();
    const items = [clip('wide', 0, 100), ...Array.from({ length: 50 }, (_, i) => clip(`n${i}`, 200 + i, 1))];
    paintLane(brush, painting({ items, chosen: item => item.id === 'wide' || item.id === 'n7' }));
    const chosen = brush.filled.filter(each => each.color === 'chosen');
    expect(chosen).toEqual([
      { x: 0, y: 4, wide: 100, high: 1, color: 'chosen', alpha: 1 }, { x: 0, y: 67, wide: 100, high: 1, color: 'chosen', alpha: 1 },
      { x: 0, y: 4, wide: 1, high: 64, color: 'chosen', alpha: 1 }, { x: 99, y: 4, wide: 1, high: 64, color: 'chosen', alpha: 1 },
      { x: 207, y: 4, wide: 1, high: 64, color: 'chosen', alpha: 1 },
    ]);
    // The run under it is one line still, and what is chosen is painted after it.
    expect(brush.filled.filter(each => each.x === 200)).toEqual([{ x: 200, y: 4, wide: 50, high: 64, color: 'edge', alpha: 1 }]);
    expect(brush.filled.findIndex(each => each.color === 'chosen')).toBeGreaterThan(brush.filled.findIndex(each => each.x === 200));
  });

  it('paints a clip that is off dimmed, in a run of its own, and each kind in its own colours', () => {
    const brush = recording();
    const items = [clip('a', 0, 1), clip('off', 1, 1), clip('b', 2, 1), clip('title', 3, 1)];
    paintLane(brush, painting({ items, dimmed: item => item.id === 'off', tone: item => (item.id === 'title' ? { body: 'title', edge: 'title-edge' } : TONE) }));
    expect(brush.filled.map(({ x, wide, color, alpha }) => [x, wide, color, alpha])).toEqual([[0, 1, 'edge', 1], [1, 1, 'edge', 0.4], [2, 1, 'edge', 1], [3, 1, 'title-edge', 1]]);
    expect(brush.globalAlpha).toBe(1);
  });

  it('paints a transition as a tick at its cut and a marker as a tick at the top, in their colours, and none out of the canvas', () => {
    const brush = recording();
    paintLane(brush, painting({ items: [], ticks: [{ at: 50, color: 'mark', where: 'middle' }, { at: 80, color: '#3b82f6', where: 'top' }, { at: 5000, color: 'mark', where: 'middle' }] }));
    expect(brush.filled).toEqual([
      { x: 49, y: 31, wide: 2, high: 10, color: 'mark', alpha: 1 },
      { x: 79, y: 0, wide: 3, high: 6, color: '#3b82f6', alpha: 1 },
    ]);
  });

  it('paints at the pixels of the screen where a pixel of the page is more than one', () => {
    const brush = recording();
    paintLane(brush, painting({ items: [clip('a', 10, 100)], perFrame: 2, width: 2000, height: 144, ratio: 2 }));
    expect(brush.filled).toEqual([
      { x: 20, y: 8, wide: 200, high: 128, color: 'edge', alpha: 1 },
      { x: 22, y: 10, wide: 196, high: 124, color: 'body', alpha: 1 },
    ]);
  });
});

describe('the tracks under a pointer and a rubber band', () => {
  const t = timeline([clip('a', 0, 10), clip('b', 10, 10), clip('c', 50, 10)]);
  t.tracks.push({ id: 'v2', kind: 'video', name: 'V2', enabled: true, locked: false, transitions: [], clips: [clip('d', 5, 10)] });
  t.tracks.push({ id: 'a1', kind: 'audio', name: 'A1', enabled: true, locked: true, transitions: [], clips: [clip('e', 0, 100)] });
  t.tracks.push({ id: 's1', kind: 'subtitle', name: 'S1', enabled: true, locked: false, language: 'en', cues: [{ id: 'q', start: 0, length: 100, text: 'Hello' }] });
  const order: Track[] = [t.tracks[3], t.tracks[1], t.tracks[0], t.tracks[2]];
  // The subtitles, then V2 with a keyframe track of 40 pixels open under it, then V1 and A1.
  const layout: TimelineLayout = { tracks: order, rows: new Map([['s1', { top: 30, height: 72 }], ['v2', { top: 102, height: 72 }], ['v1', { top: 214, height: 72 }], ['a1', { top: 286, height: 72 }]]) };

  it('finds the track that lies at a pixel of the content, the room of its keyframe tracks with it, and none on the ruler or below the last', () => {
    expect([0, 29, 30, 101, 102, 173, 174, 213, 214, 285, 286, 357, 358].map(y => trackAtY(layout, y))).toEqual(
      [undefined, undefined, 's1', 's1', 'v2', 'v2', 'v2', 'v2', 'v1', 'v1', 'a1', 'a1', undefined]);
  });

  it('takes the clips that the band crosses on the tracks that it crosses, not those of locked tracks or subtitles', () => {
    expect(bandClips(layout, { from: 8, to: 12, top: 110, bottom: 250 })).toEqual(['d', 'a', 'b']);
    expect(bandClips(layout, { from: 8, to: 12, top: 220, bottom: 400 })).toEqual(['a', 'b']);
    expect(bandClips(layout, { from: 20, to: 49.9, top: 0, bottom: 400 })).toEqual([]);
    // A band with no width takes what its line crosses, and one that only touches the top of a row does not take the row.
    expect(bandClips(layout, { from: 55, to: 55, top: 214, bottom: 215 })).toEqual(['c']);
    expect(bandClips(layout, { from: 0, to: 100, top: 0, bottom: 102 })).toEqual([]);
  });
});

describe('the window of tracks', () => {
  // Sixty tracks of 72 pixels under a ruler of 30, the tenth of them 200 high.
  const extents: Extent[] = [];
  for (let at = 0, top = 30; at < 60; at++) { const high = at === 9 ? 200 : 72; extents.push({ top, bottom: top + high }); top += high; }

  it('holds the tracks in view and those within reach above and below, whatever their heights', () => {
    const drawn = (top: number, height: number | null) => {
      const { first, end } = trackWindow(extents, top, height);
      const low = top - TRACK_OVERSCAN;
      const high = top + TRACK_STEP + (height ?? 800) + TRACK_OVERSCAN;
      expect(extents.map((_, at) => at >= first && at < end)).toEqual(extents.map(each => each.bottom > low && each.top < high));
      return end - first;
    };
    expect(drawn(0, 700)).toBeLessThan(15);
    for (const top of [0, 96, 960, 2880, 4320]) expect(drawn(top, 700)).toBeLessThan(18);
    expect(drawn(0, null)).toBeLessThan(18);
  });

  it('holds every track where the view has no height, as before there was a window', () => {
    expect(trackWindow(extents, 960, 0)).toEqual({ first: 0, end: 60 });
  });

  it('moves by steps, so that a scroll within a step draws nothing again', () => {
    expect([0, 1, 95, 96, 191, 192, -5].map(trackStep)).toEqual([0, 0, 0, 96, 96, 192, 0]);
    expect(trackWindow(extents, trackStep(100), 700)).toEqual(trackWindow(extents, trackStep(190), 700));
  });
});
