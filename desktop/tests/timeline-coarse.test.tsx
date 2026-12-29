// @vitest-environment jsdom
/**
 * A lane drawn coarsely, on the page: what a press, a rubber band, a double click and the
 * keyboard do where there is no element for a clip, what the lane says of itself, what is painted
 * and in which colours, and that going from one drawing to the other loses neither the choice,
 * nor the keyboard, nor a drag that is under way.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { emptyGrade, type Timeline as TimelineModel } from '../src/studio/engine';
import { HEADER_WIDTH } from '../src/studio/timeline/geometry';
import { aBrowser, COLORS, laneOf, painted, Shown, show, styleReads } from './timeline-coarse-fixture';

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); delete document.documentElement.dataset.theme; });

const WIDTH = 1200;
/** Zoomed out until a clip of ten frames is two and a half pixels wide. */
const FAR = 0.25;
/** V2 with three clips, V1 and A1 with four hundred of ten frames each, one after another. As they are shown: V2, V1, A1, each 72 pixels high under the ruler. */
function film(given: { lockedSound?: boolean } = {}): TimelineModel {
  return {
    id: 't1', name: 'Main', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000, grade: emptyGrade(),
    tracks: [laneOf('v1', 'video', 400, 10), laneOf('v2', 'video', 3, 100, { from: 1000, gap: 100 }), laneOf('a1', 'audio', 400, 10, { locked: given.lockedSound })],
  };
}
const root = () => screen.getByRole('region', { name: 'Timeline' });
const canvas = (track: string) => document.querySelector<HTMLCanvasElement>(`[data-track="${track}"] canvas`);
const clips = (track?: string) => document.querySelectorAll(track ? `[data-track="${track}"] [data-clip]` : '[data-clip]').length;
const scale = () => Number(root().dataset.scale);
/** A pointer over a frame of the timeline, on the row of a track (V2 from 30, V1 from 102, A1 from 174), as far as the timeline is scrolled. */
const over = (frame: number, y: number, extra = {}) => ({ button: 0, clientX: HEADER_WIDTH + frame * scale() - document.querySelector('.timeline-scroll')!.scrollLeft, clientY: y, ...extra });
const V1 = 130;
const A1 = 200;
function mount(timeline = film(), start: { scale: number; left?: number } = { scale: FAR }, given: Partial<Parameters<typeof Shown>[0]> = {}) {
  const browser = aBrowser(WIDTH, 400);
  const onSelection = vi.fn();
  const call = vi.fn<EngineBridge['call']>().mockResolvedValue({ ok: true, result: {} });
  const shown = render(<Shown timeline={timeline} start={start} onSelection={onSelection} call={call} {...given} />);
  return { ...browser, ...shown, onSelection, call };
}
const settle = () => act(async () => { for (let i = 0; i < 8; i++) await Promise.resolve(); });

