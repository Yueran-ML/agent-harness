// @vitest-environment jsdom
/**
 * A click with Control on a Mac on more of the studio: the keys and the ruler of the Curve Editor (`src/studio/keyframes/CurveEditor`),
 * the switches of the Index of the Fairlight page (`IndexTracks`), the wheels of the Primaries palette (`src/studio/color/Primaries`),
 * the box that chooses strips of the mixer (`Mixer`), and the ruler of the mini-timeline of the Color page (`MiniTimeline`). On a Mac
 * the left button pressed with Control is the right one: the page is told of the press of the left button with Control, of the menu
 * at once, and of the release, and of no click. Such a press chooses, switches, drags and seeks nothing, as a press of the right
 * button does not. On Windows a press with Ctrl does what it did.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { defaultDynamics, defaultEq } from '../src/studio/audio/processorModel';
import { fullCorrector } from '../src/studio/color/corrector';
import { MiniTimeline } from '../src/studio/color/MiniTimeline';
import { Palettes } from '../src/studio/color/Palettes';
import { mergePatch, type Corrector, type GradeNode, type Interp, type Keyframe, type Target, type Timeline, type Track } from '../src/studio/engine';
import { IndexTracks } from '../src/studio/fairlight/IndexTracks';
import { Mixer } from '../src/studio/fairlight/Mixer';
import { CurveEditor, type Curve, type CurveChange, type CurveClipboard } from '../src/studio/keyframes/CurveEditor';
import { clip, timeline } from './timeline-fixture';
import { likeABrowser } from './mounted';

const rect = (left: number, top: number, w: number, h: number) => ({ left, top, width: w, height: h, right: left + w, bottom: top + h, x: left, y: top, toJSON() {} });
const settle = () => act(async () => { for (let i = 0; i < 15; i++) await Promise.resolve(); });
const onPlatform = (platform: string) => vi.stubGlobal('clavilux', { platform });

beforeEach(() => {
  likeABrowser();
  vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
  vi.stubGlobal('cancelAnimationFrame', () => {});
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

type Place = { clientX: number; clientY: number };
/**
 * A press of the left button with Control on a Mac, as Chromium tells the page of it there: the press, the menu at once, and the
 * release, with no click; the pointer is moved to `to` before it is let go.
 */
function controlPress(target: Element, from: Place, to: Place = from, release: Element | Window = target) {
  fireEvent.pointerDown(target, { button: 0, buttons: 1, pointerId: 1, ctrlKey: true, ...from });
  fireEvent.contextMenu(target, { button: 0, ctrlKey: true, ...from });
  if (to !== from) fireEvent.pointerMove(target, { buttons: 1, pointerId: 1, ctrlKey: true, ...to });
  fireEvent.pointerUp(release, { button: 0, pointerId: 1, ctrlKey: true, ...to });
}
/** A press of the left button with Ctrl on Windows, moved to `to` and let go there, with the click that follows it. */
function ctrlClick(target: Element, from: Place, to: Place = from, release: Element | Window = target) {
  fireEvent.pointerDown(target, { button: 0, buttons: 1, pointerId: 1, ctrlKey: true, ...from });
  if (to !== from) fireEvent.pointerMove(target, { buttons: 1, pointerId: 1, ctrlKey: true, ...to });
  fireEvent.pointerUp(release, { button: 0, pointerId: 1, ctrlKey: true, ...to });
  if (release instanceof Element) fireEvent.click(release, { button: 0, detail: 1, ctrlKey: true, ...to });
}

