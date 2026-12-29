// @vitest-environment jsdom
/**
 * The Magic Mask palette of the Color page (video spec §14.1, §14.2, §17.6; Reference Manual 20, pp. 3201–3228): the mask of a corrector
 * as the palette reads and changes it, where a point of the viewer lies on the upright picture of the clip's source, the runs of frames
 * tracked, and the palette mounted in the palettes of the page with a fake engine and fake video jobs: clicks on the viewer sent as the
 * mask whole and the frame under them asked at once, clicks dragged and chosen, strokes of paint, the tracking controls, the click list,
 * the settings of the node in their gestures, the parts of a person, and where the palette cannot mask.
 *
 * The numbers that these tests rely on are the code's own (none is a guess of a measure):
 *
 * | what | value | where |
 * |---|---|---|
 * | how near a press takes a click | 10 pixels of the screen | `viewer.ts` `REACH_PX` |
 * | the brush at first | 0.03 of the height | `viewer.ts` `BRUSH.first` |
 * | the points of a stroke, at least apart | 0.002 | `viewer.ts` `STROKE_STEP` |
 * | Smart Refine for a pixel dragged | 0.005 | `Settings.tsx` |
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AiContextOf, type AiContext } from '../src/studio/ai/context';
import { subjectMatches, type VideoJob, type VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import { MagicMaskContext, useMagicMaskPage, type MaskPageGiven } from '../src/studio/color/ai/magicMask/page';
import {
  DEFAULT_FINESSE, MOST_CLICKS, MOST_OBJECTS, MOST_STROKE_POINTS, clickFrames, maskPatch, newMask, readMask, seriesKey, strokePoints, withClick,
  withoutClick, withoutFrame, withStroke, type Mask,
} from '../src/studio/color/ai/magicMask/mask';
import { canvasOf, placedAt, sharesOf, sourceFrameOf, sourceRangeOf, timelineFrameOf, uprightSize } from '../src/studio/color/ai/magicMask/place';
import { mergeRuns, runNear, within } from '../src/studio/color/ai/magicMask/runs';
import { begun, ended, overlayOf, seenOf, went, type Seen } from '../src/studio/color/ai/magicMask/viewer';
import { fullCorrector } from '../src/studio/color/corrector';
import { Palettes } from '../src/studio/color/Palettes';
import type { ViewerPicker } from '../src/studio/color/pickers';
import type { EditedNode } from '../src/studio/color/useNodeEdit';
import {
  firstComposition, mergePatch, type Clip, type Corrector, type EngineEvent, type GradeNode, type Media, type Project, type Target, type ViewPointer,
} from '../src/studio/engine';
import type { VideoJobAsk, VideoJobFinished } from '../src/studio/videoAiEngine';
import type { MaskClick } from '../src/studio/videoAiModel';
import { likeABrowser } from './mounted';
import { clip, media, timeline } from './timeline-fixture';

const rect = (left: number, top: number, w: number, h: number) => ({ left, top, width: w, height: h, right: left + w, bottom: top + h, x: left, y: top, toJSON() {} });
const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });
beforeEach(() => {
  likeABrowser();
  vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    if (this.classList.contains('magic-mask-lane')) return rect(0, 0, 300, 12);
    return rect(0, 0, 600, 300);
  });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const TARGET: Target = { level: 'clip', timeline: 't1', clip: 'c1' };
const NODE_TARGET = { grade: TARGET, node: 'n1' };
const ALL_MODELS = ['edgetam_video', 'sam21_tiny_video', 'selfie_multiclass', 'face_mesh', 'pose_full'];
const close = (value: number, wanted: number, tolerance = 1e-9) => Math.abs(value - wanted) <= tolerance;
const byTest = (name: string) => document.querySelector<HTMLElement>(`[data-test="${name}"]`);

const click = (frame: number, x: number, y: number, add = true): MaskClick => ({ frame, x, y, add });
/** A mask of objects of these clicks, as the engine writes one: its settings at their defaults left out. */
const written = (...objects: MaskClick[][]) => ({ objects: objects.map((clicks, at) => ({ id: `o${at + 1}`, clicks })), quality: 'faster' });

