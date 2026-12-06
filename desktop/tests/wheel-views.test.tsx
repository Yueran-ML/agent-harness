// @vitest-environment jsdom
/**
 * The views that the wheel zooms, scrolls or sizes by steps, as a Mac tells the wheel and as Windows does (`src/studio/wheel.ts`):
 * the node editors of the Color and Fusion pages, the mini-timeline and the scopes of the Color page, the Curve Editor, the
 * graph of Scene Detect, the heights of the tracks of a timeline, and the waveforms of the Fairlight timeline. On macOS thirty
 * events of 4 pixels, one swipe of a trackpad, take a view as far as three notches of a mouse do on Windows; on Windows each
 * event is a step, as it was.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { en } from '../src/messages/en';
import { MiniTimeline } from '../src/studio/color/MiniTimeline';
import { NodeEditor, NodeViews } from '../src/studio/color/NodeEditor';
import { newCorrector } from '../src/studio/color/nodeEdits';
import { ScopePane } from '../src/studio/color/Scopes';
import { loadScopes } from '../src/studio/color/scopeSettings';
import { useGradeEditing } from '../src/studio/color/useGradeEditing';
import type { Composition, Grade, GradeNode, Target, Timeline as TimelineModel } from '../src/studio/engine';
import { FairlightTimeline } from '../src/studio/fairlight/FairlightTimeline';
import { Toolbar } from '../src/studio/fairlight/Toolbar';
import { useFairlightView } from '../src/studio/fairlight/viewState';
import { newNode } from '../src/studio/fusion/edits';
import { FusionNodeEditor, NO_SELECTION } from '../src/studio/fusion/FusionNodeEditor';
import { CurveEditor } from '../src/studio/keyframes/CurveEditor';
import { SceneGraph } from '../src/studio/scenes/SceneGraph';
import { sceneWordsOf } from '../src/studio/scenes/words';
import { Timeline } from '../src/studio/timeline/Timeline';
import { likeABrowser } from './mounted';
import { clip, media, timeline } from './timeline-fixture';

beforeEach(() => {
  likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
  vi.stubGlobal('cancelAnimationFrame', () => {});
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const on = (platform: string) => vi.stubGlobal('columbina', { platform });
/** Turns of the wheel over an element, one event each, with the keys and the place given for each. */
const turn = (element: Element, count: number, init: WheelEventInit) => { for (let at = 0; at < count; at++) fireEvent.wheel(element, init); };
/** What a view shows after a swipe on macOS, and after three notches on Windows, each over a view mounted afresh. */
function bothWays<T>(mount: () => { over: () => Element; seen: () => T }, mac: WheelEventInit, windows: WheelEventInit) {
  on('darwin');
  const first = mount();
  turn(first.over(), 30, mac);
  const swiped = first.seen();
  cleanup(); on('win32');
  const second = mount();
  turn(second.over(), 3, windows);
  return { swiped, notched: second.seen() };
}
const engine = () => ({ call: vi.fn<EngineBridge['call']>().mockResolvedValue({ ok: true, result: {} }), onEvent: () => () => {} });

const corrector = (id: string): GradeNode => ({ id, kind: 'corrector', label: '', enabled: true, params: newCorrector() });
const GRADE: Grade = { nodes: [corrector('n1'), corrector('n2')], links: [
  { from: 'source', to: 'n1', kind: 'rgb', input: 0 }, { from: 'n1', to: 'n2', kind: 'rgb', input: 0 }, { from: 'n2', to: 'output', kind: 'rgb', input: 0 },
] };
const C1: Target = { level: 'clip', timeline: 't1', clip: 'c1' };
function ColorNodes({ views }: { views: NodeViews }) {
  const [bridge] = useState(engine);
  const editing = useGradeEditing({ bridge, revision: 1, session: 1, grade: GRADE, target: C1 });
  const [current, setCurrent] = useState<string | null>('n1');
  return <NodeEditor grade={GRADE} level="clip" levels={['clip']} onLevel={() => {}} current={current} onCurrent={setCurrent} hint="" target={C1}
    gradeKey="clip:c1" views={views} focused editing={editing} />;
}
const canvas = () => document.querySelector('[data-test="node-canvas"]')!;

