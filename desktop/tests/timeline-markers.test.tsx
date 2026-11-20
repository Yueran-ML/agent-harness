// @vitest-environment jsdom
/**
 * The markers of a timeline and of its clips on the timeline of the pages (`src/studio/timeline/useMarkers`,
 * `MarkerMarks`, `MarkerDialog`), and the name of a clip (`RenameClip`): what is drawn and where, what each
 * key, drag and dialog sends to the engine, and what is said where a marker cannot go.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { Clip, Marker, Timeline as TimelineModel } from '../src/studio/engine';
import { hourTimecode } from '../src/studio/timecode';
import { HEADER_WIDTH } from '../src/studio/timeline/geometry';
import { Timeline } from '../src/studio/timeline/Timeline';
import { clip, media, timeline } from './timeline-fixture';
import { likeABrowser } from './mounted';

beforeEach(() => {
  likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent);
  // The timeline is 956 px wide beside its headers: its first frames are in the window that it draws, at 4 px a frame.
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(956 + HEADER_WIDTH);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let i = 0; i < 12; i++) await Promise.resolve(); });

const marker = (id: string, at: number, fields: Partial<Marker> = {}): Marker => ({ id, at, length: 0, color: 'blue', name: '', note: '', ...fields });
/** c1 from frame 10 for 60 frames, from the first picture of its media, which counts a tick a frame. */
const model = (markers: Marker[] = [], ofClip: Marker[] = [], fields: Partial<Clip> = {}): TimelineModel =>
  ({ ...timeline([clip('c1', 10, 60, { ...(ofClip.length > 0 ? { markers: ofClip } : {}), ...fields })]), ...(markers.length > 0 ? { markers } : {}) });

type Call = ReturnType<typeof vi.fn>;
function wire(shown: TimelineModel, given: { frame?: number; overview?: boolean } = {}) {
  const call: Call = vi.fn(async (method: string) => ({ ok: true, result: method === 'transaction.apply' ? { revision: 18, done: [] } : {} }));
  const onSeek = vi.fn();
  const bridge = { call, onEvent: vi.fn(() => () => {}) } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
  const view = render(<Timeline timeline={shown} media={[media]} bridge={bridge} session={1} revision={17} frame={given.frame ?? 25} playing={false}
    onSeek={onSeek} overview={given.overview} />);
  return { ...view, call, onSeek };
}
/** The transactions that were sent, each as it was sent. */
const applied = (call: Call) => call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, params]) => params);
const sent = (...ops: object[]) => [{ revision: 17, ops }];
const root = () => document.querySelector<HTMLElement>('.timeline')!;
const clipOf = (id: string) => document.querySelector<HTMLElement>(`[data-clip="${id}"]`)!;
const marks = () => [...document.querySelectorAll<HTMLElement>('[data-marker]')];
const mark = (key: string) => document.querySelector<HTMLElement>(`[data-marker="${key}"]`)!;
const pin = (key: string) => mark(key).querySelector<HTMLButtonElement>('.timeline-marker-pin')!;
const pointer = (clientX: number, extra = {}) => ({ button: 0, clientX, clientY: 50, ...extra });
/** Choose a clip as a press on it does. */
const choose = (id = 'c1') => { fireEvent.pointerDown(clipOf(id), pointer(100)); fireEvent.pointerUp(root(), pointer(100)); };
/** Drag something by so many pixels, and let it go. */
const drag = (what: HTMLElement, by: number, extra = {}) => {
  fireEvent.pointerDown(what, pointer(300, extra)); fireEvent.pointerMove(what, pointer(300 + by, extra)); fireEvent.pointerUp(what, pointer(300 + by, extra));
};
const dialog = () => document.querySelector<HTMLElement>('[data-test="marker-dialog"]');
const field = (name: string) => document.querySelector<HTMLInputElement>(`[data-test="${name}"]`)!;