describe('a lane drawn coarsely', () => {
  it('is one canvas where its clips are many and narrow, and elements where they are few or wide', () => {
    mount();
    expect([canvas('v1') !== null, canvas('a1') !== null, canvas('v2') !== null]).toEqual([true, true, false]);
    expect([clips('v1'), clips('a1'), clips('v2')]).toEqual([0, 0, 3]);
    // The canvas is as wide as the window of frames that is drawn, two views, and as high as the track.
    expect([Number.parseFloat(canvas('v1')!.style.left), canvas('v1')!.style.width, canvas('v1')!.style.height]).toEqual([0, `${3 * WIDTH / 2}px`, '72px']);
    expect(painted(canvas('v1')!).filled.length).toBeGreaterThan(0);
  });

  it('is not drawn so at the zoom that a timeline opens at, nor at any zoom while its lanes have few clips', () => {
    mount(film(), { scale: 4 });
    expect(document.querySelector('canvas')).toBeNull();
    expect(clips('v1')).toBeGreaterThan(0);
    cleanup();
    // Sixty-four clips are as many as a lane has as elements however narrow they are (`COARSE.enterCount`).
    const short: TimelineModel = { ...film(), tracks: [laneOf('v1', 'video', 60, 10), laneOf('a1', 'audio', 64, 10)] };
    mount(short, { scale: 0.0001 });
    expect(document.querySelector('canvas')).toBeNull();
    expect([clips('v1'), clips('a1')]).toEqual([60, 64]);
  });

  it('says in the name of the lane how many clips it has and how many are chosen, and keeps the lane a list', () => {
    mount();
    const lane = screen.getByRole('listbox', { name: 'V1, 400 items' });
    expect(lane.closest('[data-track]')!.getAttribute('data-track')).toBe('v1');
    expect(canvas('v1')!.getAttribute('aria-hidden')).toBe('true');
    fireEvent.pointerDown(canvas('v1')!, over(405, V1)); fireEvent.pointerUp(root(), over(405, V1));
    expect(screen.getByRole('listbox', { name: 'V1, 400 items, 1 selected' })).toBe(lane);
    // A lane drawn as elements is named as it was.
    expect(screen.getByRole('listbox', { name: 'V2' })).not.toBeNull();
  });

  it('chooses the clip under a press by where the press is, with Ctrl and Shift as on an element, and paints it as chosen', () => {
    const { onSelection, call } = mount();
    fireEvent.pointerDown(canvas('v1')!, over(405, V1)); fireEvent.pointerUp(root(), over(405, V1));
    expect(onSelection).toHaveBeenLastCalledWith(['v1_40']);
    expect(painted(canvas('v1')!).filled.filter(each => each.color === COLORS['--clip-chosen']).length).toBeGreaterThan(0);
    expect(painted(canvas('a1')!).filled.some(each => each.color === COLORS['--clip-chosen'])).toBe(false);
    fireEvent.pointerDown(canvas('v1')!, over(455, V1, { ctrlKey: true })); fireEvent.pointerUp(root(), over(455, V1, { ctrlKey: true }));
    expect(onSelection).toHaveBeenLastCalledWith(['v1_40', 'v1_45']);
    fireEvent.pointerDown(canvas('v1')!, over(405, V1, { ctrlKey: true })); fireEvent.pointerUp(root(), over(405, V1, { ctrlKey: true }));
    expect(onSelection).toHaveBeenLastCalledWith(['v1_45']);
    // A plain press makes its clip the one that Shift counts from.
    fireEvent.pointerDown(canvas('v1')!, over(455, V1)); fireEvent.pointerUp(root(), over(455, V1));
    fireEvent.pointerDown(canvas('v1')!, over(475, V1, { shiftKey: true })); fireEvent.pointerUp(root(), over(475, V1, { shiftKey: true }));
    expect(onSelection).toHaveBeenLastCalledWith(['v1_45', 'v1_46', 'v1_47']);
    // A press past the last clip, on none, leaves the choice; nothing was sent to the engine by any of it.
    fireEvent.pointerDown(canvas('v1')!, over(4400, V1)); fireEvent.pointerUp(root(), over(4400, V1));
    expect(onSelection).toHaveBeenLastCalledWith([]);
    expect(call.mock.calls.filter(([method]) => method === 'transaction.apply')).toEqual([]);
  });

  it('does not choose on a locked track, and cuts with the blade where the press is', async () => {
    const { onSelection, call } = mount(film({ lockedSound: true }));
    fireEvent.pointerDown(canvas('a1')!, over(405, A1)); fireEvent.pointerUp(root(), over(405, A1));
    expect(onSelection).toHaveBeenLastCalledWith([]);
    fireEvent.keyDown(root(), { key: 'b' });
    fireEvent.pointerDown(canvas('v1')!, over(404, V1)); fireEvent.pointerUp(root(), over(404, V1));
    await settle();
    expect(call).toHaveBeenLastCalledWith('transaction.apply', { revision: 0, ops: [{ edit: 'blade', timeline: 't1', at: 404, tracks: ['v1'], linked: true }] }, { expectedSession: 1 });
  });

  it('cuts subtitle cues drawn coarsely, with Shift for all tracks and no cut on a locked track', async () => {
    const t = film();
    t.tracks = [{ id: 'S1', kind: 'subtitle', name: 'Captions', language: 'en', enabled: true, locked: false,
      cues: Array.from({ length: 400 }, (_, at) => ({ id: `q${at}`, start: at * 10, length: 10, text: 'Hello' })) }];
    const { call } = mount(t);
    expect(canvas('S1')).not.toBeNull();
    fireEvent.keyDown(root(), { key: 'b' });
    fireEvent.pointerDown(canvas('S1')!, over(404, 60)); fireEvent.pointerUp(root(), over(404, 60));
    await settle();
    expect(call).toHaveBeenLastCalledWith('transaction.apply', { revision: 0, ops: [{ edit: 'blade', timeline: 't1', at: 404, tracks: ['S1'], linked: true }] }, { expectedSession: 1 });
    fireEvent.pointerDown(canvas('S1')!, over(414, 60, { shiftKey: true })); fireEvent.pointerUp(root(), over(414, 60));
    await settle();
    expect(call).toHaveBeenLastCalledWith('transaction.apply', { revision: 0, ops: [{ edit: 'blade', timeline: 't1', at: 414, linked: true }] }, { expectedSession: 1 });
    cleanup();
    t.tracks[0].locked = true;
    const locked = mount(t);
    fireEvent.keyDown(root(), { key: 'b' });
    fireEvent.pointerDown(canvas('S1')!, over(404, 60)); fireEvent.pointerUp(root(), over(404, 60));
    await settle();
    expect(locked.call.mock.calls.filter(([method]) => method === 'transaction.apply')).toEqual([]);
  });

  it('draws a rubber band from a press that is dragged, and chooses the clips that it crosses on the tracks that it crosses', () => {
    const { onSelection, call } = mount();
    fireEvent.pointerDown(canvas('v1')!, over(100, V1));
    expect(document.querySelector('[data-test="rubber-band"]')).toBeNull();
    fireEvent.pointerMove(root(), over(299, A1));
    const band = document.querySelector<HTMLElement>('[data-test="rubber-band"]')!;
    expect([band.style.left, band.style.width, band.style.top, band.style.height]).toEqual([`${HEADER_WIDTH + 25}px`, '49.75px', `${V1}px`, `${A1 - V1}px`]);
    const crossed = [...Array.from({ length: 20 }, (_, at) => `v1_${10 + at}`), ...Array.from({ length: 20 }, (_, at) => `a1_${10 + at}`)];
    expect(onSelection).toHaveBeenLastCalledWith(crossed);
    // Dragged back above V1, onto V2, whose clips lie elsewhere: only V1 is crossed, up to the frame that the band ends before.
    fireEvent.pointerMove(root(), over(120, 60));
    expect(onSelection).toHaveBeenLastCalledWith(['v1_10', 'v1_11']);
    fireEvent.pointerUp(root(), over(120, 60));
    expect(document.querySelector('[data-test="rubber-band"]')).toBeNull();
    expect(onSelection).toHaveBeenLastCalledWith(['v1_10', 'v1_11']);
    expect(call.mock.calls.filter(([method]) => method === 'transaction.apply')).toEqual([]);
  });

  it('adds what a rubber band crosses to what was chosen with Ctrl, and leaves the clips of a locked track', () => {
    const { onSelection } = mount(film({ lockedSound: true }));
    fireEvent.pointerDown(canvas('v1')!, over(5, V1)); fireEvent.pointerUp(root(), over(5, V1));
    fireEvent.pointerDown(canvas('v1')!, over(3000, V1, { ctrlKey: true }));
    fireEvent.pointerMove(root(), over(3015, A1 + 20, { ctrlKey: true }));
    fireEvent.pointerUp(root(), over(3015, A1 + 20, { ctrlKey: true }));
    expect(onSelection).toHaveBeenLastCalledWith(['v1_0', 'v1_300', 'v1_301']);
  });

  it('zooms in on the clip that is double-clicked, until its lane is drawn as elements again, the clip in the middle of the view', () => {
    mount();
    fireEvent.doubleClick(canvas('v1')!, over(405, V1));
    // A third of the view for its ten frames.
    expect(scale()).toBe(40);
    expect(document.querySelector('.timeline-scroll')!.scrollLeft).toBe(405 * 40 - WIDTH / 2);
    expect(canvas('v1')).toBeNull();
    expect(document.querySelector('[data-clip="v1_40"]')).not.toBeNull();
    // A double click where there is no clip does nothing.
    cleanup();
    mount();
    fireEvent.doubleClick(canvas('v1')!, over(4400, V1));
    expect(scale()).toBe(FAR);
  });

  it('outlines and names the clip that the pointer is over, without painting the canvas again', () => {
    mount();
    const lane = canvas('v1')!;
    const before = painted(lane).paintings;
    fireEvent.pointerMove(lane, over(405, V1));
    expect(document.querySelector('[data-coarse-over]')!.getAttribute('data-coarse-over')).toBe('v1_40');
    expect(lane.title).toBe('Interview · 00:00:16:00 – 00:00:16:10');
    fireEvent.pointerMove(lane, over(4400, V1));
    expect(document.querySelector('[data-coarse-over]')).toBeNull();
    fireEvent.pointerMove(lane, over(5, V1)); fireEvent.pointerLeave(lane);
    expect(document.querySelector('[data-coarse-over]')).toBeNull();
    expect(painted(lane).paintings).toBe(before);
  });

  it('paints transitions and the markers of clips as ticks, and has no pin for a marker of a lane drawn so', async () => {
    const marked = film();
    const lane = marked.tracks[0];
    if (lane.kind === 'subtitle') throw new Error('V1 holds clips');
    lane.transitions.push({ id: 'x1', left: 'v1_19', right: 'v1_20', length: 4, kind: 'dissolve', align: 'center' });
    lane.clips[30] = { ...lane.clips[30], markers: [{ id: 'k1', at: 0, length: 0, color: 'blue', name: '', note: '' }] };
    mount(marked);
    const filled = painted(canvas('v1')!).filled;
    // The cut at frame 200 is at pixel 50; the marker, at the first frame of its clip, at pixel 75.
    expect(filled.filter(each => each.color === COLORS['--clip-mark'])).toEqual([{ x: 49, y: 31, wide: 2, high: 10, color: 'mark', alpha: 1 }]);
    expect(filled.filter(each => each.color === '#3b82f6')).toEqual([{ x: 74, y: 0, wide: 3, high: 6, color: '#3b82f6', alpha: 1 }]);
    expect(document.querySelector('[data-transition]')).toBeNull();
    expect(document.querySelector('[data-marker][data-owner="clip"]')).toBeNull();
    // Zoomed in, where the lane holds few enough clips wide enough to be elements, they are a pin and an element again: at 8
    // pixels a frame, the cut at frame 200 at the left of the view and the marker of frame 300 inside it.
    await show({ scale: 8, left: 1600 });
    expect(document.querySelector('[data-marker][data-owner="clip"]')!.getAttribute('data-frame')).toBe('300');
    expect(document.querySelector('[data-transition="x1"]')).not.toBeNull();
  });

  it('paints each kind in the colours that the styles of the timeline name, read once and again when the theme changes', async () => {
    mount();
    // A clip of two and a half pixels is three wide, a block with an edge, or two, a line in the colour of its edge.
    expect(new Set(painted(canvas('v1')!).filled.map(each => each.color))).toEqual(new Set(['video-edge', 'video']));
    expect(new Set(painted(canvas('a1')!).filled.map(each => each.color))).toEqual(new Set(['audio-edge', 'audio']));
    // Scrolled and chosen in, painted many times over: the styles were read the once.
    await show({ left: 300 }); await show({ left: 900 });
    fireEvent.pointerDown(canvas('v1')!, over(405, V1)); fireEvent.pointerUp(root(), over(405, V1));
    expect(styleReads.count).toBe(1);
    COLORS['--clip-video-edge'] = 'video-edge-by-day';
    try {
      document.documentElement.dataset.theme = 'moonwhite';
      await settle();
      expect(styleReads.count).toBe(2);
      expect(painted(canvas('v1')!).filled.some(each => each.color === 'video-edge-by-day')).toBe(true);
    } finally { COLORS['--clip-video-edge'] = 'video-edge'; }
  });
});