describe('the mask of a corrector as the palette reads it', () => {
  it('reads every setting, at its default where the node leaves it out or writes null', () => {
    const read = readMask({ magic_mask: { ...written([click(3, 0.5, 0.5)]), refine: null, finesse: { radius: 4 }, parts: ['hair', 'face'] } });
    expect(read).toEqual({
      objects: [{ id: 'o1', clicks: [click(3, 0.5, 0.5)], strokes: [] }], quality: 'faster', refine: 0, invert: false,
      finesse: { ...DEFAULT_FINESSE, radius: 4 }, parts: ['face', 'hair'], generation: 0,
    });
    // No mask, a mask taken away (the copy holds the null that was sent), and one of no object are none.
    expect(readMask({})).toBeNull();
    expect(readMask({ magic_mask: null })).toBeNull();
    expect(readMask({ magic_mask: { objects: [], quality: 'better' } })).toBeNull();
    // Parts that are none of the list, or none at all, keep the objects whole.
    expect(readMask({ magic_mask: { ...written([click(0, 0, 0)]), parts: [] } })!.parts).toBeNull();
  });

  it('writes a new mask as the engine writes it, and takes back with null what a change no longer sets', () => {
    const first = newMask('o1', click(10, 0.25, 0.5), 'faster');
    expect(maskPatch(first, null)).toEqual(written([click(10, 0.25, 0.5)]));
    const refined: Mask = { ...first, quality: 'better', refine: 0.3, invert: true, finesse: { ...DEFAULT_FINESSE, blur: 12 }, parts: ['face'], generation: 2 };
    expect(maskPatch(refined, first)).toEqual({
      ...written([click(10, 0.25, 0.5)]), quality: 'better', refine: 0.3, invert: true, finesse: { ...DEFAULT_FINESSE, blur: 12 }, parts: ['face'], generation: 2,
    });
    // Back to the defaults: each is null, which the engine reads as its default.
    expect(maskPatch(first, refined)).toEqual({ ...written([click(10, 0.25, 0.5)]), refine: null, invert: null, finesse: null, parts: null, generation: null });
    // A mask of no object is taken away.
    expect(maskPatch(null, first)).toBeNull();
    // Strokes are written only on the objects that have some.
    const painted = withStroke(first, 'o1', { frame: 10, add: false, size: 0.05, points: [[0.1, 0.1], [0.2, 0.2]] });
    expect('mask' in painted && maskPatch(painted.mask, first)).toEqual({
      objects: [{ id: 'o1', clicks: [click(10, 0.25, 0.5)], strokes: [{ frame: 10, add: false, size: 0.05, points: [[0.1, 0.1], [0.2, 0.2]] }] }], quality: 'faster',
    });
  });

  it('adds a click to the object chosen, makes a new object of one for none, and refuses beyond the bounds of the engine', () => {
    const first = withClick(null, null, click(1, 0.1, 0.1), 'better');
    expect(first).toEqual({ mask: newMask('o1', click(1, 0.1, 0.1), 'better'), object: 'o1' });
    const mask = (first as { mask: Mask }).mask;
    expect(withClick(mask, 'o1', click(1, 0.2, 0.2, false), mask.quality)).toMatchObject({ object: 'o1', mask: { objects: [{ clicks: [click(1, 0.1, 0.1), click(1, 0.2, 0.2, false)] }] } });
    expect(withClick(mask, null, click(2, 0.3, 0.3), mask.quality)).toMatchObject({ object: 'o2', mask: { objects: [{ id: 'o1' }, { id: 'o2', clicks: [click(2, 0.3, 0.3)] }] } });
    // Eight objects, sixty-four clicks to an object, and clicks on sixty-four frames at most.
    const eight: Mask = { ...mask, objects: Array.from({ length: MOST_OBJECTS }, (_, at) => ({ id: `o${at + 1}`, clicks: [click(1, 0.5, 0.5)], strokes: [] })) };
    expect(withClick(eight, null, click(1, 0.4, 0.4), eight.quality)).toEqual({ refused: 'objects' });
    const full: Mask = { ...mask, objects: [{ id: 'o1', clicks: Array.from({ length: MOST_CLICKS }, () => click(1, 0.5, 0.5)), strokes: [] }] };
    expect(withClick(full, 'o1', click(1, 0.4, 0.4), full.quality)).toEqual({ refused: 'clicks' });
    const spread: Mask = { ...mask, objects: Array.from({ length: 4 }, (_, object) => ({ id: `o${object + 1}`,
      clicks: Array.from({ length: 16 }, (_, at) => click(object * 16 + at, 0.5, 0.5)), strokes: [] })) };
    expect(clickFrames(spread)).toHaveLength(64);
    expect(withClick(spread, 'o1', click(1000, 0.4, 0.4), spread.quality)).toEqual({ refused: 'frames' });
    expect(withClick(spread, 'o1', click(3, 0.4, 0.4), spread.quality)).not.toHaveProperty('refused');
    // Paint needs an object to fix.
    expect(withStroke(null, null, { frame: 0, add: true, size: 0.03, points: [[0, 0]] })).toEqual({ refused: 'no_object' });
  });

  it('takes an object away with its last click, and the mask with its last object', () => {
    const mask: Mask = { ...newMask('o1', click(1, 0.1, 0.1), 'faster'), objects: [
      { id: 'o1', clicks: [click(1, 0.1, 0.1)], strokes: [] }, { id: 'o2', clicks: [click(2, 0.2, 0.2), click(5, 0.3, 0.3)], strokes: [] }] };
    expect(withoutClick(mask, 'o1', 0)!.objects.map(object => object.id)).toEqual(['o2']);
    expect(withoutClick(withoutClick(mask, 'o1', 0)!, 'o2', 0)!.objects[0].clicks).toEqual([click(5, 0.3, 0.3)]);
    expect(withoutFrame(mask, 2, 'clicks')!.objects[1].clicks).toEqual([click(5, 0.3, 0.3)]);
    expect(withoutFrame(newMask('o1', click(4, 0, 0), 'faster'), 4, 'clicks')).toBeNull();
    expect(withoutClick(newMask('o1', click(4, 0, 0), 'faster'), 'o1', 0)).toBeNull();
  });

  it('keys its tracks by the clicks, the quality and the generation, and not by what is done to the matte after', () => {
    const mask = newMask('o1', click(1, 0.1, 0.1), 'faster');
    expect(seriesKey(null)).toBe('');
    expect(seriesKey({ ...mask, refine: 0.2, invert: true, finesse: { ...DEFAULT_FINESSE, blur: 3 }, parts: ['hat'] })).toBe(seriesKey(mask));
    const painted = withStroke(mask, 'o1', { frame: 1, add: true, size: 0.03, points: [[0, 0]] }) as { mask: Mask };
    expect(seriesKey(painted.mask)).toBe(seriesKey(mask));
    expect(seriesKey({ ...mask, quality: 'better' })).not.toBe(seriesKey(mask));
    expect(seriesKey({ ...mask, generation: 1 })).not.toBe(seriesKey(mask));
    expect(seriesKey((withClick(mask, 'o1', click(1, 0.3, 0.3), mask.quality) as { mask: Mask }).mask)).not.toBe(seriesKey(mask));
  });

  it('keeps the points of a stroke apart, its last always, within the shares of the engine and at most as many as it takes', () => {
    expect(strokePoints([[0.1, 0.1], [0.1005, 0.1], [0.2, 0.1], [0.2001, 0.1]], 0.002)).toEqual([[0.1, 0.1], [0.2, 0.1], [0.2001, 0.1]]);
    expect(strokePoints([[-0.5, 0.5], [1.5, 0.5]], 0.002)).toEqual([[-0.1, 0.5], [1.1, 0.5]]);
    const long = Array.from({ length: 10000 }, (_, at): [number, number] => [at / 10000, 0.5]);
    expect(strokePoints(long, 0)).toHaveLength(MOST_STROKE_POINTS);
  });
});

