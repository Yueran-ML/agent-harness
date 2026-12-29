// @vitest-environment jsdom
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TrackerPalette } from '../src/studio/color/TrackerPalette';
import { INTELLITRACK_SAID, intelliTrackReady, modelEnded } from '../src/studio/color/intelliTrack';
import { GRAPH_COLUMNS, graph, samples, selected, trackedRange, trackerKey, tracked, withCrosshair, withoutCrosshair } from '../src/studio/color/tracker';
import { fullCorrector } from '../src/studio/color/corrector';
import type { EditedNode } from '../src/studio/color/useNodeEdit';
import type { EngineEvent, PowerWindow, TrackData } from '../src/studio/engine';
import { en } from '../src/messages/en';
import { useTracking } from '../src/studio/color/useTracking';
import { likeABrowser } from './mounted';

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });
const byTest = (id: string) => document.querySelector<HTMLElement>(`[data-test="${id}"]`);
const said = en.label.studio.colorPage.trackerPalette;
const hints = en.hint.studio.colorPage.tracker;

function data(): TrackData {
  return {
    anchor: [127.5, 95.5], frame_size: [256, 192], components: { pan: true, tilt: true, zoom: true, rotate: true, perspective: false },
    curves: { pan: { 10: 0, 11: 2, 12: 4 }, tilt: { 10: 0, 11: -1, 12: -2 }, zoom: { 10: 1, 11: 1, 12: 1 }, rotate: { 10: 0, 11: 0.01, 12: 0.02 },
      aspect: { 10: 1, 11: 1, 12: 1 }, shear: { 10: 0, 11: 0, 12: 0 }, yaw: { 10: 0, 11: 0, 12: 0 }, pitch: { 10: 0, 11: 0, 12: 0 } },
    confidence: { 10: 1, 11: 0.9, 12: 0.9 }, points: [], keys: {},
  };
}

function windowOf(id: string, tracking?: PowerWindow['tracking']): PowerWindow {
  return { id, label: '', enabled: true, invert: false, combine: 'add', opacity: 100,
    transform: { size: 50, aspect: 50, pan: 50, tilt: 50, rotate: 0 }, shape: { kind: 'circular', softness: 1 }, ...(tracking ? { tracking } : {}) };
}

/** The page's tracking with the palette in it, which `open(false)` closes as opening another palette does. */
function Host({ edited, bridge, chosen, onSeek, shown }: { edited: EditedNode; bridge: never; chosen: string | null; onSeek: (frame: number) => void; shown: boolean }) {
  const run = useTracking({ edited, bridge, window: chosen, onSeek });
  return shown ? <TrackerPalette edited={edited} window={chosen} run={run} /> : <p data-test="other-palette" />;
}

function mount(windows: PowerWindow[], chosen: string | null = 'w1') {
  const listeners: ((event: EngineEvent) => void)[] = [];
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>) => {
    if (method === 'track.start') return { ok: true, result: { job: 'track-1', first: 0, last: 99, frame_size: [256, 192], direction: 'forward' } };
    if (method === 'track.edit') return { ok: true, result: { revision: 11 } };
    return { ok: true, result: {} };
  });
  const bridge = { call, onEvent: (listener: (event: EngineEvent) => void) => { listeners.push(listener); return () => { listeners.splice(listeners.indexOf(listener), 1); }; } };
  const onSeek = vi.fn();
  const edited: EditedNode = { bridge: { call } as never, session: 1, revision: 10, target: { level: 'clip', timeline: 't1', clip: 'c1' },
    clip: 'c1', clock: 'source', timelineFrame: 40, playing: false,
    node: { id: 'n1', kind: 'corrector', label: '', enabled: true, params: fullCorrector({ windows }) }, frame: 11, onFailure: vi.fn() };
  const view = render(<Host edited={edited} bridge={bridge as never} chosen={chosen} onSeek={onSeek} shown />);
  const open = (shown: boolean) => view.rerender(<Host edited={edited} bridge={bridge as never} chosen={chosen} onSeek={onSeek} shown={shown} />);
  const tell = (method: string, params: unknown, session = 1) => act(() => { for (const each of [...listeners]) each({ kind: 'notification', session, method, params }); });
  const sent = (method: string) => call.mock.calls.filter(([m]) => m === method).map(([, p]) => p as Record<string, any>);
  return { call, onSeek, tell, sent, open };
}