describe('the keyboard on a timeline whose lanes are drawn coarsely', () => {
  it('moves the choice from clip to clip with Ctrl and the arrow keys, says the clip, and has it in the list for what reads the page aloud', () => {
    const { onSelection } = mount();
    const said = () => document.querySelector('[data-test="timeline-said"]')!.textContent;
    expect(said()).toBe('');
    // No clip is chosen: the first key takes the clip under the playhead, on the first track that has one there.
    fireEvent.keyDown(root(), { key: 'ArrowRight', ctrlKey: true });
    expect(onSelection).toHaveBeenLastCalledWith(['v1_0']);
    fireEvent.keyDown(root(), { key: 'ArrowRight', ctrlKey: true });
    fireEvent.keyDown(root(), { key: 'ArrowRight', ctrlKey: true, repeat: true });
    expect(onSelection).toHaveBeenLastCalledWith(['v1_2']);
    expect(said()).toBe('V1: Interview · 00:00:00:20 – 00:00:01:05');
    const option = document.querySelector('[data-coarse-active]')!;
    expect([option.getAttribute('data-coarse-active'), option.getAttribute('role'), option.getAttribute('aria-selected'), option.textContent]).toEqual(
      ['v1_2', 'option', 'true', 'Interview · 00:00:00:20 – 00:00:01:05']);
    expect(option.closest('[role="listbox"]')!.getAttribute('aria-label')).toBe('V1, 400 items, 1 selected');
    // Down to the track of sound, to the clip that lies where this one begins; up again, and up to V2, to its nearest clip.
    fireEvent.keyDown(root(), { key: 'ArrowDown', ctrlKey: true });
    expect(onSelection).toHaveBeenLastCalledWith(['a1_2']);
    expect(said()).toBe('A1: Interview · 00:00:00:20 – 00:00:01:05');
    fireEvent.keyDown(root(), { key: 'ArrowUp', ctrlKey: true });
    fireEvent.keyDown(root(), { key: 'ArrowLeft', ctrlKey: true });
    expect(onSelection).toHaveBeenLastCalledWith(['v1_1']);
    fireEvent.keyDown(root(), { key: 'ArrowUp', ctrlKey: true });
    expect(onSelection).toHaveBeenLastCalledWith(['v2_0']);
    // V2 is drawn as elements: the clip is chosen there as a press chooses it.
    expect(document.querySelector('[data-clip="v2_0"]')!.getAttribute('aria-selected')).toBe('true');
    expect(document.querySelector('[data-coarse-active]')).toBeNull();
  });

  it('brings the clip that it goes to into view', () => {
    mount(film(), { scale: FAR, left: 0 });
    fireEvent.pointerDown(canvas('v1')!, over(3990, V1)); fireEvent.pointerUp(root(), over(3990, V1));
    // The view is 1200 pixels of the 1000 that the clips take: all is in view, and nothing scrolls.
    fireEvent.keyDown(root(), { key: 'ArrowLeft', ctrlKey: true });
    expect(document.querySelector('.timeline-scroll')!.scrollLeft).toBe(0);
    cleanup();
    const { onSelection } = mount(film(), { scale: 4 });
    fireEvent.keyDown(root(), { key: 'ArrowRight', ctrlKey: true });
    for (let at = 0; at < 60; at++) fireEvent.keyDown(root(), { key: 'ArrowRight', ctrlKey: true });
    expect(onSelection).toHaveBeenLastCalledWith(['v1_60']);
    // Clip 60 lies from pixel 2400 to 2440: the view of 1200 pixels has it in its middle.
    expect(document.querySelector('.timeline-scroll')!.scrollLeft).toBe(2420 - WIDTH / 2);
    expect(document.querySelector('[data-clip="v1_60"]')!.getAttribute('aria-selected')).toBe('true');
  });
});