describe('the markers on a timeline', () => {
  it('are drawn in the ruler, and those that the clips show on their clips', () => {
    // The clip begins at frame 10: the place 5 of its media is shown at frame 15, and the place 500 is not shown.
    wire(model([marker('r1', 25, { color: 'red', name: 'Scene 2', note: 'Tighten the cut' }), marker('r4', 40, { length: 8 })], [marker('r2', 5), marker('r3', 500)]));
    expect(marks().map(each => [each.dataset.marker, each.dataset.owner, each.dataset.color, each.dataset.frame, each.dataset.span])).toEqual([
      ['/r1', 'timeline', 'red', '25', '0'], ['/r4', 'timeline', 'blue', '40', '8'], ['c1/r2', 'clip', 'blue', '15', '0'],
    ]);
    expect(mark('/r1').closest('.timeline-ruler-row')).not.toBeNull();
    expect(mark('c1/r2').closest('.timeline-ruler-row')).toBeNull();
    expect(mark('/r1').style.left).toBe(`${HEADER_WIDTH + 25 * 4}px`);
    expect(mark('c1/r2').style.left).toBe(`${HEADER_WIDTH + 15 * 4}px`);
    // One that lasts has a bar as long as it lasts, and an end to drag.
    expect(mark('/r4').querySelector<HTMLElement>('.timeline-marker-span')!.style.width).toBe('32px');
    expect(mark('/r4').querySelector('.timeline-marker-end')).not.toBeNull();
    expect(mark('/r1').querySelector('.timeline-marker-span')).toBeNull();
    // Each says whose it is, its colour, its name and where it is; its name and its note are its tip.
    expect(pin('/r1').getAttribute('aria-label')).toBe('Timeline marker, Red, Scene 2, 00:00:01:00');
    expect(pin('/r1').title).toBe('Scene 2\nTighten the cut');
    expect(pin('c1/r2').getAttribute('aria-label')).toBe('Clip marker, Blue, 00:00:00:15');
    expect(mark('/r1').style.getPropertyValue('--marker')).not.toBe('');
  });

  it('say where they are from the timecode that the timeline starts at, as the ruler does', () => {
    wire({ ...model([marker('r1', 25)]), start_timecode: hourTimecode({ num: 25, den: 1 }) });
    expect(pin('/r1').getAttribute('aria-label')).toBe('Timeline marker, Blue, 01:00:01:00');
    expect(document.querySelector('.timeline-ruler')!.getAttribute('aria-valuetext')).toBe('01:00:01:00');
  });

  it('draws none, and mounts nothing for them, on a timeline without any', () => {
    wire(model());
    expect(marks()).toEqual([]);
  });

  it('are drawn in an overview, where they are not pressed and M puts none', async () => {
    const { call } = wire(model([marker('r1', 25)]), { overview: true });
    expect(pin('/r1').disabled).toBe(true);
    fireEvent.keyDown(root(), { key: 'm' }); await settle();
    fireEvent.keyDown(root(), { key: 'm', altKey: true }); await settle();
    expect(applied(call)).toEqual([]);
  });
});