describe('where a point of the viewer lies on the picture of the clip', () => {
  const on = (fields: Partial<Clip> = {}, video: Partial<NonNullable<Media['facts']['video']>> = {}, canvas: [number, number] = [1920, 1080], at = 0) => {
    const shown: Media = { ...media, facts: { ...media.facts, video: { ...media.facts.video!, ...video } } };
    return placedAt(clip('c1', 0, 100, fields), shown, { num: 25, den: 1 }, canvas, at)!;
  };

  it('is the share of the picture fitted to the canvas, in its middle, black about one of another shape', () => {
    const same = on();
    expect(sharesOf(same, [960, 540])).toEqual([0.5, 0.5]);
    expect(canvasOf(same, [0.25, 0.75])).toEqual([480, 810]);
    // 4:3 on 16:9: black at its left and right.
    const narrow = on({}, { width: 1440, height: 1080 });
    expect(sharesOf(narrow, [240, 0])).toEqual([0, 0]);
    expect(sharesOf(narrow, [1680, 1080])).toEqual([1, 1]);
  });

  it('is of the picture upright, turned as its media says', () => {
    expect(uprightSize({ width: 1920, height: 1080, rotation: 90 })).toEqual([1080, 1920]);
    expect(uprightSize({ width: 1920, height: 1080, rotation: -90 })).toEqual([1080, 1920]);
    expect(uprightSize({ width: 1920, height: 1080, rotation: 180 })).toEqual([1920, 1080]);
    const phone = on({}, { rotation: 90 });
    // 1080 × 1920 upright, fitted 607.5 wide in the middle of 1920.
    const [x, y] = sharesOf(phone, [656.25, 0]);
    expect(close(x, 0) && close(y, 0)).toBe(true);
    const [right, bottom] = sharesOf(phone, [1263.75, 1080]);
    expect(close(right, 1) && close(bottom, 1)).toBe(true);
  });

  it('follows the transform of the clip at the frame: moved by shares of the canvas, made larger and turned about its middle', () => {
    const moved = on({ transform: { x: 0.25, y: 0, scale: 0.5, rotation: 0, opacity: 1 } });
    expect(sharesOf(moved, [1440, 540])).toEqual([0.5, 0.5]);
    expect(sharesOf(moved, [960, 270])).toEqual([0, 0]);
    // A quarter turn clockwise: the top left corner of a 2:1 frame goes to the top right of its square (geometry.rs).
    const turned = on({ transform: { x: 0, y: 0, scale: 1, rotation: 90, opacity: 1 } }, { width: 100, height: 50 }, [100, 100]);
    const corner = sharesOf(turned, [75, 0]);
    expect(close(corner[0], 0) && close(corner[1], 0)).toBe(true);
    const far = sharesOf(turned, [25, 100]);
    expect(close(far[0], 1) && close(far[1], 1)).toBe(true);
    // Each way and back.
    const odd = on({ transform: { x: -0.1, y: 0.2, scale: 1.7, rotation: 33, opacity: 1 } });
    const [sx, sy] = sharesOf(odd, canvasOf(odd, [0.3, 0.8]));
    expect(close(sx, 0.3) && close(sy, 0.8)).toBe(true);
    // A setting with keys is read at the frame that its keys count.
    const keyed = on({ transform: { x: { keys: [{ frame: 0, value: 0, interp: 'linear' }, { frame: 100, value: 0.5, interp: 'linear' }] }, y: 0, scale: 1, rotation: 0, opacity: 1 } }, {}, [1920, 1080], 50);
    expect(sharesOf(keyed, [960 + 0.25 * 1920, 540])).toEqual([0.5, 0.5]);
  });

  it('is at the source frame that the clip shows, and back to the first frame of the timeline that shows it', () => {
    const rate = { num: 25, den: 1 };
    const fast = clip('c1', 40, 100, { speed: { num: 2, den: 1 } });
    expect(sourceFrameOf(fast, media, rate, 50)).toBe(20);
    expect(timelineFrameOf(fast, media, rate, 20)).toBe(50);
    expect(sourceRangeOf(clip('c1', 0, 100), media, rate)).toEqual([0, 99]);
    // A still has one picture: frame 0, at no frame of its own.
    const still: Media = { ...media, facts: { ...media.facts, video: { ...media.facts.video!, still: true } } };
    expect(sourceFrameOf(fast, still, rate, 70)).toBe(0);
    expect(timelineFrameOf(fast, still, rate, 0)).toBeNull();
    expect(sourceRangeOf(fast, still, rate)).toEqual([0, 0]);
  });
});