describe('the wheel over the node editor of the Color page', () => {
  const mount = () => { const views = new NodeViews(); render(<ColorNodes views={views} />); return { over: canvas, seen: () => views.zoom }; };

  it('zooms it on macOS by a step for each detent that a swipe adds up to, as three notches zoom it on Windows', () => {
    const { swiped, notched } = bothWays(mount, { deltaY: -4 }, { deltaY: -100 });
    expect(swiped).toBeCloseTo(1.331);
    expect(notched).toBe(swiped);
  });

  it('takes every event for a step on Windows, however small, as it did', () => {
    on('win32');
    const view = mount();
    turn(view.over(), 3, { deltaY: -4 });
    expect(view.seen()).toBeCloseTo(1.331);
  });

  it('zooms it on macOS as far as a pinch of a trackpad spreads, by no steps', () => {
    on('darwin');
    const view = mount();
    // Seven events of a pinch that add up to -100 times the log of 2: the fingers spread to twice as far apart.
    turn(view.over(), 7, { deltaY: -9.9, ctrlKey: true });
    expect(view.seen()).toBeCloseTo(2, 2);
    // A pinch back as far halves it again.
    turn(view.over(), 7, { deltaY: 9.9, ctrlKey: true });
    expect(view.seen()).toBeCloseTo(1, 2);
  });

  it('takes Ctrl with the wheel for the wheel on Windows, and zooms it by steps', () => {
    on('win32');
    const view = mount();
    turn(view.over(), 7, { deltaY: -9.9, ctrlKey: true });
    expect(view.seen()).toBeCloseTo(1.1 ** 7);
  });
});

const COMPOSITION: Composition = { nodes: [newNode('media_in', null, 'MediaIn1'), newNode('media_out', null, 'MediaOut1')],
  links: [{ from: 'MediaIn1', to: 'MediaOut1', input: 'input' }] };
function FusionNodes() {
  const [bridge] = useState(engine);
  const editing = useGradeEditing({ bridge, revision: 1, session: 1 });
  const [selection, setSelection] = useState(NO_SELECTION);
  return <FusionNodeEditor bridge={bridge} session={1} revision={1} clip={clip('c1', 0, 100)} composition={COMPOSITION} at={{ timeline: 't1', clip: 'c1' }}
    selection={selection} onSelection={setSelection} focused editing={editing} />;
}

describe('the wheel over the node editor of the Fusion page', () => {
  /** How much wider the graph is drawn than at first. */
  const mount = () => {
    render(<FusionNodes />);
    const width = () => Number(document.querySelector('[data-test="fusion-graph"]')!.getAttribute('width'));
    const first = width();
    return { over: canvas, seen: () => width() / first };
  };

  it('zooms it on macOS by a step for each detent that a swipe adds up to, as three notches zoom it on Windows', () => {
    const { swiped, notched } = bothWays(mount, { deltaY: -4 }, { deltaY: -100 });
    expect(swiped).toBeCloseTo(1.331);
    expect(notched).toBe(swiped);
  });
});

describe('the wheel over the mini-timeline of the Color page', () => {
  const mount = () => {
    render(<MiniTimeline timeline={timeline(Array.from({ length: 20 }, (_, at) => clip(`c${at}`, at * 100)))} numbers={new Map()} frame={0} current={null}
      skipped={new Set()} onClip={() => {}} onSeek={() => {}} onEnable={() => {}} onSkip={() => {}} />);
    return { over: () => document.querySelector('.color-mini-lanes')!, seen: () => Number(document.querySelector<HTMLElement>('[data-test="mini-timeline"]')!.dataset.zoom) };
  };

  it('zooms it in on macOS by a step for each detent that a swipe adds up to, as three notches zoom it on Windows', () => {
    const { swiped, notched } = bothWays(mount, { deltaY: 4 }, { deltaY: 100 });
    expect(swiped).toBeCloseTo(1.25 ** 3);
    expect(notched).toBe(swiped);
  });
});

