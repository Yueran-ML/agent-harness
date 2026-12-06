// @vitest-environment jsdom
/**
 * The pointer over the viewer on macOS, where the engine's view is a layer that no event of the
 * system reaches: while the engine says that the view takes the pointer, what the mouse or a pen
 * does over it is kept from the page and told to the engine (`view.input`), and its cursor shown.
 */
import { useRef, useState } from 'react';
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineAnswer, EngineEvent, Monitor, PageMethod, PointerCursor, ViewInputEvent } from '../src/studio/engine';
import { useOverlay } from '../src/app/overlay';
import { useViewerRect } from '../src/studio/useViewerRect';
import { followViewerPointer, INPUT_MOST, useViewerPointer } from '../src/studio/useViewerPointer';
import { Viewer as StudioViewer } from '../src/studio/Viewer';
import { likeABrowser } from './mounted';

let frames = new Map<number, FrameRequestCallback>();
let nextFrame = 0;
const drawFrame = () => act(() => {
  const now = [...frames.values()];
  frames.clear();
  for (const callback of now) callback(0);
});
/** Let what the engine answered be heard, and what waited behind it be sent. */
const settle = () => act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); });

beforeEach(() => {
  likeABrowser();
  frames = new Map();
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { nextFrame += 1; frames.set(nextFrame, callback); return nextFrame; });
  vi.stubGlobal('cancelAnimationFrame', (id: number) => { frames.delete(id); });
  vi.stubGlobal('devicePixelRatio', 2);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete (window as { columbina?: unknown }).columbina;
});

const SESSION = 4;

/** The shell, as the test holds it: what the page asks of the engine, and what the engine tells. */
function shell(answer: (method: PageMethod) => Promise<EngineAnswer> = async () => ({ ok: true, result: { monitor: 'timeline', taken: true, told: 1 } })) {
  const listeners = new Set<(event: EngineEvent) => void>();
  const call = vi.fn((method: PageMethod, _params?: Record<string, unknown>, _context?: { expectedSession: number }) => answer(method));
  return {
    viewRect: vi.fn(async () => {}),
    viewShow: vi.fn(async () => {}),
    onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    call,
    tell: (event: EngineEvent) => act(() => { for (const listener of [...listeners]) listener(event); }),
    /** The engine says whether the view of `monitor` takes the pointer, and with which cursor. */
    taken(on: boolean, cursor: PointerCursor = 'crosshair', monitor: Monitor = 'timeline', session = SESSION) {
      this.tell({ kind: 'notification', session, method: 'view.pointer_taken', params: { monitor, on, cursor: on ? cursor : null } });
    },
    /** Every event told to the view, in order. */
    told(): ViewInputEvent[] {
      return call.mock.calls.filter(([method]) => method === 'view.input')
        .flatMap(([, params]) => (params as { events: ViewInputEvent[] }).events);
    },
  };
}
type Shell = ReturnType<typeof shell>;

const at = (left: number, top: number, right: number, bottom: number) =>
  ({ left, top, right, bottom, width: right - left, height: bottom - top, x: left, y: top, toJSON() {} }) as DOMRect;

/** Where the viewer lies, in pixels of the page: 640 × 360 pixels of the screen from (201, 101), at a ratio of 2. */
const BOX = at(100.25, 50.5, 420.25, 230.5);

/** Something that lies over the page while it is open. */
function Lying({ open }: { open: boolean }) {
  useOverlay(open);
  return null;
}

/** The page: a viewer told to the shell and the pointer over it, inside what hears for the page, beside a button of the page. */
function Page({ bridge, heard, monitor = 'timeline', lying = false }: { bridge: Shell; heard: string[]; monitor?: Monitor; lying?: boolean }) {
  const element = useRef<HTMLDivElement>(null);
  const [active] = useState(true);
  useViewerRect(element, bridge, active, monitor);
  useViewerPointer(element, bridge, active, monitor);
  const hear = (event: { type: string }) => { heard.push(event.type); };
  return <div onPointerDown={hear} onPointerMove={hear} onPointerUp={hear} onMouseDown={hear} onMouseMove={hear} onMouseUp={hear}
    onClick={hear} onDoubleClick={hear} onContextMenu={hear} onWheel={hear}>
    <div data-test="viewer" ref={(node) => { element.current = node; if (node) node.getBoundingClientRect = () => BOX; }} />
    <button type="button" data-test="elsewhere">elsewhere</button>
    <Lying open={lying} />
  </div>;
}