describe('the Curve Editor', () => {
  const key = (frame: number, value: number, interp: Interp = 'linear'): Keyframe => ({ frame, value, interp });
  const X = 'transform.x';
  function mount() {
    const onPreview = vi.fn<(changes: CurveChange[]) => void>();
    const onCommit = vi.fn<(changes: CurveChange[]) => void>();
    const onSeek = vi.fn();
    const clipboard: CurveClipboard = { keys: [] };
    const curve: Curve = { id: X, label: 'Position X', color: '#e5534b', bounds: { low: -16, high: 16 }, param: { keys: [key(0, 0), key(40, 1), key(80, 0)] } };
    render(<CurveEditor curves={[curve]} playhead={20} clipboard={clipboard} onPreview={onPreview} onCommit={onCommit} onCancel={() => {}} onSeek={onSeek} />);
    return { onPreview, onCommit, onSeek };
  }
  const graph = () => document.querySelector<SVGSVGElement>('.curve-editor-graph')!;
  const at = (index: number): Place => {
    const drawn = document.querySelector(`.curve-key[data-curve="${X}"][data-key="${index}"]`)!.getAttribute('transform')!;
    const [, x, y] = /translate\(([-\d.e]+) ([-\d.e]+)\)/.exec(drawn)!;
    return { clientX: Math.round(Number(x)), clientY: Math.round(Number(y)) };
  };
  const chosen = () => [...document.querySelectorAll(`.curve-key[data-curve="${X}"][data-selected="true"]`)].map(each => Number(each.getAttribute('data-key')));

  it('chooses, drags and seeks nothing on a Mac where a key or the ruler is pressed with Control', () => {
    onPlatform('darwin');
    const editor = mount();
    controlPress(graph(), at(1));
    expect(chosen()).toEqual([]);
    const second = at(1);
    controlPress(graph(), second, { clientX: second.clientX + 30, clientY: second.clientY - 20 });
    expect(chosen()).toEqual([]);
    expect(editor.onPreview).not.toHaveBeenCalled();
    expect(editor.onCommit).not.toHaveBeenCalled();
    // The ruler above the plot, pressed with Control, moves no playhead.
    controlPress(graph(), { clientX: second.clientX, clientY: 6 }, { clientX: at(2).clientX, clientY: 6 });
    expect(editor.onSeek).not.toHaveBeenCalled();
  });

  it('adds a key to those chosen on Windows where it is clicked with Ctrl, and moves the playhead from the ruler with Ctrl held', () => {
    onPlatform('win32');
    const editor = mount();
    ctrlClick(graph(), at(1));
    expect(chosen()).toEqual([1]);
    ctrlClick(graph(), at(0));
    expect(chosen()).toEqual([0, 1]);
    fireEvent.pointerDown(graph(), { button: 0, buttons: 1, pointerId: 1, ctrlKey: true, clientX: at(1).clientX, clientY: 6 });
    fireEvent.pointerUp(graph(), { button: 0, pointerId: 1, ctrlKey: true, clientX: at(1).clientX, clientY: 6 });
    expect(editor.onSeek.mock.calls).toEqual([[40, true], [40, false]]);
  });
});

describe('the switches of the Index of the Fairlight page', () => {
  const sound = (id: string, name: string): Track => ({ id, name, kind: 'audio', enabled: true, locked: false, clips: [clip(`clip-${id}`)], transitions: [] }) as Track;
  function mount() {
    const onEdit = vi.fn();
    render(<IndexTracks timeline={{ ...timeline(), tracks: [sound('a1', 'Voice'), sound('a2', 'Music')] }} hidden={[]} onHidden={() => {}} onSelect={() => {}} onEdit={onEdit} />);
    return { onEdit, mute: () => screen.getByRole('button', { name: 'Mute Voice' }), muteMusic: () => screen.getByRole('button', { name: 'Mute Music' }) };
  }

  it('switch nothing on a Mac where they are pressed with Control, and sweep nothing over the others', () => {
    onPlatform('darwin');
    const index = mount();
    const place = { clientX: 10, clientY: 10 };
    fireEvent.pointerDown(index.mute(), { button: 0, buttons: 1, pointerId: 1, ctrlKey: true, ...place });
    fireEvent.contextMenu(index.mute(), { button: 0, ctrlKey: true, ...place });
    fireEvent.pointerEnter(index.muteMusic(), { buttons: 1 });
    fireEvent.pointerUp(window, { button: 0, pointerId: 1, ctrlKey: true, ...place });
    expect(index.onEdit).not.toHaveBeenCalled();
  });

  it('switch on Windows where they are pressed with Ctrl, as without it', () => {
    onPlatform('win32');
    const index = mount();
    ctrlClick(index.mute(), { clientX: 10, clientY: 10 });
    expect(index.onEdit).toHaveBeenCalledTimes(1);
    expect(index.onEdit.mock.calls[0][0]).toEqual([expect.objectContaining({ track: 'a1', patch: { mute: true } })]);
  });
});