describe('the wheel with Alt over a scope', () => {
  const mount = () => {
    const settings = loadScopes();
    const context = { bridge: engine(), session: null, view: 'timeline' as const, loaded: false, native: false };
    render(<ScopePane context={context} active={false} pane={settings.docked} options={settings.options} onPane={() => {}} index={0} />);
    return { over: () => document.querySelector('.scope-pane-body')!, seen: () => document.querySelector<HTMLElement>('.scope-lens')!.style.transform };
  };

  it('zooms it on macOS by a step for each detent that a swipe adds up to, as three notches zoom it on Windows', () => {
    const { swiped, notched } = bothWays(mount, { deltaY: -4, altKey: true }, { deltaY: -100, altKey: true });
    expect(swiped).toBe(`translate(0px, 0px) scale(${1.15 * 1.15 * 1.15})`);
    expect(notched).toBe(swiped);
  });
});

describe('the wheel over the Curve Editor', () => {
  /** Where the middle key of a curve is drawn across. */
  const mount = () => {
    render(<CurveEditor curves={[{ id: 'transform.x', label: 'Position X', color: '#e5534b', bounds: { low: -16, high: 16 },
      param: { keys: [{ frame: 0, value: 0, interp: 'linear' }, { frame: 40, value: 1, interp: 'linear' }, { frame: 80, value: 0, interp: 'linear' }] } }]}
      playhead={20} clipboard={{ keys: [] }} onPreview={() => {}} onCommit={() => {}} onCancel={() => {}} onSeek={() => {}} />);
    return {
      over: () => document.querySelector('.curve-editor-graph')!,
      seen: () => document.querySelector('.curve-key[data-curve="transform.x"][data-key="1"]')!.getAttribute('transform'),
    };
  };

  it('zooms its frames on macOS by a step for each detent that a swipe adds up to, as three notches zoom them on Windows', () => {
    on('win32');
    const before = mount().seen();
    cleanup();
    const { swiped, notched } = bothWays(mount, { deltaY: -4, clientX: 30 }, { deltaY: -100, clientX: 30 });
    expect(swiped).not.toBe(before);
    expect(notched).toBe(swiped);
  });

  it('moves its frames with Shift on macOS by a tenth for each detent, told sideways, as three notches move them on Windows', () => {
    on('win32');
    const before = mount().seen();
    cleanup();
    const { swiped, notched } = bothWays(mount, { deltaX: 4, deltaY: 0, shiftKey: true }, { deltaY: 100, shiftKey: true });
    expect(swiped).not.toBe(before);
    expect(notched).toBe(swiped);
  });
});

function Scenes() {
  const [start, setStart] = useState(100);
  return <SceneGraph found={{ values: new Float32Array(1000), held: [] }} count={1000} cuts={[]} cutSet={new Set()} threshold={0.5} frame={0}
    start={start} span={100} marks={{ in: null, out: null }} words={sceneWordsOf(en)} onSeek={() => {}} onThreshold={() => {}} onScroll={setStart} />;
}

describe('the wheel over the graph of Scene Detect', () => {
  const mount = () => {
    render(<Scenes />);
    return { over: () => document.querySelector('[data-test="scene-graph"]')!, seen: () => document.querySelector<HTMLElement>('[data-test="scene-graph"]')!.dataset.start };
  };

  it('moves its window on macOS by a tenth for each detent that a swipe adds up to, as three notches move it on Windows', () => {
    const { swiped, notched } = bothWays(mount, { deltaY: 4 }, { deltaY: 100 });
    expect(swiped).toBe('130');
    expect(notched).toBe(swiped);
  });

  it('moves its window on macOS by three tenths for one event of three detents', () => {
    on('darwin');
    const view = mount();
    // 120 pixels are three detents of 40, each a tenth of the hundred frames shown.
    turn(view.over(), 1, { deltaY: 120 });
    expect(view.seen()).toBe('130');
  });
});