function mount(given: { bridge?: Shell; monitor?: Monitor } = {}) {
  const bridge = given.bridge ?? shell();
  const heard: string[] = [];
  const shown = render(<Page bridge={bridge} heard={heard} monitor={given.monitor} />);
  drawFrame();
  const viewer = shown.container.querySelector<HTMLElement>('[data-test="viewer"]')!;
  const elsewhere = shown.container.querySelector<HTMLElement>('[data-test="elsewhere"]')!;
  // The pointer that the viewer captured, as a browser keeps it.
  const captures = new Set<number>();
  viewer.setPointerCapture = (pointer: number) => { captures.add(pointer); };
  viewer.hasPointerCapture = (pointer: number) => captures.has(pointer);
  viewer.releasePointerCapture = (pointer: number) => {
    captures.delete(pointer);
    fireEvent.lostPointerCapture(viewer, { pointerId: pointer, pointerType: 'mouse' });
  };
  return { bridge, heard, viewer, elsewhere, captures, shown, lying: (open: boolean) => shown.rerender(<Page bridge={bridge} heard={heard} monitor={given.monitor} lying={open} />) };
}

/** A point of the page over the view: 20, 19 of the view's pixels. */
const OVER = { clientX: 110.6, clientY: 60.3 };
/** A point of the page beyond the view. */
const BEYOND = { clientX: 99, clientY: 300 };

/** The mouse pressed, as a browser tells it: the pointer first, then the mouse. */
function press(target: HTMLElement, button: number, buttons: number, point: { clientX: number; clientY: number }, more: Record<string, unknown> = {}) {
  if ((buttons & ~(1 << [0, 2, 1][button]!)) === 0) fireEvent.pointerDown(target, { pointerId: 1, pointerType: 'mouse', button, buttons, ...point, ...more });
  else fireEvent.pointerMove(target, { pointerId: 1, pointerType: 'mouse', button, buttons, ...point, ...more });
  return fireEvent.mouseDown(target, { button, buttons, detail: 1, ...point, ...more });
}
function release(target: HTMLElement, button: number, buttons: number, point: { clientX: number; clientY: number }, more: Record<string, unknown> = {}) {
  if (buttons === 0) fireEvent.pointerUp(target, { pointerId: 1, pointerType: 'mouse', button, buttons, ...point, ...more });
  else fireEvent.pointerMove(target, { pointerId: 1, pointerType: 'mouse', button, buttons, ...point, ...more });
  return fireEvent.mouseUp(target, { button, buttons, ...point, ...more });
}
function move(target: HTMLElement, buttons: number, point: { clientX: number; clientY: number }, more: Record<string, unknown> = {}) {
  const heard = fireEvent.pointerMove(target, { pointerId: 1, pointerType: 'mouse', button: -1, buttons, ...point, ...more });
  fireEvent.mouseMove(target, { button: 0, buttons, ...point, ...more });
  return heard;
}