describe('the keys of markers', () => {
  it('M puts a marker of the timeline at the playhead where no clip is chosen', async () => {
    const { call } = wire(model());
    fireEvent.keyDown(root(), { key: 'm' }); await settle();
    expect(applied(call)).toEqual(sent({ op: 'add_marker', timeline: 't1', marker: { id: '', at: 25, color: 'blue' } }));
  });

  it('M puts a marker on the clip chosen that the playhead is on, at the place of its source that it shows', async () => {
    const { call } = wire(model());
    choose();
    fireEvent.keyDown(root(), { key: 'm' }); await settle();
    expect(applied(call)).toEqual(sent({ op: 'add_marker', timeline: 't1', clip: 'c1', marker: { id: '', at: 15, color: 'blue' } }));
  });

  it('M marks the timeline where the clip chosen is not under the playhead', async () => {
    const { call } = wire(model(), { frame: 80 });
    choose();
    fireEvent.keyDown(root(), { key: 'm' }); await settle();
    expect(applied(call)).toEqual(sent({ op: 'add_marker', timeline: 't1', marker: { id: '', at: 80, color: 'blue' } }));
  });

  it('M on a marker opens it, and puts no second one there', async () => {
    const { call } = wire(model([marker('r1', 25, { name: 'Scene 2' })]));
    expect(dialog()).toBeNull();
    fireEvent.keyDown(root(), { key: 'm' }); await settle();
    expect(dialog()!.dataset.marker).toBe('/r1');
    expect(field('marker-name').value).toBe('Scene 2');
    expect(field('marker-time').value).toBe('00:00:01:00');
    expect(field('marker-duration').value).toBe('00:00:00:00');
    expect(applied(call)).toEqual([]);
  });

  it('Shift+M opens the marker at the playhead, and nothing where there is none', async () => {
    const { rerender, call } = wire(model([marker('r1', 25)]), { frame: 24 });
    fireEvent.keyDown(root(), { key: 'M', shiftKey: true }); await settle();
    expect(dialog()).toBeNull();
    expect(applied(call)).toEqual([]);
    rerender(<Timeline timeline={model([marker('r1', 24)])} media={[media]} bridge={{ call, onEvent: () => () => {} } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>}
      session={1} revision={17} frame={24} playing={false} onSeek={() => {}} />);
    fireEvent.keyDown(root(), { key: 'M', shiftKey: true }); await settle();
    expect(dialog()!.dataset.marker).toBe('/r1');
  });

  it('Alt+M takes the marker at the playhead away, and Delete the one that was pressed', async () => {
    const { call } = wire(model([marker('r1', 25), marker('r2', 40)]));
    fireEvent.keyDown(root(), { key: 'm', altKey: true }); await settle();
    expect(applied(call)).toEqual(sent({ op: 'remove_marker', timeline: 't1', id: 'r1' }));
    fireEvent.pointerDown(pin('/r2'), pointer(300)); fireEvent.pointerUp(pin('/r2'), pointer(300));
    expect(mark('/r2').dataset.chosen).toBe('true');
    expect(pin('/r2').getAttribute('aria-pressed')).toBe('true');
    fireEvent.keyDown(root(), { key: 'Delete' }); await settle();
    expect(applied(call).at(-1)).toEqual(sent({ op: 'remove_marker', timeline: 't1', id: 'r2' })[0]);
  });

  it('Alt+M takes away the marker of the clip chosen, not that of the timeline at the same frame', async () => {
    const { call } = wire(model([marker('r1', 25)], [marker('r2', 15)]));
    choose();
    fireEvent.keyDown(root(), { key: 'm', altKey: true }); await settle();
    expect(applied(call)).toEqual(sent({ op: 'remove_marker', timeline: 't1', clip: 'c1', id: 'r2' }));
  });

  it('Shift+Down and Shift+Up go to the marker after the playhead and to the one before, of the timeline or of a clip', () => {
    const { onSeek } = wire(model([marker('r1', 25), marker('r4', 40)], [marker('r2', 5)]));
    fireEvent.keyDown(root(), { key: 'ArrowDown', shiftKey: true });
    expect(onSeek).toHaveBeenLastCalledWith(40, false);
    fireEvent.keyDown(root(), { key: 'ArrowUp', shiftKey: true });
    expect(onSeek).toHaveBeenLastCalledWith(15, false);
  });
});

describe('a marker that is dragged', () => {
  it('is moved when it is let go, and nothing is sent before', async () => {
    const { call } = wire(model([marker('r1', 25)]), { frame: 0 });
    fireEvent.pointerDown(pin('/r1'), pointer(300)); fireEvent.pointerMove(pin('/r1'), pointer(340));
    expect(mark('/r1').dataset.frame).toBe('35');
    expect(mark('/r1').dataset.dragged).toBe('true');
    expect(applied(call)).toEqual([]);
    fireEvent.pointerUp(pin('/r1'), pointer(340)); await settle();
    expect(applied(call)).toEqual(sent({ op: 'set_marker', timeline: 't1', id: 'r1', at: 35 }));
  });

  it('snaps to what a clip snaps to: the end of a clip two frames away', async () => {
    const { call } = wire(model([marker('r1', 25)]), { frame: 0 });
    // 43 frames later is frame 68, within 8 px of the end of the clip at frame 70.
    drag(pin('/r1'), 43 * 4); await settle();
    expect(applied(call)).toEqual(sent({ op: 'set_marker', timeline: 't1', id: 'r1', at: 70 }));
  });

  it('is not moved onto another marker of its timeline: the timeline says why', async () => {
    const { call } = wire(model([marker('r1', 25), marker('r2', 35)]), { frame: 0 });
    drag(pin('/r1'), 40); await settle();
    expect(applied(call)).toEqual([]);
    expect(screen.getByRole('alert').textContent).toContain('A marker is at this place already');
  });

  it('with Alt, or by the end of its bar, lasts longer or shorter', async () => {
    const { call } = wire(model([marker('r1', 25), marker('r4', 40, { length: 8 })]), { frame: 0 });
    drag(pin('/r1'), 20, { altKey: true }); await settle();
    expect(applied(call)).toEqual(sent({ op: 'set_marker', timeline: 't1', id: 'r1', length: 5 }));
    drag(mark('/r4').querySelector<HTMLElement>('.timeline-marker-end')!, -12); await settle();
    expect(applied(call).at(-1)).toEqual(sent({ op: 'set_marker', timeline: 't1', id: 'r4', length: 5 })[0]);
  });

  it('of a clip stays within what its clip shows, and is sent as a place of its source', async () => {
    const { call } = wire(model([], [marker('r2', 5)]), { frame: 0 });
    drag(pin('c1/r2'), 5 * 4); await settle();
    expect(applied(call)).toEqual(sent({ op: 'set_marker', timeline: 't1', clip: 'c1', id: 'r2', at: 10 }));
    // 25 frames sooner would be before the clip: it stays at the first frame of the clip.
    drag(pin('c1/r2'), -25 * 4); await settle();
    expect(applied(call).at(-1)).toEqual(sent({ op: 'set_marker', timeline: 't1', clip: 'c1', id: 'r2', at: 0 })[0]);
  });

  it('that is only pressed is chosen, and sends nothing', async () => {
    const { call } = wire(model([marker('r1', 25)]));
    fireEvent.pointerDown(pin('/r1'), pointer(300)); fireEvent.pointerMove(pin('/r1'), pointer(301)); fireEvent.pointerUp(pin('/r1'), pointer(301));
    await settle();
    expect(mark('/r1').dataset.chosen).toBe('true');
    expect(applied(call)).toEqual([]);
  });
});

