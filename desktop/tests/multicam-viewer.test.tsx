// @vitest-environment jsdom
/**
 * The Multicam Viewer (Reference Manual 20, pp. 896–898; plan C6): a mode of the source viewer, in which the engine draws the angles
 * of the multicam clip under the playhead of the timeline monitor as a grid in the view of the source monitor (`multicam.viewer`).
 * The grid's size and page are asked of the engine; a click on a cell, told by `view.pointer`, switches the angle of the clip under
 * the playhead paused and cuts and switches while playing; the three-state switch chooses picture, sound or both; and the keys of
 * DaVinci Resolve choose what a click switches and the page, the keys 1–9 being left to the timeline.
 */
import { MulticamControls } from '../src/studio/multicam/MulticamControls';
import { act, cleanup, fireEvent, render, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EngineEvent, MulticamGrid, Timeline, TimelineTransportState } from '../src/studio/engine';
import { angleEdit, angleOfCell, cellAt, gridSides, multicamKey, readKept, stepAngle, turnPage } from '../src/studio/multicam/grid';
import { useMulticamViewer } from '../src/studio/multicam/useMulticamViewer';

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); document.body.innerHTML = ''; localStorage.clear(); });

const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });

/** A grid of 2 × 2 of a multicam clip of five angles, the clip `c1` showing angle 1, its sound of angle 1. */
function grid(patch: Partial<MulticamGrid> = {}): MulticamGrid {
  return {
    side: 2, page: 0, pages: 2, large: false, clip: 'c1', timeline: 'mc', frame: 40,
    angles: ['Wide', 'Close', 'Left', 'Right', 'Top'], cells: [0, 1, 2, 3], active: 1, audio: 1,
    width: 1920, height: 1080, level: 0, late: 0, ...patch,
  };
}

function state(playing: boolean, multicam: MulticamGrid | undefined): TimelineTransportState {
  return {
    monitor: 'timeline', timeline: 't1', frame: 65, playing, speed: 1, exact: true, shown: 65, last: 999,
    sound: 'off', proxies: true, source: 'proxy', late: 0, ...(multicam === undefined ? {} : { multicam }),
  };
}

const timeline = { id: 't1' } as Timeline;

function mount(told: TimelineTransportState) {
  const listeners: ((event: EngineEvent) => void)[] = [];
  const bridge = {
    call: vi.fn(async (_method: string, _params?: Record<string, unknown>) => ({ ok: true as const, result: {} })),
    onEvent: vi.fn((listener: (event: EngineEvent) => void) => { listeners.push(listener); return () => {}; }),
  };
  const failures: unknown[] = [];
  const hook = renderHook(({ shown }: { shown: TimelineTransportState }) => useMulticamViewer({
    bridge, session: 1, timeline, state: shown, frame: shown.frame ?? 0, onFailure: failure => failures.push(failure),
  }), { initialProps: { shown: told } });
  const tell = (event: EngineEvent) => act(() => { for (const listener of listeners) listener(event); });
  return { bridge, hook, tell, failures };
}

/** A press of the left button on the view of the source monitor at (x, y) of its picture. */
function press(x: number, y: number, alt = false): EngineEvent {
  return {
    kind: 'notification', session: 1, method: 'view.pointer',
    params: { monitor: 'source', kind: 'down', button: 'left', buttons: ['left'], x, y, inside: true, window: { x, y }, shift: false, ctrl: false, alt },
  };
}

function key(init: KeyboardEventInit) {
  const event = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });
  act(() => { document.body.dispatchEvent(event); });
  return event;
}

const applied = (bridge: ReturnType<typeof mount>['bridge']) => bridge.call.mock.calls
  .filter(([method]) => method === 'transaction.apply').map(([, params]) => params);