describe('the runs of frames tracked', () => {
  it('are joined where they meet, gone to about the playhead, and kept within a clip', () => {
    expect(mergeRuns([[5, 9], [0, 2]], [[3, 4], [20, 30]], undefined)).toEqual([[0, 9], [20, 30]]);
    expect(mergeRuns([[4, 2]])).toEqual([]);
    expect(runNear([[0, 9], [20, 30]], 5)).toEqual([0, 9]);
    expect(runNear([[0, 9], [20, 30]], 15)).toEqual([20, 30]);
    expect(runNear([], 15)).toBeNull();
    expect(within([[0, 9], [20, 30]], 5, 25)).toEqual([[5, 9], [20, 25]]);
  });
});

/** A pointer of the viewer at a point of a frame of the timeline 1920 × 1080. */
const pointer = (kind: ViewPointer['kind'], x: number, y: number, fields: Partial<ViewPointer> = {}, frame = 10): ViewPointer => ({
  kind, monitor: 'timeline', button: kind === 'move' ? null : 'left', buttons: kind === 'up' ? [] : ['left'], x, y, inside: true,
  window: { x, y }, shift: false, ctrl: false, alt: false,
  snapshot: { revision: 1, timeline: 't1', frame, canvas: [1920, 1080], ready: true, editable: true, comparison: 'off' },
  ...fields,
});

describe('a press of a tool on the viewer', () => {
  const where = { timeline: timeline([clip('c1', 0, 100)]), clip: clip('c1', 0, 100), media, frame: 10 };

  it('is read at the source frame shown, in shares, and not where the picture is of another clip or beyond its shares', () => {
    const seen = seenOf(pointer('down', 480, 270), where) as Seen;
    expect(seen.frame).toBe(10);
    expect(seen.shares).toEqual([0.25, 0.25]);
    expect(seenOf(pointer('down', 480, 270, {}, 150), where)).toBe('elsewhere');
    expect(seenOf(pointer('down', 480, 270, { snapshot: { revision: 1, timeline: 't9', frame: 10, canvas: [1920, 1080], ready: true, editable: true, comparison: 'off' } }), where)).toBe('elsewhere');
    expect(seenOf(pointer('down', -400, 270), where)).toBe('outside');
    expect(seenOf(pointer('down', 480, 270, { x: null }), where)).toBeNull();
  });

  it('makes a click where it was pressed, moves or chooses one that it pressed on, and draws a stroke', () => {
    const seen = seenOf(pointer('down', 480, 270), where) as Seen;
    const later = seenOf(pointer('move', 960, 540), where) as Seen;
    expect(ended(went(begun('click_subtract', seen, null), later), 'click_subtract', 0.03)).toEqual({ kind: 'click', click: click(10, 0.25, 0.25, false) });
    // Pressed a little beside a click: a press that does not move chooses it; one that moves drags it by as much as the pointer went.
    const on = { object: 'o2', index: 1, click: click(10, 0.375, 0.25) };
    expect(ended(begun('click_add', seen, on), 'click_add', 0.03)).toEqual({ kind: 'chose', object: 'o2', index: 1 });
    expect(ended(went(begun('click_add', seen, on), seen), 'click_add', 0.03)).toEqual({ kind: 'chose', object: 'o2', index: 1 });
    expect(ended(went(begun('click_add', seen, on), later), 'click_add', 0.03)).toEqual({ kind: 'moved', object: 'o2', index: 1, x: 0.625, y: 0.5 });
    expect(ended(went(begun('paint_add', seen, on), later), 'paint_add', 0.07)).toEqual({ kind: 'stroke', stroke: { frame: 10, add: true, size: 0.07, points: [[0.25, 0.25], [0.5, 0.5]] } });
  });

  it('draws the clicks and strokes of the frame over the picture: a key for one that adds, a tick for one that takes away', () => {
    const placed = placedAt(where.clip, media, where.timeline.rate, [1920, 1080], 10)!;
    const mask: Mask = { ...newMask('o1', click(10, 0.5, 0.5), 'faster'), objects: [
      { id: 'o1', clicks: [click(10, 0.5, 0.5), click(10, 0.25, 0.5, false), click(11, 0.1, 0.1)], strokes: [{ frame: 10, add: true, size: 0.03, points: [[0, 0], [1, 1]] }] }] };
    expect(overlayOf(placed, mask, 10, null, null)).toEqual({
      canvas: [1920, 1080], lines: [[[0, 0], [1920, 1080]]], dots: [{ kind: 'tick', at: [[480, 540]] }, { kind: 'key', at: [[960, 540]] }],
    });
    // The click chosen is the active one, and a frame with nothing is drawn with nothing.
    expect(overlayOf(placed, mask, 11, null, { object: 'o1', index: 2, click: click(11, 0.1, 0.1) })!.dots).toEqual([{ kind: 'active', at: [[192, 108]] }]);
    expect(overlayOf(placed, mask, 12, null, null)).toBeNull();
  });
});

/** The page's side of the palette, made by the page's own hook; the tool that took the viewer is kept where the test reads it. */
function Page({ given, viewer, children }: { given: MaskPageGiven; viewer: { tool: ViewerPicker | null }; children: ReactNode }) {
  const { page, tool } = useMagicMaskPage(given);
  viewer.tool = tool;
  return <MagicMaskContext.Provider value={page}>{children}</MagicMaskContext.Provider>;
}

/** A video job of the node, as the studio's jobs show it. */
const job = (fields: Partial<VideoJob> = {}): VideoJob => ({
  job: 'vj7', kind: 'magic_mask', subject: { timeline: 't1', clip: 'c1', node: 'n1' }, lane: 'gpu', state: 'running', stage: 'tracking', share: 0.4,
  own: false, outcome: null, cancelling: false, ...fields,
});