describe('the playhead', () => {
  it('snaps to a marker that it is dragged near, while snapping is on', () => {
    wire(model([marker('r1', 25)]), { frame: 0 });
    const ruler = document.querySelector<HTMLElement>('.timeline-ruler')!;
    const playhead = () => document.querySelector<HTMLElement>('.timeline-playhead')!.style.left;
    // A frame after the marker, which is within 6 px of it at 4 px a frame.
    fireEvent.pointerDown(ruler, pointer(HEADER_WIDTH + 26 * 4));
    expect(playhead()).toBe(`${HEADER_WIDTH + 25 * 4}px`);
    fireEvent.pointerMove(root(), pointer(HEADER_WIDTH + 30 * 4));
    expect(playhead()).toBe(`${HEADER_WIDTH + 30 * 4}px`);
    fireEvent.pointerUp(root(), pointer(HEADER_WIDTH + 30 * 4));
  });
});

describe('the dialog of a marker', () => {
  it('opens by a double click and by Enter, and sends what was changed as one operation', async () => {
    const { call } = wire(model([marker('r1', 25)]));
    fireEvent.doubleClick(pin('/r1'));
    expect(dialog()!.dataset.marker).toBe('/r1');
    fireEvent.change(field('marker-name'), { target: { value: ' Scene 2 ' } });
    fireEvent.change(field('marker-note'), { target: { value: 'Tighten the cut' } });
    fireEvent.click(screen.getByRole('radio', { name: 'Red' }));
    expect(screen.getByRole('radio', { name: 'Red' }).getAttribute('aria-checked')).toBe('true');
    fireEvent.change(field('marker-time'), { target: { value: '00:00:02:00' } });
    fireEvent.change(field('marker-duration'), { target: { value: '12' } });
    fireEvent.click(field('marker-done')); await settle();
    expect(applied(call)).toEqual(sent({ op: 'set_marker', timeline: 't1', id: 'r1', name: 'Scene 2', note: 'Tighten the cut', color: 'red', at: 50, length: 12 }));
    expect(dialog()).toBeNull();
    fireEvent.keyDown(pin('/r1'), { key: 'Enter' });
    expect(dialog()!.dataset.marker).toBe('/r1');
  });

  it('sends nothing where nothing was changed', async () => {
    const { call } = wire(model([marker('r1', 25, { name: 'Scene 2' })]));
    fireEvent.doubleClick(pin('/r1'));
    fireEvent.click(field('marker-done')); await settle();
    expect(applied(call)).toEqual([]);
    expect(dialog()).toBeNull();
  });

  it('has sixteen colours, and gives the one chosen last to the next marker', async () => {
    const { call } = wire(model([marker('r1', 40)]));
    fireEvent.doubleClick(pin('/r1'));
    expect(screen.getAllByRole('radio').map(each => each.getAttribute('aria-label'))).toEqual(['Blue', 'Cyan', 'Green', 'Yellow', 'Red', 'Pink', 'Purple', 'Fuchsia',
      'Rose', 'Lavender', 'Sky', 'Mint', 'Lemon', 'Sand', 'Cocoa', 'Cream']);
    fireEvent.click(screen.getByRole('radio', { name: 'Mint' }));
    fireEvent.click(field('marker-done')); await settle();
    expect(applied(call)).toEqual(sent({ op: 'set_marker', timeline: 't1', id: 'r1', color: 'mint' }));
    fireEvent.keyDown(root(), { key: 'm' }); await settle();
    expect(applied(call).at(-1)).toEqual(sent({ op: 'add_marker', timeline: 't1', marker: { id: '', at: 25, color: 'mint' } })[0]);
  });

  it('says why a marker cannot be where it is asked to be, and stays', async () => {
    const { call } = wire(model([marker('r1', 25), marker('r2', 50)]));
    fireEvent.doubleClick(pin('/r1'));
    fireEvent.change(field('marker-time'), { target: { value: '00:00:02:00' } });
    fireEvent.click(field('marker-done')); await settle();
    expect(dialog()!.querySelector('[role="alert"]')!.textContent).toBe('A marker is at this place already');
    fireEvent.change(field('marker-time'), { target: { value: 'two seconds' } });
    fireEvent.click(field('marker-done')); await settle();
    expect(dialog()!.querySelector('[role="alert"]')!.textContent).toBe('This is not a timecode of this timeline');
    expect(applied(call)).toEqual([]);
  });

  it('says that a marker of a clip cannot be at a frame that its clip does not show', async () => {
    const { call } = wire(model([], [marker('r2', 5)]));
    fireEvent.doubleClick(pin('c1/r2'));
    expect(dialog()!.textContent).toContain('Clip marker · Interview');
    fireEvent.change(field('marker-time'), { target: { value: '00:00:04:00' } });
    fireEvent.click(field('marker-done')); await settle();
    expect(dialog()!.querySelector('[role="alert"]')!.textContent).toBe('The clip does not show this place');
    expect(applied(call)).toEqual([]);
  });

  it('takes the marker away by Remove Marker, as its right-click menu does', async () => {
    const { call } = wire(model([marker('r1', 25), marker('r2', 40)]));
    fireEvent.doubleClick(pin('/r1'));
    fireEvent.click(field('marker-remove')); await settle();
    expect(applied(call)).toEqual(sent({ op: 'remove_marker', timeline: 't1', id: 'r1' }));
    expect(dialog()).toBeNull();
    fireEvent.contextMenu(pin('/r2'), { clientX: 300, clientY: 10 });
    expect(screen.getAllByRole('menuitem').map(each => each.getAttribute('aria-label'))).toEqual(['Modify Marker', 'Remove Marker']);
    fireEvent.click(screen.getByRole('menuitem', { name: 'Remove Marker' })); await settle();
    expect(applied(call).at(-1)).toEqual(sent({ op: 'remove_marker', timeline: 't1', id: 'r2' })[0]);
  });
});