describe('the grid of the Multicam Viewer', () => {
  it('has a cell for each point of its picture, in reading order, and none outside it', () => {
    expect(cellAt(2, 10, 10, 1920, 1080)).toBe(0);
    expect(cellAt(2, 1000, 10, 1920, 1080)).toBe(1);
    expect(cellAt(2, 10, 600, 1920, 1080)).toBe(2);
    expect(cellAt(3, 1919.5, 1079.5, 1920, 1080)).toBe(8);
    expect(cellAt(2, -1, 10, 1920, 1080)).toBeNull();
    expect(cellAt(2, 1920, 10, 1920, 1080)).toBeNull();
    expect(angleOfCell(grid({ page: 1, cells: [4] }), 0)).toBe(4);
    expect(angleOfCell(grid({ page: 1, cells: [4] }), 1)).toBeNull();
  });

  it('offers 4 × 4 only where it is allowed, and keeps what was chosen as far as it is whole', () => {
    expect(gridSides(false)).toEqual([1, 2, 3]);
    expect(gridSides(true)).toEqual([1, 2, 3, 4]);
    expect(readKept(null)).toEqual({ side: 2, which: 'video', large: false });
    expect(readKept('{"side":4,"which":"audio","large":false}')).toEqual({ side: 2, which: 'audio', large: false });
    expect(readKept('{"side":4,"which":"sideways","large":true}')).toEqual({ side: 4, which: 'video', large: true });
    expect(readKept('not json')).toEqual({ side: 2, which: 'video', large: false });
  });

  it('turns pages within those there are, and steps from angle to angle going round', () => {
    expect(turnPage(grid(), 1)).toBe(1);
    expect(turnPage(grid({ page: 1 }), 1)).toBe(1);
    expect(turnPage(grid(), -1)).toBe(0);
    expect(stepAngle(grid({ active: 4 }), 1)).toBe(0);
    expect(stepAngle(grid({ active: 0 }), -1)).toBe(4);
    expect(stepAngle(grid({ clip: null }), 1)).toBeNull();
  });
});