/**
 * The palettes of the Color page with the Magic Mask palette shown, on the node n1 of the grade of clip c1 (at frame 10 of the
 * timeline, which shows source frame 10), whose params are `params`; an engine that applies `set_node` to it and answers
 * `video.series` with `series`; and video jobs that keep what is asked.
 */
function mount(given: {
  params?: Record<string, unknown>; clip?: Partial<Clip>; target?: Target; photo?: boolean; media?: Media | null; series?: [number, number][];
  installed?: string[]; jobs?: VideoJob[]; frame?: number;
} = {}) {
  let node: GradeNode = { id: 'n1', kind: 'corrector', label: '', enabled: true, params: mergePatch(fullCorrector({}), given.params ?? {}) as Corrector };
  let revision = 1;
  let frame = given.frame ?? 10;
  let highlight = false;
  const listeners = new Set<(event: EngineEvent) => void>();
  const bridge = {
    call: vi.fn(async (method: string, sent?: Record<string, unknown>) => {
      if (method === 'transaction.apply') {
        for (const op of sent!.ops as { op: string; params?: Record<string, unknown> }[]) {
          if (op.op === 'set_node' && op.params) node = { ...node, params: mergePatch(node.params, op.params) } as GradeNode;
        }
        revision += 1;
        return { ok: true as const, result: { revision, done: sent!.ops, next_id: 9, names: {}, clamped: [] } };
      }
      if (method === 'video.series') return { ok: true as const, result: { series: [{ media: 'm1', done: given.series ?? [] }] } };
      if (method === 'ai.models') {
        return { ok: true as const, result: { runtime: {}, runtimes: [], models: (given.installed ?? ALL_MODELS).map(id => ({ id, state: 'installed' })) } };
      }
      if (method === 'view.overlay') return { ok: true as const, result: { monitor: 'timeline', lines: 0, dots: 0 } };
      return { ok: true as const, result: {} };
    }),
    onEvent: vi.fn((listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; }),
  };
  const asked: VideoJobAsk[] = [];
  const finished = new Set<(told: VideoJobFinished) => void>();
  let jobs: VideoJob[] = given.jobs ?? [];
  const ask = vi.fn(async (wanted: VideoJobAsk) => { asked.push(wanted); return `vj${asked.length}`; });
  const cancel = vi.fn();
  const handle = (): VideoJobsHandle => ({
    jobs, ask, cancel, dismiss: vi.fn(), of: query => jobs.filter(each => subjectMatches(each.subject, query)),
    onFinished: (listener) => { finished.add(listener); return () => { finished.delete(listener); }; },
  });
  const openSettings = vi.fn();
  const onSeek = vi.fn((to: number) => { frame = to; });
  const onHighlight = vi.fn((on: boolean) => { highlight = on; });
  const viewer: { tool: ViewerPicker | null } = { tool: null };
  const shown = clip('c1', 0, 100, given.clip);
  const line = timeline([shown]);
  const tree = () => {
    const edited: EditedNode = { bridge, session: 1, revision, target: given.target ?? TARGET, node, frame, onFailure: vi.fn(), clip: 'c1', timelineFrame: frame };
    const project: Project = { schema: 6, next_id: 10, bins: [], media: [media], timelines: [line], groups: [] };
    const ctx: AiContext = {
      bridge, session: 1, revision, project, onProblem: vi.fn(), openWindow: vi.fn(), openSettings, jobs: handle(),
    };
    const page: MaskPageGiven = {
      edited, timeline: line, clip: shown, media: given.media === undefined ? media : given.media, photo: given.photo ?? false, frame, onSeek,
      highlight, onHighlight,
    };
    return <AiContextOf.Provider value={ctx}><Page given={page} viewer={viewer}>
      <Palettes merged={false} left="primaries" center="magic_mask" last="center" right="scopes" onLeft={() => {}} onCenter={() => {}} onRight={() => {}}
        edited={edited} />
    </Page></AiContextOf.Provider>;
  };
  const view = render(tree());
  const transactions = () => bridge.call.mock.calls.filter(([method]) => method === 'transaction.apply')
    .map(([, each]) => each as { revision: number; ops: { op: string; grade?: Target; id?: string; params: Record<string, unknown> }[]; gesture?: { id: string; end?: boolean } });
  return {
    bridge, viewer, asked, ask, cancel, openSettings, onSeek, onHighlight,
    /** The transactions that are steps: none of a gesture, or the one that ends it. */
    sent: () => transactions().filter(each => each.gesture === undefined || each.gesture.end === true),
    previews: () => transactions().filter(each => each.gesture !== undefined && each.gesture.end !== true),
    params: () => node.params as unknown as Record<string, unknown>,
    /** The copy of the project has what the engine applied. */
    sync: async () => { view.rerender(tree()); await settle(); },
    /** The playhead moved to a frame of the timeline. */
    seek: async (to: number) => { frame = to; view.rerender(tree()); await settle(); },
    /** The jobs of the studio as they are now, the copy drawn again with them. */
    setJobs: async (now: VideoJob[]) => { jobs = now; view.rerender(tree()); await settle(); },
    finish: async (told: VideoJobFinished) => { await act(async () => { for (const listener of [...finished]) listener(told); }); await settle(); },
    /** The viewer hands the tool of the palette a pointer event. */
    point: async (event: ViewPointer) => { await act(async () => { viewer.tool?.onPointer(event); }); await settle(); },
    press: async (x: number, y: number, to?: [number, number]) => {
      await act(async () => { viewer.tool?.onPointer(pointer('down', x, y)); });
      if (to) await act(async () => { viewer.tool?.onPointer(pointer('move', to[0], to[1])); });
      await act(async () => { viewer.tool?.onPointer(pointer('up', to?.[0] ?? x, to?.[1] ?? y)); });
      await settle();
    },
  };
}