describe('the wheels of the Primaries palette', () => {
  const TARGET: Target = { level: 'clip', timeline: 't1', clip: 'c1' };
  beforeEach(() => {
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.classList.contains('color-ring')) return rect(0, 0, 100, 100);
      return rect(0, 0, 600, 300);
    });
  });
  function mount() {
    let node: GradeNode = { id: 'n1', kind: 'corrector', label: '', enabled: true, params: mergePatch(fullCorrector({}), {}) as Corrector };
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
    return { sent: () => bridge.call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, each]) => each as { ops: { params: unknown }[] }) };
  }
  const ring = () => document.querySelector('[data-wheel="lift"] [data-test="ring"]')!;

  it('turn neither the colour nor the master on a Mac where a ring is pressed with Control and dragged', async () => {
    onPlatform('darwin');
    const palette = mount();
    controlPress(ring(), { clientX: 50, clientY: 50 }, { clientX: 100, clientY: 50 });
    await settle();
    expect(palette.sent()).toEqual([]);
  });

  it('turn the master on Windows where a ring is dragged with Ctrl', async () => {
    onPlatform('win32');
    const palette = mount();
    ctrlClick(ring(), { clientX: 50, clientY: 50 }, { clientX: 100, clientY: 50 });
    await settle();
    expect(palette.sent().at(-1)!.ops[0].params).toEqual({ primaries: { lift: { y: 0.1, r: 0.1, g: 0.1, b: 0.1 } } });
  });
});

describe('the box that chooses strips of the mixer', () => {
  function mount() {
    const t = timeline([]);
    t.tracks = ['Voice', 'Music'].map((name, i) => ({
      id: `a${i + 1}`, name, kind: 'audio' as const, enabled: true, locked: false, clips: [], transitions: [], strip: { eq: defaultEq(), dynamics: defaultDynamics() } as never,
    }));
    const call = vi.fn(async (method: string, params: any) => ({ ok: true as const, result: method === 'audio.eq_response'
      ? { revision: 4, sample_rate: 48000, frequencies: params.frequencies, gain_db: params.frequencies.map(() => 0) }
      : method === 'audio.dynamics_curve' ? { revision: 4, inputs_db: params.inputs_db, outputs_db: params.inputs_db } : { revision: 5, done: [] } }));
    const onSelect = vi.fn();
    render(<Mixer bridge={{ call } as Pick<EngineBridge, 'call'>} timeline={t} revision={4} session={1} frame={0} selected={['track:a1']} onSelect={onSelect} meters={null} />);
    return { onSelect, regions: () => document.querySelector('.mixer-regions')! };
  }
  const box = () => document.querySelector('.mixer-selection-box');

  it('draws no box and chooses nothing on a Mac where the mixer is pressed with Control and dragged', () => {
    onPlatform('darwin');
    const mixer = mount();
    controlPress(mixer.regions(), { clientX: 100, clientY: 100 }, { clientX: 300, clientY: 200 });
    expect(mixer.onSelect).not.toHaveBeenCalled();
    expect(box()).toBeNull();
  });

  it('draws a box on Windows where it is dragged with Ctrl, and keeps the strips that were chosen', () => {
    onPlatform('win32');
    const mixer = mount();
    fireEvent.pointerDown(mixer.regions(), { button: 0, buttons: 1, pointerId: 1, ctrlKey: true, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(mixer.regions(), { buttons: 1, pointerId: 1, ctrlKey: true, clientX: 300, clientY: 200 });
    expect(box()).not.toBeNull();
    expect(mixer.onSelect).toHaveBeenLastCalledWith(['track:a1']);
    fireEvent.pointerUp(mixer.regions(), { button: 0, pointerId: 1, ctrlKey: true, clientX: 300, clientY: 200 });
    expect(box()).toBeNull();
  });
});

describe('the ruler of the mini-timeline of the Color page', () => {
  function mount() {
    const onSeek = vi.fn();
    render(<MiniTimeline timeline={timeline(Array.from({ length: 4 }, (_, at) => clip(`c${at}`, at * 100)))} numbers={new Map()} frame={0} current={null}
      skipped={new Set()} onClip={() => {}} onSeek={onSeek} onEnable={() => {}} onSkip={() => {}} />);
    return { onSeek, ruler: () => document.querySelector('[data-test="mini-ruler"]')! };
  }

  it('moves no playhead on a Mac where it is pressed with Control and dragged', () => {
    onPlatform('darwin');
    const mini = mount();
    controlPress(mini.ruler(), { clientX: 40, clientY: 5 }, { clientX: 80, clientY: 5 });
    expect(mini.onSeek).not.toHaveBeenCalled();
  });

  it('moves the playhead on Windows where it is pressed with Ctrl', () => {
    onPlatform('win32');
    const mini = mount();
    ctrlClick(mini.ruler(), { clientX: 40, clientY: 5 });
    expect(mini.onSeek).toHaveBeenCalled();
    expect(mini.onSeek.mock.calls.at(-1)![1]).toBe(false);
  });
});