describe('the Multicam Viewer of a page', () => {
  it('asks the engine for the grid as it is turned on, sized and paged, and lets the view go as it is turned off', async () => {
    const { bridge, hook } = mount(state(false, grid()));
    expect(bridge.call).not.toHaveBeenCalled();
    act(() => hook.result.current.setOn(true));
    await settle();
    expect(bridge.call).toHaveBeenCalledWith('multicam.viewer', { on: true, side: 2, page: 0, large: false }, { expectedSession: 1 });
    expect(bridge.call).toHaveBeenCalledWith('view.pointer', { monitor: 'source', on: true, cursor: 'arrow' }, { expectedSession: 1 });
    // 4 × 4 is not offered until it is allowed.
    expect(hook.result.current.sides).toEqual([1, 2, 3]);
    act(() => hook.result.current.setLarge(true));
    act(() => hook.result.current.setSide(4));
    await settle();
    expect(bridge.call).toHaveBeenLastCalledWith('multicam.viewer', { on: true, side: 4, page: 0, large: true }, { expectedSession: 1 });
    act(() => hook.result.current.setSide(2));
    act(() => hook.result.current.turn(1));
    await settle();
    expect(bridge.call).toHaveBeenLastCalledWith('multicam.viewer', { on: true, side: 2, page: 1, large: true }, { expectedSession: 1 });
    act(() => hook.result.current.setOn(false));
    await settle();
    expect(bridge.call).toHaveBeenCalledWith('multicam.viewer', { on: false }, { expectedSession: 1 });
    expect(bridge.call).toHaveBeenCalledWith('view.pointer', { monitor: 'source', on: false }, { expectedSession: 1 });
  });

  it('switches the angle of the clip under the playhead with a click on its cell while paused', async () => {
    const { bridge, hook, tell } = mount(state(false, grid()));
    act(() => hook.result.current.setOn(true));
    await settle();
    // The cell at the bottom left is angle 2.
    tell(press(100, 900));
    await settle();
    expect(applied(bridge)).toEqual([{ ops: [{ edit: 'switch_angle', timeline: 't1', clips: ['c1'], angle: 2, which: 'video', linked: true }] }]);
    // The angle that the clip shows already changes nothing, and sends nothing.
    tell(press(1500, 100));
    await settle();
    expect(applied(bridge)).toHaveLength(1);
  });

  it('cuts at the frame shown and switches with a click while playing, and with Alt switches only', async () => {
    const { bridge, hook, tell } = mount(state(true, grid()));
    act(() => hook.result.current.setOn(true));
    await settle();
    tell(press(100, 100));
    await settle();
    expect(applied(bridge)).toEqual([{ ops: [{ edit: 'cut_angle', timeline: 't1', clips: ['c1'], at: 65, angle: 0, which: 'video', linked: true }] }]);
    tell(press(1500, 900, true));
    await settle();
    expect(applied(bridge)[1]).toEqual({ ops: [{ edit: 'switch_angle', timeline: 't1', clips: ['c1'], angle: 3, which: 'video', linked: true }] });
  });

  it('switches the picture, the sound or both as the three-state switch says, and its keys choose it', async () => {
    const { bridge, hook, tell } = mount(state(false, grid()));
    act(() => hook.result.current.setOn(true));
    await settle();
    act(() => hook.result.current.setWhich('video'));
    tell(press(100, 100));
    await settle();
    expect(applied(bridge).at(-1)).toEqual({ ops: [{ edit: 'switch_angle', timeline: 't1', clips: ['c1'], angle: 0, which: 'video', linked: true }] });
    // Alt+Shift+\ : sound only; Alt+Shift+[ : both again (p. 898).
    const audio = key({ key: '|', code: 'Backslash', altKey: true, shiftKey: true });
    expect(audio.defaultPrevented).toBe(true);
    expect(hook.result.current.which).toBe('audio');
    tell(press(100, 100));
    await settle();
    expect(applied(bridge).at(-1)).toEqual({ ops: [{ edit: 'switch_angle', timeline: 't1', clips: ['c1'], angle: 0, which: 'audio', linked: true }] });
    key({ key: '{', code: 'BracketLeft', altKey: true, shiftKey: true });
    expect(hook.result.current.which).toBe('both');
    // What a click switches is kept for the next time.
    expect(JSON.parse(localStorage.getItem('clavilux.multicamViewer') ?? 'null')).toMatchObject({ which: 'both' });
  });

  it('applies the visible angles with the number keys, and pages with Alt+Shift and an arrow', async () => {
    expect(multicamKey({ key: '3', code: 'Digit3', shift: false, ctrl: false, alt: false, meta: false })).toEqual({ kind: 'angle', cell: 2, switchOnly: false });
    expect(multicamKey({ key: '3', code: 'Numpad3', shift: false, ctrl: false, alt: true, meta: false })).toEqual({ kind: 'angle', cell: 2, switchOnly: true });
    expect(multicamKey({ key: '0', code: 'Digit0', shift: false, ctrl: false, alt: false, meta: false })).toBeNull();
    const { bridge, hook } = mount(state(true, grid()));
    act(() => hook.result.current.setOn(true));
    await settle();
    const three = key({ key: '3', code: 'Digit3' });
    await settle();
    expect(three.defaultPrevented).toBe(true);
    expect(applied(bridge)).toEqual([{ ops: [{ edit: 'cut_angle', timeline: 't1', clips: ['c1'], at: 65, angle: 2, which: 'video', linked: true }] }]);
    key({ key: 'ArrowRight', code: 'ArrowRight', altKey: true, shiftKey: true });
    await settle();
    expect(bridge.call).toHaveBeenLastCalledWith('multicam.viewer', { on: true, side: 2, page: 1, large: false }, { expectedSession: 1 });
    // Ctrl+Shift+→: the angle after the one shown, switched without a cut.
    key({ key: 'ArrowRight', code: 'ArrowRight', ctrlKey: true, shiftKey: true });
    await settle();
    expect(applied(bridge).at(-1)).toEqual({ ops: [{ edit: 'switch_angle', timeline: 't1', clips: ['c1'], angle: 2, which: 'video', linked: true }] });
  });

  it('switches to the angle before by ⇧⌘← on a Mac, which holds ⌘ in the place of Ctrl, but not with Ctrl besides', async () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    const { bridge, hook } = mount(state(true, grid()));
    act(() => hook.result.current.setOn(true));
    await settle();
    expect(key({ key: 'ArrowLeft', code: 'ArrowLeft', ctrlKey: true, metaKey: true, shiftKey: true }).defaultPrevented).toBe(false);
    await settle();
    expect(applied(bridge)).toEqual([]);
    expect(key({ key: 'ArrowLeft', code: 'ArrowLeft', metaKey: true, shiftKey: true }).defaultPrevented).toBe(true);
    await settle();
    expect(applied(bridge).at(-1)).toEqual({ ops: [{ edit: 'switch_angle', timeline: 't1', clips: ['c1'], angle: 0, which: 'video', linked: true }] });
  });

  it('switches no angle by Shift and an arrow with the Windows key held on Windows, with Ctrl or without', async () => {
    vi.stubGlobal('clavilux', { platform: 'win32' });
    const { bridge, hook } = mount(state(true, grid()));
    act(() => hook.result.current.setOn(true));
    await settle();
    expect(key({ key: 'ArrowLeft', code: 'ArrowLeft', metaKey: true, shiftKey: true }).defaultPrevented).toBe(false);
    expect(key({ key: 'ArrowRight', code: 'ArrowRight', ctrlKey: true, metaKey: true, shiftKey: true }).defaultPrevented).toBe(false);
    await settle();
    expect(applied(bridge)).toEqual([]);
  });

  it('sends nothing where no multicam clip is under the playhead', async () => {
    const { bridge, hook, tell } = mount(state(true, grid({ clip: null, timeline: null, frame: null, cells: [], active: null, audio: null })));
    act(() => hook.result.current.setOn(true));
    await settle();
    tell(press(100, 100));
    await settle();
    expect(applied(bridge)).toEqual([]);
    expect(angleEdit(grid({ clip: null }), 't1', 0, { which: 'both', playing: true, frame: 3, switchOnly: false })).toBeNull();
  });
});