describe('the Magic Mask palette', () => {
  it('takes the viewer, and makes a mask of a click: sent whole as one step, then the frame under it asked of the engine at once', async () => {
    const palette = mount();
    await settle();
    expect(byTest('magic-mask-empty')).not.toBeNull();
    expect(palette.viewer.tool).not.toBeNull();
    expect(palette.viewer.tool!.cursor).toBe('crosshair');
    await palette.press(960, 270);
    const sent = palette.sent();
    expect(sent).toHaveLength(1);
    expect(sent[0].ops).toEqual([{ op: 'set_node', grade: TARGET, id: 'n1', params: { magic_mask: written([click(10, 0.5, 0.25)]) } }]);
    // Asked once the copy of the project has the mask, not before.
    expect(palette.asked).toEqual([]);
    await palette.sync();
    expect(palette.asked).toEqual([{ kind: 'magic_mask', target: NODE_TARGET, direction: 'frame', frame: 10 }]);
    // The runs of its tracks are read of the engine by the job that would make them.
    const series = palette.bridge.call.mock.calls.filter(([method]) => method === 'video.series').map(([, each]) => each);
    expect(series.at(-1)).toEqual({ job: { kind: 'magic_mask', target: NODE_TARGET, direction: 'both', frame: 10 } });
  });

  it('adds a click that takes away with the minus tool, to the object chosen', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5)]) } });
    await settle();
    fireEvent.click(screen.getByRole('radio', { name: 'Click to Subtract' }));
    await palette.press(480, 540);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: written([click(10, 0.5, 0.5), click(10, 0.25, 0.5, false)]) });
    await palette.sync();
    expect(palette.asked.at(-1)).toEqual({ kind: 'magic_mask', target: NODE_TARGET, direction: 'frame', frame: 10 });
  });

  it('drags a click where it is pressed, and a press that does not move chooses it in the list', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5)]) } });
    await settle();
    await palette.press(962, 541);
    expect(palette.sent()).toEqual([]);
    expect(document.querySelector('[data-test="magic-mask-click"][aria-selected="true"]')).not.toBeNull();
    await palette.press(960, 540, [1152, 540]);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: written([click(10, 0.6, 0.5)]) });
  });

  it('makes a new object of the next click after Add Object, and refuses a click beyond what an object takes', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5)]) } });
    await settle();
    fireEvent.click(byTest('magic-mask-add-object')!);
    expect(byTest('magic-mask-object-new')).not.toBeNull();
    await palette.press(192, 108);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: written([click(10, 0.5, 0.5)], [click(10, 0.1, 0.1)]) });
    cleanup();
    const full = mount({ params: { magic_mask: written(Array.from({ length: MOST_CLICKS }, () => click(10, 0.5, 0.5))) } });
    await settle();
    await full.press(192, 108);
    expect(full.sent()).toEqual([]);
    expect(byTest('magic-mask-said')!.textContent).toBe('An object has at most 64 clicks.');
  });

  it('keeps its tool and the object chosen as the playhead moves, and clicks on the frame that the viewer then shows', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5)], [click(10, 0.7, 0.7)]) } });
    await settle();
    fireEvent.click(byTest('magic-mask-object-o2')!);
    fireEvent.click(screen.getByRole('radio', { name: 'Click to Subtract' }));
    await palette.seek(20);
    expect(screen.getByRole('radio', { name: 'Click to Subtract' }).getAttribute('aria-checked')).toBe('true');
    expect(byTest('magic-mask-object-o2')!.getAttribute('aria-pressed')).toBe('true');
    await palette.point(pointer('down', 192, 108, {}, 20));
    await palette.point(pointer('up', 192, 108, {}, 20));
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: written([click(10, 0.5, 0.5)], [click(10, 0.7, 0.7), click(20, 0.1, 0.1, false)]) });
  });

  it('says why a press on another clip or beyond the picture is not taken', async () => {
    const palette = mount({ clip: {}, media: { ...media, facts: { ...media.facts, video: { ...media.facts.video!, width: 1440, height: 1080 } } } });
    await settle();
    await palette.press(10, 540);
    expect(byTest('magic-mask-said')!.textContent).toBe('A click outside the picture is not taken.');
    await palette.point(pointer('down', 960, 540, {}, 300));
    expect(byTest('magic-mask-said')!.textContent).toBe('The picture shown is not of this clip, so the click was not taken.');
    expect(palette.sent()).toEqual([]);
  });

  it('paints a stroke of the brush on the object chosen, which fixes its frame alone and asks no tracking', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5)]) } });
    await settle();
    fireEvent.click(screen.getByRole('radio', { name: 'Paint to Subtract' }));
    expect(byTest('magic-mask-paint')).not.toBeNull();
    await palette.press(0, 0, [960, 540]);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { objects: [{ id: 'o1', clicks: [click(10, 0.5, 0.5)],
      strokes: [{ frame: 10, add: false, size: 0.03, points: [[0, 0], [0.5, 0.5]] }] }], quality: 'faster' } });
    await palette.sync();
    expect(palette.asked).toEqual([]);
  });

  it('tracks from the playhead in each direction, steps the playhead with one frame, and stops what runs', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5)]) } });
    await settle();
    expect(screen.getByRole('button', { name: 'Stop Tracking' }).hasAttribute('disabled')).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: 'Track Forward' }));
    fireEvent.click(screen.getByRole('button', { name: 'Track Reverse' }));
    fireEvent.click(screen.getByRole('button', { name: 'Track Forward and Reverse' }));
    fireEvent.click(screen.getByRole('button', { name: 'Track One Frame Forward' }));
    await settle();
    expect(palette.asked).toEqual(['forward', 'reverse', 'both', 'one_forward'].map(direction => ({ kind: 'magic_mask', target: NODE_TARGET, direction, frame: 10 })));
    expect(palette.onSeek).toHaveBeenLastCalledWith(11);
    // While one runs, Stop alone is on, and the palette says how far it has come.
    await palette.setJobs([job()]);
    expect(screen.getByRole('button', { name: 'Track Forward' }).hasAttribute('disabled')).toBe(true);
    expect(byTest('magic-mask-progress')!.textContent).toBe('Tracking 40%');
    fireEvent.click(screen.getByRole('button', { name: 'Stop Tracking' }));
    expect(palette.cancel).toHaveBeenCalledWith('vj7');
  });

  it('draws the frames tracked and the reference frames in the click list, and goes to the ends of the tracked area and to the reference', async () => {
    const palette = mount({ params: { magic_mask: written([click(30, 0.5, 0.5), click(30, 0.2, 0.2, false)]) }, series: [[0, 20], [40, 60]], frame: 50 });
    await settle();
    const overall = byTest('magic-mask-overall')!;
    expect([...overall.querySelectorAll('[data-test="magic-mask-run"]')].map(each => [Number(each.getAttribute('data-from')), Number(each.getAttribute('data-to'))]))
      .toEqual([[0, 20], [40, 60]]);
    expect([...overall.querySelectorAll('[data-test="magic-mask-mark"]')].map(each => each.getAttribute('data-frame'))).toEqual(['30']);
    expect(document.querySelectorAll('[data-test="magic-mask-click"]')).toHaveLength(2);
    fireEvent.click(screen.getByRole('button', { name: 'Go To First Frame of Tracked Area' }));
    expect(palette.onSeek).toHaveBeenLastCalledWith(40);
    fireEvent.click(screen.getByRole('button', { name: 'Go To Last Frame of Tracked Area' }));
    expect(palette.onSeek).toHaveBeenLastCalledWith(60);
    fireEvent.click(screen.getByRole('button', { name: 'Go To Reference Frame' }));
    expect(palette.onSeek).toHaveBeenLastCalledWith(30);
    // A press on a lane moves the playhead to the frame there: half of 100 frames.
    fireEvent.pointerDown(overall.querySelector('[data-test="magic-mask-lane"]')!, { button: 0, clientX: 150, clientY: 5 });
    expect(palette.onSeek).toHaveBeenLastCalledWith(50);
    // A tracking that runs adds what it has made to them.
    await palette.setJobs([job({ done: [[21, 25]] })]);
    expect([...byTest('magic-mask-overall')!.querySelectorAll('[data-test="magic-mask-run"]')].map(each => each.getAttribute('data-to'))).toEqual(['25', '60']);
  });

  it('deletes a click and an object from the list, and the mask with the last', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5), click(12, 0.2, 0.2)], [click(10, 0.7, 0.7)]) } });
    await settle();
    fireEvent.click(screen.getAllByRole('button', { name: /^Delete Click/ })[1]);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: written([click(10, 0.5, 0.5)], [click(10, 0.7, 0.7)]) });
    await palette.sync();
    fireEvent.click(byTest('magic-mask-object-o2')!);
    fireEvent.click(byTest('magic-mask-delete-object')!);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: written([click(10, 0.5, 0.5)]) });
    await palette.sync();
    fireEvent.click(screen.getAllByRole('button', { name: /^Delete Click/ })[0]);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: null });
  });

  it('switches Faster and Better, takes Smart Refine with Better alone, and sends a drag of it in a gesture', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5)]) } });
    await settle();
    expect(screen.getByRole('textbox', { name: 'Smart Refine' }).hasAttribute('disabled')).toBe(true);
    expect(byTest('magic-mask-refine-hint')).not.toBeNull();
    fireEvent.click(screen.getByRole('radio', { name: 'Better' }));
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { quality: 'better' } });
    await palette.sync();
    // Better tracks with another model: the frame under the pointer is asked again.
    expect(palette.asked.at(-1)).toEqual({ kind: 'magic_mask', target: NODE_TARGET, direction: 'frame', frame: 10 });
    const name = document.querySelector<HTMLElement>('[data-field="magic_mask.refine"] .color-number-name')!;
    fireEvent.pointerDown(name, { button: 0, pointerId: 1, clientX: 100, clientY: 5 });
    fireEvent.pointerMove(name, { pointerId: 1, clientX: 120, clientY: 5 });
    fireEvent.pointerMove(name, { pointerId: 1, clientX: 140, clientY: 5 });
    fireEvent.pointerUp(name, { pointerId: 1, clientX: 140, clientY: 5 });
    await settle();
    expect(palette.previews().length).toBeGreaterThan(0);
    expect(palette.previews().every(each => each.ops[0].params.magic_mask !== undefined)).toBe(true);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { refine: 0.2 } });
    // Back to Faster, Smart Refine goes with it, as the engine takes none of Faster.
    await palette.sync();
    fireEvent.click(screen.getByRole('radio', { name: 'Faster' }));
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { quality: 'faster', refine: 0 } });
  });

  it('inverts the mask, shows it by the viewer’s Highlight, and sets and resets Matte Finesse', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5)]) } });
    await settle();
    fireEvent.click(byTest('magic-mask-invert')!);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { invert: true } });
    fireEvent.click(byTest('magic-mask-overlay')!);
    expect(palette.onHighlight).toHaveBeenCalledWith(true);
    await palette.sync();
    fireEvent.change(byTest('magic-mask-shape')!, { target: { value: 'grow' } });
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { finesse: { shape: 'grow' } } });
    await palette.sync();
    const box = screen.getByRole('textbox', { name: 'Iterations' });
    fireEvent.doubleClick(box);
    fireEvent.change(box, { target: { value: '3.4' } });
    fireEvent.keyDown(box, { key: 'Enter' });
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { finesse: { iterations: 3 } } });
    await palette.sync();
    fireEvent.click(byTest('magic-mask-finesse-reset')!);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { finesse: null } });
    // The engine's tracks are made again (Clear Tracking raises the generation).
    await palette.sync();
    fireEvent.change(byTest('magic-mask-options')!, { target: { value: 'clear_tracking' } });
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { generation: 1 } });
    await palette.sync();
    fireEvent.change(byTest('magic-mask-options')!, { target: { value: 'clear_all' } });
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: null });
  });

  it('keeps the parts of a person that are chosen, and asks for the parts of the frames tracked as they are first chosen', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5)]) }, series: [[0, 20]] });
    await settle();
    fireEvent.click(byTest('magic-mask-part-face')!);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { parts: ['face'] } });
    expect(palette.asked.at(-1)).toEqual({ kind: 'parts', target: NODE_TARGET, frames: [0, 20] });
    await palette.sync();
    fireEvent.click(byTest('magic-mask-part-hair')!);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { parts: ['face', 'hair'] } });
    // With parts, a tracking that ends asks for the parts of the frames it reached.
    await palette.sync();
    const asked = palette.asked.length;
    await palette.finish({ job: 'vj7', kind: 'magic_mask', subject: { timeline: 't1', clip: 'c1', node: 'n1' }, outcome: 'done', result: { done: [[10, 40]] } });
    expect(palette.asked.slice(asked)).toEqual([{ kind: 'parts', target: NODE_TARGET, frames: [10, 40] }]);
    // A change waits for the copy of the project to have the one before it, and goes on from what that made.
    fireEvent.click(byTest('magic-mask-part-face')!);
    await palette.sync();
    fireEvent.click(byTest('magic-mask-part-hair')!);
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ magic_mask: { parts: null } });
  });

  it('says when the model of its quality is not installed, with the way to the AI models, and why a job of it failed', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5)]) }, installed: ['edgetam_video'] });
    await settle();
    expect(byTest('magic-mask-model')).toBeNull();
    fireEvent.click(screen.getByRole('radio', { name: 'Better' }));
    await palette.sync();
    expect(byTest('magic-mask-model')!.textContent).toContain('The model of this quality is not installed.');
    fireEvent.click(byTest('magic-mask-model')!.querySelector('button[data-model="sam21_tiny_video"]')!);
    expect(palette.openSettings).toHaveBeenCalledWith('ai', 'sam21_tiny_video');
    await palette.finish({ job: 'vj7', kind: 'magic_mask', subject: { timeline: 't1', clip: 'c1', node: 'n1' }, outcome: 'failed', reason: 'model',
      result: { model: 'sam21_tiny_video' } });
    expect(byTest('magic-mask-failure')!.textContent).toContain('A model that this needs is not installed.');
  });

  it('keeps its controls on a clip with a composition of its own, and says to use the Fusion page’s node', async () => {
    mount({ params: { magic_mask: written([click(10, 0.5, 0.5)]) }, clip: { fusion: firstComposition() } });
    await settle();
    expect(byTest('magic-mask-composition')!.textContent).toBe(
      'This clip has a composition of its own, so the AI nodes of the Color page do nothing on it. Use the Magic Mask node of the Fusion page.');
    expect(screen.getByRole('button', { name: 'Track Forward' }).hasAttribute('disabled')).toBe(false);
    expect(screen.getByRole('radio', { name: 'Click to Add' }).hasAttribute('disabled')).toBe(false);
  });

  it.each([
    [{ target: { level: 'timeline', timeline: 't1' } as Target }, 'Magic Mask works on the grade of a clip, not on that of a timeline or a group.'],
    [{ photo: true }, 'Photos are not masked by Magic Mask.'],
    [{ media: null, clip: { source: { kind: 'color' as const, color: '#ff0000ff' } } }, 'Magic Mask works on clips of media, not on titles, colors or nested timelines.'],
  ])('says why it masks nothing where it cannot, and leaves the viewer as it is (%#)', async (given, sentence) => {
    const palette = mount(given);
    await settle();
    expect(byTest('magic-mask-why')!.textContent).toBe(sentence);
    expect(palette.viewer.tool).toBeNull();
    expect(byTest('magic-mask-toolbar')).toBeNull();
  });

  it('gives the viewer back as its tool is put away, and draws the clicks of the frame over the picture', async () => {
    const palette = mount({ params: { magic_mask: written([click(10, 0.5, 0.5), click(10, 0.25, 0.5, false)]) } });
    await settle();
    const overlays = palette.bridge.call.mock.calls.filter(([method]) => method === 'view.overlay').map(([, each]) => each);
    expect(overlays.at(-1)).toEqual({ monitor: 'timeline', overlay: { canvas: [1920, 1080], lines: [], dots: [{ kind: 'tick', at: [[480, 540]] }, { kind: 'key', at: [[960, 540]] }] } });
    fireEvent.click(screen.getByRole('radio', { name: 'Click to Add' }));
    expect(palette.viewer.tool).toBeNull();
    cleanup();
    await settle();
    expect(palette.bridge.call.mock.calls.filter(([method]) => method === 'view.overlay').at(-1)![1]).toEqual({ monitor: 'timeline', overlay: null });
  });
});