describe('Shift and the wheel over a timeline', () => {
  const mount = () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(956);
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(400);
    const t = timeline();
    t.tracks.push({ id: 'a1', name: 'A1', kind: 'audio', enabled: true, locked: false, clips: [], transitions: [] });
    const bridge = engine();
    render(<Timeline timeline={t} media={[media]} bridge={bridge} session={1} revision={0} frame={0} playing={false} onSeek={() => {}} />);
    return {
      over: () => document.querySelector('[data-track="a1"] .timeline-lane')!,
      seen: () => document.querySelector<HTMLElement>('[data-track="a1"]')!.style.height,
    };
  };

  it('makes the tracks higher on macOS by 8 pixels for each detent that a swipe adds up to, as three notches do on Windows', () => {
    const { swiped, notched } = bothWays(mount, { deltaY: -4, shiftKey: true }, { deltaY: -100, shiftKey: true });
    expect(swiped).toBe('96px');
    expect(notched).toBe(swiped);
  });

  it('takes a turn with Shift held, which macOS tells sideways, by its detents too', () => {
    on('darwin');
    const view = mount();
    // Ten events of 4 pixels are one detent, and make the tracks one step lower.
    turn(view.over(), 10, { deltaX: 4, deltaY: 0, shiftKey: true });
    expect(view.seen()).toBe('64px');
  });

  it('makes the tracks higher on macOS by three steps for one event of three detents', () => {
    on('darwin');
    const view = mount();
    turn(view.over(), 1, { deltaY: -120, shiftKey: true });
    expect(view.seen()).toBe('96px');
  });

  it('adds up the turns over the tracks of the picture and over those of the sound apart on macOS', () => {
    on('darwin');
    const view = mount();
    const picture = () => document.querySelector<HTMLElement>('[data-track="v1"]')!.style.height;
    const pictureLane = document.querySelector('[data-track="v1"] .timeline-lane')!;
    const [pictureBefore, soundBefore] = [picture(), view.seen()];
    // Half a detent over the picture and half over the sound are no detent of either part.
    turn(pictureLane, 5, { deltaY: -4, shiftKey: true });
    turn(view.over(), 5, { deltaY: -4, shiftKey: true });
    expect([picture(), view.seen()]).toEqual([pictureBefore, soundBefore]);
    // The other half over the sound makes a detent of it, and leaves the picture as it was.
    turn(view.over(), 5, { deltaY: -4, shiftKey: true });
    expect([picture(), view.seen()]).toEqual([pictureBefore, '80px']);
  });
});

const song = (): TimelineModel => ({ ...timeline(), tracks: Array.from({ length: 4 }, (_, i) => ({
  id: `a${i}`, kind: 'audio' as const, name: `Audio ${i}`, enabled: true, locked: false, clips: [clip(`c${i}`, 0, 3000)], transitions: [],
})) });
function Fairlight() {
  const [bridge] = useState(engine);
  const [view, update, reset] = useFairlightView(bridge, 1, 't1');
  const selected = song();
  return <><Toolbar view={view} update={update} reset={reset} timelines={[selected]} selected="t1" onSelect={() => {}} />
    <FairlightTimeline view={view} update={update} bridge={bridge} session={1} timeline={selected} media={[media]} revision={0} frame={0}
      playing={false} onSeek={() => {}} /></>;
}

describe('the wheel with ⌥⌘ or Ctrl+Alt over the Fairlight timeline', () => {
  const mount = () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(956);
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(400);
    render(<Fairlight />);
    return { over: () => document.querySelector('.fairlight-timeline')!, seen: () => (screen.getByRole('slider', { name: 'Waveform height' }) as HTMLInputElement).value };
  };

  it('makes the waveforms taller on macOS by a step for each detent that a swipe adds up to, as three notches do on Windows', () => {
    const { swiped, notched } = bothWays(mount, { deltaY: -4, metaKey: true, altKey: true }, { deltaY: -100, ctrlKey: true, altKey: true });
    expect(swiped).toBe(String(1.25 ** 3));
    expect(notched).toBe(swiped);
  });

  it('makes them a step taller on macOS for one detent of a wheel, and a step shorter for the next one back', () => {
    on('darwin');
    const view = mount();
    turn(view.over(), 1, { deltaY: -40, metaKey: true, altKey: true });
    expect(view.seen()).toBe('1.25');
    act(() => { turn(view.over(), 1, { deltaY: 40, ctrlKey: true, altKey: true }); });
    expect(view.seen()).toBe('1');
  });
});