it('changes the grid, page and active angle with the visible controls', async () => {
  const { bridge, hook } = mount(state(false, grid()));
  act(() => hook.result.current.setOn(true));
  const panel = render(<MulticamControls viewer={hook.result.current} />);
  const refresh = () => panel.rerender(<MulticamControls viewer={hook.result.current} />);
  const element = (id: string) => panel.container.querySelector<HTMLElement>('[data-test="multicam-' + id + '"]')!;
  fireEvent.change(element('side'), { target: { value: '1' } });
  await settle();
  expect(bridge.call).toHaveBeenLastCalledWith('multicam.viewer', { on: true, side: 1, page: 0, large: false }, { expectedSession: 1 });
  hook.rerender({ shown: state(false, grid({ side: 1, cells: [0], pages: 5 })) });
  refresh();
  fireEvent.click(element('next'));
  await settle();
  expect(bridge.call).toHaveBeenLastCalledWith('multicam.viewer', { on: true, side: 1, page: 1, large: false }, { expectedSession: 1 });
  hook.rerender({ shown: state(false, grid({ side: 1, page: 1, cells: [1], pages: 5, active: 0 })) });
  refresh();
  fireEvent.click(element('angle-1'));
  await settle();
  expect(applied(bridge).at(-1)).toEqual({ ops: [{ edit: 'switch_angle', timeline: 't1', clips: ['c1'], angle: 1, which: 'video', linked: true }] });
});