describe('the Tracker palette\'s model (pp. 3231–3238)', () => {
  it('maps the keys of the Color › Tracker menu', () => {
    const key = (k: string, mods: Partial<{ ctrl: boolean; alt: boolean; shift: boolean }> = {}) =>
      trackerKey({ key: k, ctrl: false, alt: false, shift: false, meta: false, repeat: false, composing: false, ...mods });
    expect(key('t', { ctrl: true })).toBe('forward');
    expect(key('t', { alt: true })).toBe('reverse');
    expect(key('t', { ctrl: true, alt: true })).toBe('stop');
    expect(key('ArrowRight', { alt: true })).toBe('one_forward');
    expect(key('ArrowLeft', { alt: true })).toBe('one_reverse');
    expect(key('t')).toBeNull();
    expect(key('ArrowRight')).toBeNull();
    expect(key('t', { ctrl: true, shift: true })).toBeNull();
  });

  it('takes ⌘ for Ctrl on a Mac, which holds it in its place: ⌘T tracks forward and ⌥⌘T stops', () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    const key = (k: string, mods: Partial<{ meta: boolean; alt: boolean; shift: boolean }> = {}) =>
      trackerKey({ key: k, ctrl: false, alt: false, shift: false, meta: false, repeat: false, composing: false, ...mods });
    expect(key('t', { meta: true })).toBe('forward');
    expect(key('t', { meta: true, alt: true })).toBe('stop');
    expect(key('ArrowRight', { meta: true, alt: true })).toBeNull();
    expect(key('t', { meta: true, shift: true })).toBeNull();
  });

  it('takes no key with the Windows key held on Windows, with Ctrl, with Alt or alone', () => {
    vi.stubGlobal('clavilux', { platform: 'win32' });
    const key = (k: string, mods: Partial<{ ctrl: boolean; meta: boolean; alt: boolean }> = {}) =>
      trackerKey({ key: k, ctrl: false, alt: false, shift: false, meta: false, repeat: false, composing: false, ...mods });
    expect(key('t', { meta: true })).toBeNull();
    expect(key('t', { meta: true, ctrl: true })).toBeNull();
    expect(key('t', { meta: true, alt: true })).toBeNull();
    expect(key('ArrowRight', { meta: true, alt: true })).toBeNull();
    expect(key('t', { ctrl: true })).toBe('forward');
  });

  it('draws each curve about no motion, scaled by its own largest change, and leaves still ones out', () => {
    const drawn = graph(data(), 20);
    expect(drawn.from).toBe(10);
    expect(drawn.to).toBe(20);
    expect(drawn.lines.map(line => line.component)).toEqual(['pan', 'tilt', 'rotate']);
    expect(drawn.lines[0].points).toEqual([[10, -0], [11, -0.5], [12, -1]]);
    expect(drawn.lines[1].points[2]).toEqual([12, 1]);
    expect(tracked({ data: data() })).toBe(true);
    expect(tracked(undefined)).toBe(false);
  });

  it('selects the curves that a box crosses, over whole frames', () => {
    const lines = graph(data(), 12).lines;
    expect(selected(lines, { from: 10.6, to: 12.4, top: -1.1, bottom: -0.4 })).toEqual({ from: 11, to: 12, components: ['pan', 'rotate'] });
    expect(selected(lines, { from: 11.2, to: 11.8, top: -2, bottom: 2 })).toBeNull();
  });

  it('measures and draws a track of 200 000 frames without spreading them into a call', () => {
    const pan: Record<string, number> = {};
    const tilt: Record<string, number> = {};
    for (let f = 0; f < 200_000; f++) { pan[f] = Math.sin(f / 500) * 40; tilt[f] = f % 7; }
    const long: TrackData = { ...data(), curves: { pan, tilt }, confidence: {} };
    expect(trackedRange(long)).toEqual([0, 199_999]);
    const drawn = graph(long, 5);
    expect([drawn.from, drawn.to]).toEqual([0, 199_999]);
    expect(drawn.lines.map(line => line.component)).toEqual(['pan', 'tilt']);
    // Drawn by its least and most in each column of the graph: what a line of pixels shows.
    for (const line of drawn.lines) expect(line.points.length).toBeLessThanOrEqual(4 * GRAPH_COLUMNS + 2);
    const ys = drawn.lines[0].points.map(([, y]) => y);
    expect(Math.min(...ys)).toBeCloseTo(-1, 3);
    expect(Math.max(...ys)).toBeCloseTo(1, 3);
    expect(drawn.lines[0].points[0][0]).toBe(0);
    expect(drawn.lines[0].points.at(-1)![0]).toBe(199_999);
  });

  it('orders the samples of negative frames', () => {
    expect(samples({ ...data(), curves: { pan: { 3: 0, '-2': 1, '-10': 2, 0: 4 } } }, 'pan')).toEqual([[-10, 2], [-2, 1], [0, 4], [3, 0]]);
  });

  it('keeps every sample of a short track', () => {
    expect(graph(data(), 12).lines[0].points).toEqual([[10, -0], [11, -0.5], [12, -1]]);
  });

  it('adds a crosshair at the centre of the frame and deletes the selected one', () => {
    expect(withCrosshair([])).toEqual([[0.5, 0.5]]);
    expect(withoutCrosshair([[0.1, 0.1], [0.5, 0.5], [0.9, 0.9]], 1)).toEqual([[0.1, 0.1], [0.9, 0.9]]);
  });
});