describe('the pointer over the viewer on macOS', () => {
  it('is the page’s until the engine says that the view takes it, and then the view’s, with its cursor', async () => {
    const { bridge, heard, viewer } = mount();
    press(viewer, 0, 1, OVER);
    release(viewer, 0, 0, OVER);
    fireEvent.click(viewer, OVER);
    expect(heard).toEqual(['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']);
    expect(bridge.call).not.toHaveBeenCalled();
    expect(viewer.style.cursor).toBe('');

    bridge.taken(true, 'crosshair');
    expect(viewer.style.cursor).toBe('crosshair');
    heard.length = 0;
    expect(press(viewer, 0, 1, OVER, { shiftKey: true })).toBe(false);
    move(viewer, 1, { clientX: 111, clientY: 61 });
    expect(release(viewer, 0, 0, { clientX: 111, clientY: 61 }, { metaKey: true })).toBe(false);
    fireEvent.click(viewer, OVER);
    await settle();
    // Nothing of it reached the page.
    expect(heard).toEqual([]);
    expect(bridge.told()).toEqual([
      { kind: 'down', button: 'left', buttons: ['left'], x: 20, y: 19, clicks: 1, shift: true, ctrl: false, alt: false },
      { kind: 'move', buttons: ['left'], x: 21, y: 21, shift: false, ctrl: false, alt: false },
      // ⌘ is told as Ctrl, as everywhere in the page.
      { kind: 'up', button: 'left', buttons: [], x: 21, y: 21, shift: false, ctrl: true, alt: false },
    ]);
    // Told in the session that the engine said it in, on the monitor of the viewer.
    expect(bridge.call.mock.calls[0]!.slice(0, 1)).toEqual(['view.input']);
    expect((bridge.call.mock.calls[0]![1] as { monitor: Monitor }).monitor).toBe('timeline');
    expect(bridge.call.mock.calls[0]![2]).toEqual({ expectedSession: SESSION });

    // Another cursor, then none: the page has the pointer again.
    bridge.taken(true, 'resize_ew');
    expect(viewer.style.cursor).toBe('ew-resize');
    bridge.taken(true, 'none');
    expect(viewer.style.cursor).toBe('none');
    bridge.taken(false);
    expect(viewer.style.cursor).toBe('');
    press(viewer, 0, 1, OVER);
    expect(heard).toEqual(['pointerdown', 'mousedown']);
  });

  it('follows a drag beyond the view, and keeps the click that ends it from the page', async () => {
    const { bridge, heard, viewer, elsewhere, captures } = mount();
    bridge.taken(true);
    press(viewer, 2, 2, OVER);
    expect(captures).toEqual(new Set([1]));
    // The browser sends the captured pointer to the viewer, wherever it is.
    move(viewer, 2, BEYOND);
    // A second button pressed, and released, while the first is held.
    press(viewer, 1, 6, BEYOND);
    release(viewer, 1, 2, BEYOND);
    release(viewer, 2, 0, BEYOND);
    expect(captures).toEqual(new Set());
    fireEvent.contextMenu(viewer, BEYOND);
    fireEvent.click(viewer, BEYOND);
    fireEvent(viewer, new MouseEvent('auxclick', { bubbles: true, cancelable: true, button: 2, ...BEYOND }));
    await settle();
    expect(heard).toEqual([]);
    expect(bridge.told().map(event => [event.kind, event.button ?? null, event.buttons, event.x, event.y])).toEqual([
      ['down', 'right', ['right'], 20, 19],
      ['move', null, ['right'], -3, 499],
      ['down', 'middle', ['right', 'middle'], -3, 499],
      ['up', 'middle', ['right'], -3, 499],
      ['up', 'right', [], -3, 499],
    ]);
    // A click of the page, later, is the page's.
    fireEvent.click(elsewhere);
    expect(heard).toEqual(['click']);
  });

  it('counts a double click and keeps the menu of the system from opening over the view', async () => {
    const { bridge, heard, viewer } = mount();
    bridge.taken(true);
    press(viewer, 0, 1, OVER);
    release(viewer, 0, 0, OVER);
    fireEvent.pointerDown(viewer, { pointerId: 1, pointerType: 'mouse', button: 0, buttons: 1, ...OVER });
    fireEvent.mouseDown(viewer, { button: 0, buttons: 1, detail: 2, ...OVER });
    release(viewer, 0, 0, OVER);
    fireEvent.doubleClick(viewer, OVER);
    expect(fireEvent.contextMenu(viewer, OVER)).toBe(false);
    await settle();
    expect(heard).toEqual([]);
    expect(bridge.told().filter(event => event.kind === 'down').map(event => event.clicks)).toEqual([1, 2]);
  });

  it('tells a click with Control on a Mac as one of the right button, with Control held as no key, and keeps its menu from the page', async () => {
    (window as { columbina?: unknown }).columbina = { platform: 'darwin' };
    const { bridge, heard, viewer } = mount();
    bridge.taken(true);
    // As Chromium tells a click with Control on a Mac: the left button pressed, a menu at once, the button released, and no click.
    press(viewer, 0, 1, OVER, { ctrlKey: true });
    expect(fireEvent.contextMenu(viewer, { button: 0, buttons: 1, ctrlKey: true, ...OVER })).toBe(false);
    release(viewer, 0, 0, OVER, { ctrlKey: true });
    // With ⌘ besides, dragged beyond the view and released once Control is let go: the right button still, and ⌘ is Ctrl.
    press(viewer, 0, 1, OVER, { ctrlKey: true, metaKey: true });
    move(viewer, 1, BEYOND, { ctrlKey: true, metaKey: true });
    release(viewer, 0, 0, BEYOND, { metaKey: true });
    // Control pressed while the left button is held, after it was pressed, makes no right button of it.
    press(viewer, 0, 1, OVER);
    release(viewer, 0, 0, OVER, { ctrlKey: true });
    await settle();
    expect(heard).toEqual([]);
    expect(bridge.told()).toEqual([
      { kind: 'down', button: 'right', buttons: ['right'], x: 20, y: 19, clicks: 1, shift: false, ctrl: false, alt: false },
      { kind: 'up', button: 'right', buttons: [], x: 20, y: 19, shift: false, ctrl: false, alt: false },
      { kind: 'down', button: 'right', buttons: ['right'], x: 20, y: 19, clicks: 1, shift: false, ctrl: true, alt: false },
      { kind: 'move', buttons: ['right'], x: -3, y: 499, shift: false, ctrl: true, alt: false },
      { kind: 'up', button: 'right', buttons: [], x: -3, y: 499, shift: false, ctrl: true, alt: false },
      { kind: 'down', button: 'left', buttons: ['left'], x: 20, y: 19, clicks: 1, shift: false, ctrl: false, alt: false },
      { kind: 'up', button: 'left', buttons: [], x: 20, y: 19, shift: false, ctrl: true, alt: false },
    ]);
  });

  it('tells a click with Control as one of the left button with Ctrl held where the system is not macOS', async () => {
    (window as { columbina?: unknown }).columbina = { platform: 'win32' };
    const { bridge, viewer } = mount();
    bridge.taken(true);
    press(viewer, 0, 1, OVER, { ctrlKey: true });
    release(viewer, 0, 0, OVER, { ctrlKey: true });
    await settle();
    expect(bridge.told()).toEqual([
      { kind: 'down', button: 'left', buttons: ['left'], x: 20, y: 19, clicks: 1, shift: false, ctrl: true, alt: false },
      { kind: 'up', button: 'left', buttons: [], x: 20, y: 19, shift: false, ctrl: true, alt: false },
    ]);
  });

  it('leaves a drag of the page that passes over the view to the page, and a release of a press of the page', async () => {
    const { bridge, heard, viewer, elsewhere } = mount();
    bridge.taken(true);
    // Pressed on the page, dragged over the view, released there.
    press(elsewhere, 0, 1, BEYOND);
    move(viewer, 1, OVER);
    press(viewer, 2, 3, OVER);
    release(viewer, 2, 1, OVER);
    release(viewer, 0, 0, OVER);
    await settle();
    expect(bridge.call).not.toHaveBeenCalled();
    expect(heard).toEqual(['pointerdown', 'mousedown', 'pointermove', 'mousemove', 'pointermove', 'mousedown', 'pointermove', 'mouseup', 'pointerup', 'mouseup']);
    // The pointer that moves over the view with nothing held is the view's.
    heard.length = 0;
    move(viewer, 0, OVER);
    move(elsewhere, 0, BEYOND);
    await settle();
    expect(heard).toEqual(['pointermove', 'mousemove']);
    expect(bridge.told()).toEqual([{ kind: 'move', buttons: [], x: 20, y: 19, shift: false, ctrl: false, alt: false }]);
  });

  it('ends a drag where the capture is lost, or where a button was released that the page did not hear', async () => {
    const { bridge, heard, viewer } = mount();
    bridge.taken(true);
    press(viewer, 0, 1, OVER, { altKey: true });
    fireEvent.lostPointerCapture(viewer, { pointerId: 1, pointerType: 'mouse', ...BEYOND });
    // The release that follows is no longer the view's.
    release(viewer, 0, 0, OVER);
    expect(heard).toEqual(['pointerup', 'mouseup']);
    heard.length = 0;
    press(viewer, 0, 1, OVER);
    move(viewer, 0, OVER);
    await settle();
    expect(bridge.told().map(event => [event.kind, event.button ?? null, event.buttons, event.alt])).toEqual([
      ['down', 'left', ['left'], true],
      ['cancel', null, [], false],
      ['down', 'left', ['left'], false],
      ['cancel', null, [], false],
    ]);
    expect(heard).toEqual([]);
  });

  it('tells each place that the browser put together into one move', async () => {
    const { bridge, viewer } = mount();
    bridge.taken(true);
    const places = [{ clientX: 105, clientY: 55 }, { clientX: 106, clientY: 56 }].map(point =>
      new PointerEvent('pointermove', { pointerId: 1, pointerType: 'mouse', button: -1, buttons: 0, ...point }));
    const moved = new PointerEvent('pointermove', { bubbles: true, cancelable: true, pointerId: 1, pointerType: 'mouse', button: -1, buttons: 0, clientX: 106, clientY: 56 });
    Object.defineProperty(moved, 'getCoalescedEvents', { value: () => places });
    act(() => { viewer.dispatchEvent(moved); });
    await settle();
    expect(bridge.told().map(event => [event.x, event.y])).toEqual([[9, 9], [11, 11]]);
  });

  it('turns the wheel in units of 120 a detent, keeps what is left below a unit, and tells Shift turned sideways', async () => {
    const { bridge, heard, viewer } = mount();
    bridge.taken(true);
    // A detent of a wheel is 40 pixels on macOS, down; a line is a third of one, up.
    expect(fireEvent.wheel(viewer, { deltaY: 40, deltaMode: 0, ...OVER })).toBe(false);
    fireEvent.wheel(viewer, { deltaY: -1, deltaMode: 1, ...OVER });
    // A trackpad turns it by bits of a pixel: a quarter is three quarters of a unit.
    for (let times = 0; times < 4; times += 1) fireEvent.wheel(viewer, { deltaY: 0.25, deltaMode: 0, ...OVER });
    fireEvent.wheel(viewer, { deltaX: -40, deltaY: 0, shiftKey: true, deltaMode: 0, ...OVER });
    // Beyond the view, the page's.
    fireEvent.wheel(viewer, { deltaY: 40, deltaMode: 0, ...BEYOND });
    await settle();
    expect(heard).toEqual(['wheel']);
    const wheels = bridge.told();
    expect(wheels.map(event => event.delta)).toEqual([-120, 40, -1, -1, -1, 120]);
    expect(wheels.at(-1)).toMatchObject({ kind: 'wheel', shift: true, x: 20, y: 19 });
  });

  it('tells a pen with what it tells of itself, as the left button, and its hover', async () => {
    const { bridge, heard, viewer } = mount();
    bridge.taken(true);
    const pen = { pointerId: 7, pointerType: 'pen' };
    fireEvent.pointerMove(viewer, { ...pen, button: -1, buttons: 0, pressure: 0, tiltX: 5, tiltY: 0, ...OVER });
    expect(fireEvent.pointerDown(viewer, { ...pen, button: 0, buttons: 1, pressure: 0.5, tiltX: 30, tiltY: -20, ...OVER })).toBe(false);
    // An event of the mouse made of it anyway is not the page's.
    fireEvent.mouseDown(viewer, { button: 0, buttons: 1, ...OVER });
    fireEvent.pointerMove(viewer, { ...pen, button: -1, buttons: 3, pressure: 0.75, tiltX: 0, tiltY: 0, ...BEYOND });
    fireEvent.pointerUp(viewer, { ...pen, button: 0, buttons: 0, pressure: 0, tiltX: 0, tiltY: 0, ...BEYOND });
    fireEvent.lostPointerCapture(viewer, { ...pen });
    await settle();
    expect(heard).toEqual([]);
    expect(bridge.told()).toEqual([
      { kind: 'move', buttons: [], x: 20, y: 19, shift: false, ctrl: false, alt: false, pen: { pressure: 0, tilt: [5, 0], eraser: false, barrel: false } },
      { kind: 'down', button: 'left', buttons: ['left'], x: 20, y: 19, clicks: 1, shift: false, ctrl: false, alt: false, pen: { pressure: 0.5, tilt: [30, -20], eraser: false, barrel: false } },
      { kind: 'move', buttons: ['left'], x: -3, y: 499, shift: false, ctrl: false, alt: false, pen: { pressure: 0.75, tilt: [0, 0], eraser: false, barrel: true } },
      { kind: 'up', button: 'left', buttons: [], x: -3, y: 499, shift: false, ctrl: false, alt: false, pen: { pressure: 0, tilt: [0, 0], eraser: false, barrel: false } },
    ]);
  });

  it('ends a drag where it was when the viewer goes before its release', async () => {
    const { bridge, viewer, shown } = mount();
    bridge.taken(true);
    press(viewer, 0, 1, OVER);
    move(viewer, 1, BEYOND);
    shown.unmount();
    await settle();
    expect(bridge.told().map(event => [event.kind, event.x, event.y, event.buttons])).toEqual([
      ['down', 20, 19, ['left']],
      ['move', -3, 499, ['left']],
      ['cancel', -3, 499, []],
    ]);
  });

  it('leaves the pointer to the page while something lies over the viewer', async () => {
    const { bridge, heard, viewer, lying } = mount();
    bridge.taken(true);
    lying(true);
    press(viewer, 0, 1, OVER);
    release(viewer, 0, 0, OVER);
    expect(heard).toEqual(['pointerdown', 'mousedown', 'pointerup', 'mouseup']);
    lying(false);
    heard.length = 0;
    press(viewer, 0, 1, OVER);
    await settle();
    expect(heard).toEqual([]);
    expect(bridge.told().map(event => event.kind)).toEqual(['down']);
  });

  it('sends one request at a time, with what waited behind it, and nothing more to an engine that reads the pointer itself', async () => {
    let answered = null as (() => void) | null;
    const bridge = shell(method => (method === 'view.input' && answered === null
      ? new Promise<EngineAnswer>((resolve) => { answered = () => resolve({ ok: true, result: { monitor: 'timeline', taken: true, told: 1 } }); })
      : Promise.resolve({ ok: false, error: { code: -32003, message: 'the view reads the pointer itself', data: { reason: 'unsupported' } } })));
    const { viewer } = mount({ bridge });
    bridge.taken(true);
    move(viewer, 0, OVER);
    move(viewer, 0, { clientX: 111, clientY: 61 });
    move(viewer, 0, { clientX: 112, clientY: 62 });
    expect(bridge.call).toHaveBeenCalledTimes(1);
    act(() => { answered!(); });
    await settle();
    expect(bridge.call).toHaveBeenCalledTimes(2);
    expect((bridge.call.mock.calls[1]![1] as { events: unknown[] }).events).toHaveLength(2);
    // Refused as the engine on Windows refuses it: nothing more is told.
    move(viewer, 0, OVER);
    await settle();
    expect(bridge.call).toHaveBeenCalledTimes(2);
    expect(INPUT_MOST).toBe(256);
  });

  it('listens to the wheel of the page only while the view takes the pointer, so that the page scrolls without waiting otherwise', async () => {
    const added = vi.spyOn(window, 'addEventListener');
    const removed = vi.spyOn(window, 'removeEventListener');
    const wheels = (spy: typeof added) => spy.mock.calls.filter(([type]) => type === 'wheel');
    const { bridge } = mount();
    expect(wheels(added)).toEqual([]);
    bridge.taken(true);
    expect(wheels(added)).toEqual([['wheel', expect.any(Function), { capture: true, passive: false }]]);
    // Another cursor is no other listener.
    bridge.taken(true, 'move');
    expect(wheels(added)).toHaveLength(1);
    bridge.taken(false);
    expect(wheels(removed)).toEqual([['wheel', wheels(added)[0]![1], { capture: true, passive: false }]]);
  });

  it('is let go once the engine ends, and what the engine said before a viewer was shown is known to it', async () => {
    const bridge = shell();
    followViewerPointer(bridge);
    bridge.taken(true, 'move', 'source');
    const { heard, viewer, shown } = mount({ bridge, monitor: 'source' });
    expect(viewer.style.cursor).toBe('move');
    bridge.tell({ kind: 'exited', session: SESSION, expected: true, code: 0, signal: null });
    expect(viewer.style.cursor).toBe('');
    press(viewer, 0, 1, OVER);
    expect(heard).toEqual(['pointerdown', 'mousedown']);
    // Taken again, then the viewer is gone: its cursor goes with it.
    bridge.taken(true, 'move', 'source', SESSION + 1);
    expect(viewer.style.cursor).toBe('move');
    shown.unmount();
    expect(viewer.style.cursor).toBe('');
  });

  it('is told by the viewer of the studio only on macOS, and not where the viewer says something in place of the picture', async () => {
    const bridge = shell();
    followViewerPointer(bridge);
    const shownOn = (platform: string, notice: Parameters<typeof StudioViewer>[0]['notice']) => {
      (window as { columbina?: unknown }).columbina = { platform };
      const shown = render(<StudioViewer bridge={bridge} native active monitor="timeline" notice={notice} onRetry={() => {}} />);
      drawFrame();
      const box = shown.container.querySelector<HTMLElement>('[data-test="viewer-box"]')!;
      box.getBoundingClientRect = () => BOX;
      return { shown, box };
    };
    bridge.taken(true, 'crosshair');
    const mac = shownOn('darwin', null);
    expect(mac.box.style.cursor).toBe('crosshair');
    mac.shown.unmount();
    const windows = shownOn('win32', null);
    expect(windows.box.style.cursor).toBe('');
    windows.shown.unmount();
    const stopped = shownOn('darwin', { kind: 'stopped' });
    expect(stopped.box.style.cursor).toBe('');
    stopped.shown.unmount();
  });
});
