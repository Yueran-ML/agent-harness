// @vitest-environment jsdom
/**
 * A click with Control on a Mac on the curves of the Color page and on the marks of its Keyframe Editor (`src/studio/color/Curves`,
 * `KeyframesPanel`). On a Mac the left button pressed with Control is the right one: the page is told of the press of the left button
 * with Control, of the menu at once, and of the release, and of no click. Such a press adds, drags and chooses nothing and moves no
 * playhead, as a press of the right button does not, and what it opens does what a right click opens. On Windows a press with Ctrl does
 * what a press without it does.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useCallback, useMemo } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { fullCorrector } from '../src/studio/color/corrector';
import { keyClockOf } from '../src/studio/color/keyFrames';
import { KeyframesPanel } from '../src/studio/color/KeyframesPanel';
import { LANES_WIDTH, keyRange, rowMiddle, xOfFrame, type KeySpan } from '../src/studio/color/keyTracks';
import { withKeyframe } from '../src/studio/color/nodeKeys';
import { Palettes } from '../src/studio/color/Palettes';
import { useGradeEditing } from '../src/studio/color/useGradeEditing';
import { useKeyframeEditing } from '../src/studio/color/useKeyframes';
import { emptyGrade, mergePatch, type Corrector, type Grade, type GradeNode, type Target } from '../src/studio/engine';
import { clip, media } from './timeline-fixture';
import { likeABrowser } from './mounted';

const rect = (left: number, top: number, w: number, h: number) => ({ left, top, width: w, height: h, right: left + w, bottom: top + h, x: left, y: top, toJSON() {} });
const settle = () => act(async () => { for (let i = 0; i < 15; i++) await Promise.resolve(); });
const TARGET: Target = { level: 'clip', timeline: 't1', clip: 'c1' };
const onPlatform = (platform: string) => vi.stubGlobal('columbina', { platform });

beforeEach(() => {
  likeABrowser();
  vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
  vi.stubGlobal('cancelAnimationFrame', () => {});
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

/**
 * A press of the left button with Control on a Mac, as Chromium tells the page of it there: the press, the menu at once, and the
 * release, with no click; the pointer is moved to `to` before it is let go.
 */
function controlPress(target: Element, from: { clientX: number; clientY: number }, to = from) {
  fireEvent.pointerDown(target, { button: 0, buttons: 1, pointerId: 1, ctrlKey: true, ...from });
  fireEvent.contextMenu(target, { button: 0, ctrlKey: true, ...from });
  if (to !== from) fireEvent.pointerMove(target, { buttons: 1, pointerId: 1, ctrlKey: true, ...to });
  fireEvent.pointerUp(target, { button: 0, pointerId: 1, ctrlKey: true, ...to });
}

describe('the curves of the Color page', () => {
  beforeEach(() => {
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.classList.contains('color-curve-area')) return this.dataset.kind === 'custom' ? rect(0, 0, 200, 200) : rect(0, 0, 300, 100);
      return rect(0, 0, 600, 300);
    });
  });

  /** The palettes over a corrector whose params are `params` (as a patch of a new one), with the Curves palette shown; an engine that applies `set_node`. */
  function mount(params: unknown = {}) {
    let node: GradeNode = { id: 'n1', kind: 'corrector', label: '', enabled: true, params: mergePatch(fullCorrector({}), params) as Corrector };
    let revision = 1;
    const bridge = {
      call: vi.fn(async (method: string, sent?: Record<string, unknown>) => {
        if (method !== 'transaction.apply') return { ok: true as const, result: {} };
        const [op] = sent!.ops as { params: Record<string, unknown> }[];
        node = { ...node, params: mergePatch(node.params, op.params) } as GradeNode;
        revision += 1;
        return { ok: true as const, result: { revision, done: [op], next_id: 9, names: {}, clamped: [] } };
      }),
    };
    render(<Palettes merged={false} left="primaries" center="curves" last="left" right="scopes" onLeft={() => {}} onCenter={() => {}} onRight={() => {}}
      edited={{ bridge, revision, target: TARGET, node, frame: 0, onFailure: vi.fn() }} />);
    // Every transaction sent, those drawn as a drag goes included.
    const sent = () => bridge.call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, each]) => each as { ops: { params: unknown }[]; gesture?: { end?: boolean } });
    // The steps among them: an edit made at once, or the last of a drag.
    return { sent, steps: () => sent().filter(each => each.gesture === undefined || each.gesture.end === true) };
  }
  const editor = () => document.querySelector<HTMLElement>('[data-test="curve-editor"]')!;
  const ganged = (points: number[][]) => ({ curves: { y: { points }, r: { points }, g: { points }, b: { points } } });

  it('add no point on a Mac where they are pressed with Control, drag none, and take the point pressed away, as a right click does', async () => {
    onPlatform('darwin');
    const plain = mount();
    // (100, 60) of 200 × 200 is where a click adds the point (0.5, 0.7).
    controlPress(editor(), { clientX: 100, clientY: 60 });
    await settle();
    expect(plain.sent()).toEqual([]);
    cleanup();
    // The point (0.5, 0.6) is at (100, 80): pressed with Control and moved, it is taken away and not dragged.
    const shaped = mount(ganged([[0, 0], [0.5, 0.6], [1, 1]]));
    controlPress(editor(), { clientX: 100, clientY: 80 }, { clientX: 110, clientY: 40 });
    await settle();
    expect(shaped.sent().map(each => [each.ops[0].params, each.gesture])).toEqual([[ganged([[0, 0], [1, 1]]), undefined]]);
  });

  it('add a point on Windows where they are clicked with Ctrl, as a click without it does', async () => {
    onPlatform('win32');
    const curves = mount();
    fireEvent.pointerDown(editor(), { button: 0, buttons: 1, pointerId: 1, ctrlKey: true, clientX: 100, clientY: 60 });
    fireEvent.pointerUp(editor(), { button: 0, pointerId: 1, ctrlKey: true, clientX: 100, clientY: 60 });
    await settle();
    expect(curves.steps().map(each => each.ops[0].params)).toEqual([ganged([[0, 0], [0.5, 0.7], [1, 1]])]);
  });
});