describe('the Tracker palette', () => {
  it('asks for a window when none is selected', () => {
    mount([windowOf('w1')], null);
    expect(byTest('tracker-no-window')?.textContent).toBe(hints.noWindow);
  });

  it('draws the tracker graph with the playhead', () => {
    mount([windowOf('w1', { mode: 'clip', data: data() })]);
    const curves = [...document.querySelectorAll('[data-test="tracker-graph"] polyline')].map(line => line.getAttribute('data-curve'));
    expect(curves).toEqual(['pan', 'tilt', 'rotate']);
    expect(byTest('tracker-playhead')).not.toBeNull();
  });

  it('tracks forward from the playhead with the boxes set before, shows each frame reached and how it ended', async () => {
    const { sent, tell, onSeek } = mount([windowOf('w1')]);
    fireEvent.click(byTest('tracker-box-perspective')!);
    fireEvent.click(byTest('tracker-forward')!);
    await settle();
    expect(sent('track.start')).toEqual([{ grade: { level: 'clip', timeline: 't1', clip: 'c1' }, node: 'n1', window: 'w1', revision: 10, frame: 11,
      direction: 'forward', tracker: 'cloud', components: { pan: true, tilt: true, zoom: true, rotate: true, perspective: true } }]);
    expect((byTest('tracker-forward') as HTMLButtonElement).disabled).toBe(true);
    expect((byTest('tracker-stop') as HTMLButtonElement).disabled).toBe(false);
    await tell('track.progress', { job: 'track-1', frame: 20, timeline_frame: 49, done: 9, total: 88, lost: 0, revision: 12 });
    expect(onSeek).toHaveBeenCalledWith(49);
    expect(byTest('tracker-status')?.textContent).toBe(hints.tracking(20, 9, 88));
    // Another job's news is not this one's.
    await tell('track.state', { job: 'track-9', phase: 'done', reason: null, frames: 1, lost: 0, frame: 1, revision: 1, tracked: null });
    expect((byTest('tracker-stop') as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(byTest('tracker-stop')!);
    await settle();
    expect(sent('track.stop')).toEqual([{ job: 'track-1' }]);
    await tell('track.state', { job: 'track-1', phase: 'stopped', reason: 'stop', frames: 9, lost: 0, frame: 20, revision: 12, tracked: [11, 20] });
    expect(byTest('tracker-status')?.textContent).toBe(hints.stopped);
    expect((byTest('tracker-forward') as HTMLButtonElement).disabled).toBe(false);
  });

  it('takes the keys of the Color › Tracker menu', async () => {
    const { sent, tell } = mount([windowOf('w1')]);
    fireEvent.keyDown(document.body, { key: 't', code: 'KeyT', altKey: true });
    await settle();
    expect(sent('track.start').map(p => p.direction)).toEqual(['reverse']);
    fireEvent.keyDown(document.body, { key: 't', code: 'KeyT', ctrlKey: true, altKey: true });
    await settle();
    expect(sent('track.stop')).toEqual([{ job: 'track-1' }]);
    await tell('track.state', { job: 'track-1', phase: 'done', reason: null, frames: 11, lost: 0, frame: 0, revision: 12, tracked: [0, 11] });
    expect(byTest('tracker-status')?.textContent).toBe(hints.done(11));
    fireEvent.keyDown(document.body, { key: 'ArrowRight', altKey: true });
    await settle();
    expect(sent('track.start').map(p => p.direction)).toEqual(['reverse', 'one_forward']);
  });

  it('says why a track was refused', async () => {
    const { call } = mount([windowOf('w1')]);
    call.mockImplementationOnce(async () => ({ ok: false, error: { code: -32001, message: 'no', data: { reason: 'untrackable' } } }) as never);
    fireEvent.click(byTest('tracker-forward')!);
    await settle();
    expect(byTest('tracker-status')?.textContent).toBe(hints.failed.untrackable);
  });

  it('sets Clip or Frame, clears what a box selects, keys Frame mode and resets, each one edit', async () => {
    const { sent } = mount([windowOf('w1', { mode: 'frame', data: data() })]);
    fireEvent.click(byTest('tracker-mode-clip')!);
    await settle();
    expect(sent('track.edit')[0]).toEqual({ grade: { level: 'clip', timeline: 't1', clip: 'c1' }, node: 'n1', window: 'w1', revision: 10, edit: { kind: 'mode', mode: 'clip' } });
    // A box from frame 10.5 to the end over the top of the graph: Pan's rise and Rotate's.
    const svg = byTest('tracker-graph')!;
    svg.getBoundingClientRect = () => ({ left: 0, top: 0, width: 100, height: 120, right: 100, bottom: 120, x: 0, y: 0, toJSON() {} }) as DOMRect;
    fireEvent.pointerDown(svg, { pointerId: 1, clientX: 50, clientY: 0 });
    fireEvent.pointerMove(svg, { pointerId: 1, clientX: 100, clientY: 45 });
    fireEvent.pointerUp(svg, { pointerId: 1, clientX: 100, clientY: 45 });
    expect(byTest('tracker-selection')).not.toBeNull();
    const options = byTest('tracker-options') as HTMLSelectElement;
    fireEvent.change(options, { target: { value: 'clear' } });
    await settle();
    expect(sent('track.edit')[1].edit).toEqual({ kind: 'clear', from: 11, to: 12, components: ['pan', 'rotate'] });
    fireEvent.change(options, { target: { value: 'add_key' } });
    fireEvent.change(options, { target: { value: 'reset' } });
    await settle();
    expect(sent('track.edit').slice(2).map(p => p.edit)).toEqual([{ kind: 'add_key', frame: 11 }, { kind: 'reset' }]);
  });

  it('adds and deletes the point tracker\'s crosshairs, and places one by number', async () => {
    const { sent } = mount([windowOf('w1', { crosshairs: [[0.25, 0.25]], data: data() })]);
    fireEvent.change(byTest('tracker-kind')!, { target: { value: 'point' } });
    fireEvent.click(byTest('tracker-add-point')!);
    await settle();
    expect(sent('track.edit')[0].edit).toEqual({ kind: 'crosshairs', points: [[0.25, 0.25], [0.5, 0.5]] });
    fireEvent.change(byTest('tracker-point-x')!, { target: { value: '30' } });
    fireEvent.blur(byTest('tracker-point-x')!);
    fireEvent.click(byTest('tracker-delete-point')!);
    await settle();
    expect(sent('track.edit').slice(1).map(p => p.edit)).toEqual([
      { kind: 'crosshairs', points: [[0.3, 0.25]] },
      { kind: 'crosshairs', points: [] },
    ]);
  });

  it('keeps the track and its keys while another palette is open, and shows how it ended when opened again', async () => {
    const { sent, tell, open, onSeek } = mount([windowOf('w1')]);
    fireEvent.click(byTest('tracker-forward')!);
    await settle();
    open(false);
    expect(byTest('tracker-palette')).toBeNull();
    // The engine's news still takes the viewer to the frame reached, and Stop still stops it.
    await tell('track.progress', { job: 'track-1', frame: 30, timeline_frame: 59, done: 19, total: 88, lost: 0, revision: 12 });
    expect(onSeek).toHaveBeenCalledWith(59);
    fireEvent.keyDown(document.body, { key: 't', code: 'KeyT', ctrlKey: true, altKey: true });
    await settle();
    expect(sent('track.stop')).toEqual([{ job: 'track-1' }]);
    open(true);
    expect((byTest('tracker-stop') as HTMLButtonElement).disabled).toBe(false);
    expect(byTest('tracker-status')?.textContent).toBe(hints.tracking(30, 19, 88));
    open(false);
    await tell('track.state', { job: 'track-1', phase: 'stopped', reason: 'stop', frames: 19, lost: 0, frame: 30, revision: 12, tracked: [11, 30] });
    open(true);
    expect(byTest('tracker-status')?.textContent).toBe(hints.stopped);
    expect((byTest('tracker-stop') as HTMLButtonElement).disabled).toBe(true);
    // The keys of the menu track with the palette closed too.
    open(false);
    fireEvent.keyDown(document.body, { key: 't', code: 'KeyT', ctrlKey: true });
    await settle();
    expect(sent('track.start').map(p => p.direction)).toEqual(['forward', 'forward']);
  });

  it('takes as its own a track of this connection that it did not know of, from the engine\'s news', async () => {
    const { sent, tell } = mount([windowOf('w1')]);
    // News of another session's engine is not this page's.
    await tell('track.progress', { job: 'track-3', frame: 5, timeline_frame: 5, done: 1, total: 9, lost: 0, revision: 4 }, 2);
    expect((byTest('tracker-stop') as HTMLButtonElement).disabled).toBe(true);
    await tell('track.progress', { job: 'track-7', frame: 5, timeline_frame: 5, done: 1, total: 9, lost: 0, revision: 4 });
    expect((byTest('tracker-stop') as HTMLButtonElement).disabled).toBe(false);
    expect((byTest('tracker-forward') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(byTest('tracker-stop')!);
    await settle();
    expect(sent('track.stop')).toEqual([{ job: 'track-7' }]);
    await tell('track.state', { job: 'track-7', phase: 'done', reason: null, frames: 9, lost: 0, frame: 9, revision: 5, tracked: [0, 9] });
    expect((byTest('tracker-forward') as HTMLButtonElement).disabled).toBe(false);
  });

  it('leaves the keys of the menu alone with no window selected or no track to stop', async () => {
    const { sent } = mount([windowOf('w1')], null);
    const forward = new KeyboardEvent('keydown', { key: 't', code: 'KeyT', ctrlKey: true, bubbles: true, cancelable: true });
    document.body.dispatchEvent(forward);
    const stop = new KeyboardEvent('keydown', { key: 't', code: 'KeyT', ctrlKey: true, altKey: true, bubbles: true, cancelable: true });
    document.body.dispatchEvent(stop);
    await settle();
    expect(forward.defaultPrevented).toBe(false);
    expect(stop.defaultPrevented).toBe(false);
    expect(sent('track.start')).toEqual([]);
    expect(sent('track.stop')).toEqual([]);
  });

  it('copies one window\'s track and pastes it to another of the node', async () => {
    const windows = [windowOf('w1', { data: data() }), windowOf('w2')];
    const first = mount(windows, 'w1');
    fireEvent.change(byTest('tracker-options')!, { target: { value: 'copy' } });
    expect(byTest('tracker-status')?.textContent).toBe(hints.copied);
    cleanup();
    const second = mount(windows, 'w2');
    fireEvent.change(byTest('tracker-options')!, { target: { value: 'paste' } });
    await settle();
    expect(second.sent('track.edit').map(p => [p.window, p.edit])).toEqual([['w2', { kind: 'paste', from: 'w1' }]]);
    expect(first.sent('track.edit')).toEqual([]);
  });
});

describe('IntelliTrack in the Tracker palette (p. 3234)', () => {
  const ai = en.hint.studio.videoAi;

  it('is ready where one of its models is installed or imported, and not known where the engine tells no models', () => {
    expect(intelliTrackReady([{ id: 'bootstapir_causal', state: 'missing' }, { id: 'vittrack', state: 'imported' }])).toBe(true);
    expect(intelliTrackReady([{ id: 'bootstapir_causal', state: 'installed' }])).toBe(true);
    expect(intelliTrackReady([{ id: 'bootstapir_causal', state: 'partial' }, { id: 'vittrack', state: 'corrupt' }, { id: 'sface', state: 'installed' }]))
      .toBe(false);
    expect(intelliTrackReady(undefined)).toBeNull();
  });

  it('says why a track that its model ended ended, and nothing of any other end', () => {
    const end = { job: 'track-1', frames: 0, lost: 0, frame: 11, revision: 10, tracked: null };
    const needs = { model: 'bootstapir_causal', or: ['vittrack'] };
    expect(modelEnded({ ...end, phase: 'failed', reason: 'model', message: 'neither is installed', result: needs }, ai)).toBe(ai[INTELLITRACK_SAID.needed]);
    expect(modelEnded({ ...end, phase: 'failed', reason: 'model', message: 'the model failed: broken' }, ai)).toBe(ai[INTELLITRACK_SAID.failed]);
    expect(modelEnded({ ...end, phase: 'failed', reason: 'cannot_read' }, ai)).toBeNull();
    expect(modelEnded({ ...end, phase: 'done', reason: null }, ai)).toBeNull();
  });

  it('tracks the crosshairs by IntelliTrack, says above its controls that neither of its models is installed, and why its track ended', async () => {
    const { call, sent, tell } = mount([windowOf('w1', { crosshairs: [[0.25, 0.25]], data: data() })]);
    const answered = call.getMockImplementation()!;
    const models = [{ id: 'bootstapir_causal', state: 'missing' }, { id: 'vittrack', state: 'missing' }];
    call.mockImplementation((async (method: string, params?: Record<string, unknown>) => (method === 'ai.models'
      ? { ok: true, result: { models } } : answered(method, params))) as never);
    expect(byTest('tracker-model-missing')).toBeNull();
    fireEvent.change(byTest('tracker-kind')!, { target: { value: 'intelli' } });
    await settle();
    // Its crosshairs are the point tracker's.
    expect(byTest('tracker-add-point')).not.toBeNull();
    expect(sent('ai.models')).toHaveLength(1);
    expect(byTest('tracker-model-missing')?.textContent).toBe(ai[INTELLITRACK_SAID.needed]);
    fireEvent.click(byTest('tracker-forward')!);
    await settle();
    expect(sent('track.start').map(p => p.tracker)).toEqual(['intelli']);
    await tell('track.state', { job: 'track-1', phase: 'failed', reason: 'model', frames: 0, lost: 0, frame: 11, revision: 10, tracked: null,
      message: 'neither is installed', result: { model: 'bootstapir_causal', or: ['vittrack'] } });
    expect(byTest('tracker-status')?.textContent).toBe(ai[INTELLITRACK_SAID.needed]);
    // A model installed since: chosen again, the engine is asked again, and the palette says so no more.
    models[1].state = 'installed';
    fireEvent.change(byTest('tracker-kind')!, { target: { value: 'point' } });
    fireEvent.change(byTest('tracker-kind')!, { target: { value: 'intelli' } });
    await settle();
    expect(sent('ai.models')).toHaveLength(2);
    expect(byTest('tracker-model-missing')).toBeNull();
  });
});

it('clears the graph drag on cancellation and ignores later hover events', () => {
  mount([windowOf('w1', { mode: 'frame', data: data() })]);
  const svg = byTest('tracker-graph')!;
  svg.getBoundingClientRect = () => new DOMRect(0, 0, 100, 120);
  fireEvent.pointerDown(svg, { pointerId: 1, clientX: 50, clientY: 0 });
  fireEvent.pointerMove(svg, { pointerId: 1, clientX: 100, clientY: 45 });
  expect(byTest('tracker-selection')).not.toBeNull();
  fireEvent.pointerCancel(svg, { pointerId: 1 });
  fireEvent.pointerMove(svg, { pointerId: 1, clientX: 80, clientY: 50 });
  expect(byTest('tracker-selection')).toBeNull();
});