describe('going from one drawing to the other', () => {
  it('keeps the choice, and the keyboard on the timeline where it was in a clip that is no longer an element', async () => {
    const { onSelection } = mount(film(), { scale: 4 }, { drawClip: ({ clip }) => <button type="button" data-inside={clip.id}>in</button> });
    fireEvent.pointerDown(document.querySelector('[data-clip="v1_3"]')!, over(35, V1)); fireEvent.pointerUp(root(), over(35, V1));
    expect(onSelection).toHaveBeenLastCalledWith(['v1_3']);
    const inside = document.querySelector<HTMLElement>('[data-inside="v1_5"]')!;
    inside.focus();
    expect(document.activeElement).toBe(inside);
    const calls = onSelection.mock.calls.length;
    await show({ scale: FAR });
    expect(canvas('v1')).not.toBeNull();
    expect(document.activeElement).toBe(root());
    expect(painted(canvas('v1')!).filled.some(each => each.color === COLORS['--clip-chosen'])).toBe(true);
    await show({ scale: 4 });
    expect(document.querySelector('[data-clip="v1_3"]')!.getAttribute('aria-selected')).toBe('true');
    // The choice was never told as another.
    expect(onSelection.mock.calls.length).toBe(calls);
  });

  it('leaves the lane of a clip that is being dragged as it is until the clip is let go, and the drag ends as it would have', async () => {
    const { call, onSelection } = mount(film(), { scale: 4 });
    fireEvent.pointerDown(document.querySelector('[data-clip="v1_3"]')!, over(35, V1));
    fireEvent.pointerMove(root(), over(47, V1));
    expect(document.querySelector('[data-preview="v1_3"]')).not.toBeNull();
    // Alt and the wheel zoom far out while the clip is held: the other lane goes coarse, this one waits.
    fireEvent.wheel(document.querySelector('.timeline-scroll')!, { altKey: true, deltaY: 1500 });
    expect(scale()).toBeLessThan(0.3);
    expect([canvas('v1') !== null, canvas('a1') !== null]).toEqual([false, true]);
    expect(document.querySelector('[data-clip="v1_3"]')).not.toBeNull();
    expect(document.querySelector('[data-preview="v1_3"]')).not.toBeNull();
    fireEvent.pointerUp(root(), over(2000, V1)); await settle();
    const sent = call.mock.calls.filter(([method]) => method === 'transaction.apply');
    expect(sent).toHaveLength(1);
    expect(sent[0][1]).toMatchObject({ revision: 0, ops: [{ edit: 'move', timeline: 't1', clips: ['v1_3'] }] });
    // Let go, the lane is drawn as the zoom asks, and the clip is chosen still.
    expect(canvas('v1')).not.toBeNull();
    expect(clips('v1')).toBe(0);
    expect(onSelection).toHaveBeenLastCalledWith(['v1_3']);
    expect(document.activeElement).toBe(root());
  });

  it('goes on with a rubber band while its lane comes back to elements under it', () => {
    const { onSelection } = mount();
    fireEvent.pointerDown(canvas('v1')!, over(100, V1));
    fireEvent.pointerMove(root(), over(145, V1 + 10));
    expect(onSelection).toHaveBeenLastCalledWith(['v1_10', 'v1_11', 'v1_12', 'v1_13', 'v1_14']);
    // Zoomed in under the band: the lane that is pressed stays a canvas until the pointer is let go.
    fireEvent.wheel(document.querySelector('.timeline-scroll')!, { altKey: true, deltaY: -2000 });
    expect(scale()).toBeGreaterThan(8);
    expect(canvas('v1')).not.toBeNull();
    expect(document.querySelector('[data-test="rubber-band"]')).not.toBeNull();
    fireEvent.pointerMove(root(), over(165, V1 + 10));
    expect(onSelection).toHaveBeenLastCalledWith(['v1_10', 'v1_11', 'v1_12', 'v1_13', 'v1_14', 'v1_15', 'v1_16']);
    fireEvent.pointerUp(root(), over(165, V1 + 10));
    expect(canvas('v1')).toBeNull();
    expect(document.querySelector('[data-clip="v1_12"]')!.getAttribute('aria-selected')).toBe('true');
  });

  it('does not go back and forth at a step of zoom: a lane that went coarse a step out stays so a step in', async () => {
    // Clips of ten frames in a window of 1800 pixels: at 3 pixels a frame, sixty of thirty pixels each; a step out, seventy-five of twenty-four.
    mount(film(), { scale: 3 });
    expect(canvas('v1')).toBeNull();
    await show({ scale: 3 * 0.8 });
    expect(canvas('v1')).not.toBeNull();
    await show({ scale: 3 });
    expect(canvas('v1')).not.toBeNull();
    // Forty of forty-five pixels: fewer than forty-eight, it comes back.
    await show({ scale: 4.5 });
    expect(canvas('v1')).toBeNull();
  });
});