describe('the Keyframe Editor of the Color page', () => {
  beforeEach(() => {
    // The lanes of the editor, an SVG, are not laid out, and are as wide as they are until measured.
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(rect(0, 0, 600, 300) as DOMRect);
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(600);
  });

  const RATE = { num: 25, den: 1 };
  const corrector = (id: string): GradeNode => ({ id, kind: 'corrector', label: '', enabled: true, locked: false, params: fullCorrector({}) as Corrector });
  /** 01 has a dynamic keyframe at 20 and a static one at 60. */
  const GRADE: Grade = { nodes: [withKeyframe(withKeyframe(corrector('n1'), 20, 'dynamic'), 60, 'static')], links: emptyGrade().links };
  /** c1 from frame 10 for 100 frames, showing its media from its first picture: the picture `n` at frame `10 + n`. */
  const SPAN: KeySpan = { first: 10, last: 109, clock: keyClockOf(clip('c1', 10, 100), RATE, media) };
  const RANGE = keyRange(SPAN);

  /** The editor with the commands of the page and the transactions of the Color page, as the page holds them. */
  function Harness({ call, onSeek }: { call: ReturnType<typeof vi.fn>; onSeek: (frame: number, scrubbing: boolean) => void }) {
    const bridge = useMemo(() => ({ call }) as unknown as Pick<EngineBridge, 'call'>, [call]);
    const editing = useGradeEditing({ bridge, revision: 17, session: 1 });
    const seek = useCallback((to: number) => onSeek(to, false), [onSeek]);
    const keys = useKeyframeEditing({ grade: GRADE, target: TARGET, gradeKey: 'clip:c1', current: 'n1', span: SPAN, frame: 30, editing, onSeek: seek, reset: '1/t1' });
    return <div className="studio">
      <KeyframesPanel bridge={bridge} session={1} revision={17} grade={GRADE} target={TARGET} current="n1" onCurrent={() => {}} span={SPAN}
        frame={30} keys={keys} editing={editing} onSeek={onSeek} onFailure={() => {}} hint="There is no clip at the playhead." />
    </div>;
  }
  function wire() {
    const call = vi.fn(async (method: string) => ({ ok: true, result: method === 'transaction.apply' ? { revision: 18, done: [], next_id: 10, names: {}, clamped: [] } : {} }));
    const onSeek = vi.fn();
    render(<Harness call={call} onSeek={onSeek} />);
    return { onSeek, sent: () => call.mock.calls.filter(([method]) => method === 'transaction.apply') };
  }
  const lanes = () => document.querySelector<SVGSVGElement>('[data-test="kf-lanes"]')!;
  /** Where a mark is drawn, to the nearest pixel: a pointer there is within reach of it. */
  const at = (row: number, frame: number) => ({ clientX: Math.round(xOfFrame(RANGE, LANES_WIDTH, frame)), clientY: rowMiddle(row) });
  const chosen = (row: number, frame: number) => document.querySelector(`.color-kf-mark[data-row="${row}"][data-frame="${frame}"]`)!.getAttribute('data-selected');

  it('moves no playhead on a Mac with a mark or the ruler pressed with Control, drags no mark, and opens the menu of the mark', async () => {
    onPlatform('darwin');
    const { onSeek, sent } = wire();
    controlPress(lanes(), at(1, 20));
    expect(screen.getByRole('menu', { name: 'Keyframe menu' })).toBeDefined();
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
    controlPress(lanes(), at(1, 20), { clientX: at(1, 20).clientX + 60, clientY: at(1, 20).clientY });
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
    // The ruler has no menu.
    controlPress(lanes(), { clientX: Math.round(xOfFrame(RANGE, LANES_WIDTH, 50)), clientY: 6 });
    await settle();
    expect(onSeek).not.toHaveBeenCalled();
    expect(sent()).toEqual([]);
    // A press of the left button alone moves the playhead to the mark, the picture 60 being at frame 70 of the timeline.
    fireEvent.pointerDown(lanes(), { button: 0, pointerId: 1, ...at(1, 60) });
    fireEvent.pointerUp(lanes(), { button: 0, pointerId: 1, ...at(1, 60) });
    expect(onSeek.mock.calls).toEqual([[70, false]]);
  });

  it('moves the playhead on Windows to a mark pressed with Ctrl and chooses it, as a press without it does', () => {
    onPlatform('win32');
    const { onSeek } = wire();
    fireEvent.pointerDown(lanes(), { button: 0, buttons: 1, pointerId: 1, ctrlKey: true, ...at(1, 60) });
    fireEvent.pointerUp(lanes(), { button: 0, pointerId: 1, ctrlKey: true, ...at(1, 60) });
    expect(onSeek.mock.calls).toEqual([[70, false]]);
    expect(chosen(1, 60)).toBe('true');
  });
});