describe('the name of a clip', () => {
  const rename = () => {
    fireEvent.contextMenu(clipOf('c1'), { clientX: 200, clientY: 50 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Rename Clip' }));
  };

  it('is that of its media until it has one of its own, which Rename Clip gives it', async () => {
    const { call } = wire(model());
    expect(clipOf('c1').querySelector('.timeline-clip-name')!.textContent).toBe('Interview');
    rename();
    expect(field('clip-name').value).toBe('Interview');
    expect(field('clip-name-clear').disabled).toBe(true);
    fireEvent.change(field('clip-name'), { target: { value: ' Take 2 ' } });
    fireEvent.click(field('clip-name-done')); await settle();
    expect(applied(call)).toEqual(sent({ op: 'set_clip', timeline: 't1', id: 'c1', name: 'Take 2' }));
    expect(document.querySelector('[data-test="rename-clip"]')).toBeNull();
  });

  it('is shown on the clip, and taken away for the name of its media again', async () => {
    const { call } = wire(model([], [], { name: 'Take 2' }));
    expect(clipOf('c1').querySelector('.timeline-clip-name')!.textContent).toBe('Take 2');
    rename();
    expect(field('clip-name').value).toBe('Take 2');
    fireEvent.click(field('clip-name-clear')); await settle();
    expect(applied(call)).toEqual(sent({ op: 'set_clip', timeline: 't1', id: 'c1', name: null }));
  });

  it('is not sent where it is written as it was, or as the media is named', async () => {
    const { call } = wire(model());
    rename();
    fireEvent.click(field('clip-name-done')); await settle();
    expect(applied(call)).toEqual([]);
  });
});
