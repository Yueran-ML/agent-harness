// @vitest-environment jsdom
/**
 * A timeline as long as a film, on the page. What is counted here does not depend on how busy
 * the machine is: how many clips are elements at each zoom, from the zoom that a timeline opens
 * at to the whole film in view, and how many tracks are drawn of thirty-two and of sixty; that
 * the tracks left out leave their room; and that a clip dragged to the edge of the tracks scrolls
 * them and is put on a track that was not drawn when the drag began. How long the drawing takes
 * is timed apart, in timeline.perf.test.tsx.
 */
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { emptyGrade, type Timeline as TimelineModel } from '../src/studio/engine';
import { COARSE } from '../src/studio/timeline/coarse';
import { duration, fitZoom, HEADER_WIDTH, RULER_HEIGHT } from '../src/studio/timeline/geometry';
import { TRACK_OVERSCAN, TRACK_STEP } from '../src/studio/timeline/useTrackWindow';
import { aBrowser, laneOf, Shown, show } from './timeline-coarse-fixture';
import { FILM_L, FILM_XL, filmTimeline, type FilmShape } from './timeline-perf-fixture';

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const WIDTH = 1200;
const HEIGHT = 700;
const ROW = 72;
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const root = () => screen.getByRole('region', { name: 'Timeline' });
/** The room that the tracks drawn and the gaps between them take, in pixels. */
const room = () => all('.timeline-track, .timeline-track-gap').reduce((sum, each) => sum + Number.parseFloat(each.style.height), 0);
/** The most tracks that a view of `height` pixels has drawn, where every track is `ROW` high: those in view, a step, and the reach above and below. */
const mostRows = (height: number) => Math.ceil((height + TRACK_STEP + 2 * TRACK_OVERSCAN) / ROW) + 1;

describe.each<[string, FilmShape, number]>([['a feature film of 8000 clips on 32 tracks', FILM_L, 32], ['the largest, 20 000 clips on 60 tracks', FILM_XL, 60]])('%s', (_name, shape, clipTracks) => {
  it('has no more clips as elements than the budget of its lanes and only the tracks in view, from the zoom it opens at to the whole film', async () => {
    aBrowser(WIDTH, HEIGHT);
    const film: TimelineModel = { ...filmTimeline(shape), markers: [{ id: 'm1', at: 100, length: 0, color: 'red', name: '', note: '' }] };
    const tracks = clipTracks + 1;
    render(<Shown timeline={film} start={{ scale: 4 }} />);
    const whole = fitZoom(duration(film), WIDTH);
    const lowest = RULER_HEIGHT + tracks * ROW - HEIGHT;
    for (const scale of [4, 0.25, 0.05, whole]) for (const part of [0, 1]) for (const top of [0, lowest]) {
      const left = Math.round(Math.max(0, duration(film) * scale - WIDTH) * part);
      await show({ scale, left, top });
      const where = `at ${scale} pixels a frame, scrolled to ${left} across and ${top} down`;
      expect(all('[data-clip], [data-cue]').length, where).toBeLessThanOrEqual(COARSE.budget);
      // Of the tracks, those in view and a little beyond; the rest leave their room, so that the content is as high as it was.
      const drawn = all('[data-track]');
      expect(drawn.length, where).toBeGreaterThan(HEIGHT / ROW - 1);
      expect(drawn.length, where).toBeLessThanOrEqual(mostRows(HEIGHT));
      expect(room(), where).toBe(tracks * ROW);
      expect(drawn.some(each => each.dataset.track === (top === 0 ? 's0' : `a${shape.audio - 1}`)), where).toBe(true);
      // The ruler, the playhead and the markers of the timeline are there wherever the tracks are scrolled to.
      expect([all('.timeline-ruler').length, all('.timeline-playhead').length, all('[data-marker][data-owner="timeline"]').length], where).toEqual([1, 1, left === 0 ? 1 : 0]);
      // A lane with more clips in the window than a lane may have as elements is a canvas.
      for (const row of drawn) {
        const elements = row.querySelectorAll('[data-clip], [data-cue]').length;
        expect(row.querySelectorAll('canvas').length, `${where}, ${row.dataset.track}`).toBe(row.querySelector('.timeline-lane[data-coarse]') ? 1 : 0);
        if (row.querySelector('canvas')) expect(elements, `${where}, ${row.dataset.track}`).toBe(0);
      }
      if (scale === 4) expect(all('canvas'), where).toEqual([]);
    }
    // The whole film in view: the subtitles are one canvas, and so is each of the tracks that hold most of the film, around the
    // first track of picture and the first of sound; a dozen canvases, not thousands of elements.
    await show({ scale: whole, left: 0, top: 0 });
    expect(all('[data-track="s0"] canvas')).toHaveLength(1);
    expect(all('[data-track="s0"] [data-cue]')).toHaveLength(0);
    await show({ top: RULER_HEIGHT + shape.video * ROW - 200 });
    expect(all('[data-track="v0"] canvas')).toHaveLength(1);
    expect(all('[data-track="a0"] canvas')).toHaveLength(1);
    expect(all('canvas').length).toBeGreaterThan(10);
    expect(root().dataset.scale).toBe(String(whole));
  });
});

describe('the window of tracks', () => {
  /** Thirty tracks of sound, each with three clips of a hundred frames. As they are shown: A0 from 30 pixels down, each 72 high. */
  const tall = (): TimelineModel => ({
    id: 't1', name: 'Main', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000, grade: emptyGrade(),
    tracks: Array.from({ length: 30 }, (_, at) => laneOf(`a${at}`, 'audio', 3, 100)),
  });
  const rows = () => all('[data-track]').map(each => each.dataset.track);
  const gaps = () => all('.timeline-track-gap').map(each => each.style.height);

  it('draws the tracks in view and a little beyond, and leaves the room of the others, whatever their heights', async () => {
    aBrowser(WIDTH, 400);
    render(<Shown timeline={tall()} start={{ scale: 4, heights: { a0: 200, a20: 40 } }} />);
    // A0 is 200 high: the tracks down to 640 pixels are A0 to A6.
    expect(rows()).toEqual(['a0', 'a1', 'a2', 'a3', 'a4', 'a5', 'a6']);
    const whole = 200 + 40 + 28 * ROW;
    expect(room()).toBe(whole);
    expect(gaps()).toHaveLength(1);
    // Scrolled within a step, nothing is drawn again: the same rows, the same elements.
    const first = document.querySelector('[data-track="a3"]');
    await show({ top: 90 });
    expect(rows()).toEqual(['a0', 'a1', 'a2', 'a3', 'a4', 'a5', 'a6']);
    expect(document.querySelector('[data-track="a3"]')).toBe(first);
    await show({ top: 1000 });
    expect(rows()[0]).toBe('a9');
    expect(rows()).toContain('a20');
    expect(document.querySelector<HTMLElement>('[data-track="a20"]')!.style.height).toBe('40px');
    expect(gaps()).toHaveLength(2);
    expect(room()).toBe(whole);
    await show({ top: whole + RULER_HEIGHT - 400 });
    expect(rows().at(-1)).toBe('a29');
    expect(gaps()).toHaveLength(1);
    expect(room()).toBe(whole);
  });

  it('sizes every track of the part under the pointer with Shift and the wheel, those that are not drawn too', async () => {
    aBrowser(WIDTH, 400);
    render(<Shown timeline={tall()} start={{ scale: 4 }} />);
    fireEvent.wheel(document.querySelector('[data-track="a0"] .timeline-lane')!, { shiftKey: true, deltaY: -100 });
    expect(room()).toBe(30 * 80);
    await show({ top: 1500 });
    expect(document.querySelector<HTMLElement>('[data-track="a25"]')!.style.height).toBe('80px');
  });

  it('keeps the track that the keyboard is in while it is scrolled out of view, so that the keyboard is not left nowhere', async () => {
    aBrowser(WIDTH, 400);
    render(<Shown timeline={tall()} start={{ scale: 4 }} />);
    const lock = screen.getByRole('button', { name: 'Lock: A0' });
    lock.focus();
    await show({ top: 1500 });
    expect(document.activeElement).toBe(lock);
    expect(rows()[0]).toBe('a0');
    expect(rows()).not.toContain('a5');
    expect(gaps()).toHaveLength(2);
    expect(room()).toBe(30 * ROW);
    lock.blur();
    await show({ top: 1600 });
    expect(rows()).not.toContain('a0');
  });

  it('scrolls the tracks under a clip dragged to their edge, and puts it on a track that was not drawn when the drag began', async () => {
    const { draw } = aBrowser(WIDTH, 400, RULER_HEIGHT + 30 * ROW);
    const call = vi.fn<EngineBridge['call']>().mockResolvedValue({ ok: true, result: {} });
    render(<Shown timeline={tall()} start={{ scale: 4 }} call={call} />);
    const scroll = document.querySelector<HTMLElement>('.timeline-scroll')!;
    expect(rows()).toEqual(['a0', 'a1', 'a2', 'a3', 'a4', 'a5', 'a6', 'a7', 'a8']);
    const x = HEADER_WIDTH + 50 * 4;
    fireEvent.pointerDown(document.querySelector('[data-clip="a0_0"]')!, { button: 0, clientX: x, clientY: 60 });
    // Five pixels from the lower edge: the clip is over A5, and the tracks begin to scroll.
    fireEvent.pointerMove(root(), { clientX: x, clientY: 395 });
    const preview = () => document.querySelector<HTMLElement>('[data-preview="a0_0"]')!.style.top;
    expect(preview()).toBe(`${RULER_HEIGHT + 5 * ROW + 4}px`);
    for (let at = 0; at < 60; at++) draw();
    expect(scroll.scrollTop).toBe(960);
    // The track of the clip that is held stays; those between it and the view are a gap; the view has tracks that were not drawn.
    expect(rows()).toEqual(['a0', 'a10', 'a11', 'a12', 'a13', 'a14', 'a15', 'a16', 'a17', 'a18', 'a19', 'a20', 'a21']);
    expect(gaps()).toEqual([`${9 * ROW}px`, `${8 * ROW}px`]);
    // The pointer has not moved, and the tracks have: it is over A18 now.
    expect(preview()).toBe(`${RULER_HEIGHT + 18 * ROW + 4}px`);
    // Away from the edge, the scrolling stops.
    fireEvent.pointerMove(root(), { clientX: x, clientY: 200 });
    for (let at = 0; at < 5; at++) draw();
    expect(scroll.scrollTop).toBe(960);
    expect(preview()).toBe(`${RULER_HEIGHT + 15 * ROW + 4}px`);
    fireEvent.pointerUp(root(), { clientX: x, clientY: 200 });
    await show({});
    expect(call.mock.calls.filter(([method]) => method === 'transaction.apply')).toEqual(
      [['transaction.apply', { revision: 0, ops: [{ edit: 'move', timeline: 't1', delta: 0, linked: true, clips: ['a0_0'], to_track: 'a15', overwrite: true }] }, { expectedSession: 1 }]]);
    // Let go, its track is no longer held.
    expect(rows()).not.toContain('a0');
  });

  it('does not scroll under a drag where there is nothing further that way', () => {
    const { draw } = aBrowser(WIDTH, 400, RULER_HEIGHT + 30 * ROW);
    render(<Shown timeline={tall()} start={{ scale: 4 }} />);
    const scroll = document.querySelector<HTMLElement>('.timeline-scroll')!;
    const x = HEADER_WIDTH + 50 * 4;
    fireEvent.pointerDown(document.querySelector('[data-clip="a1_0"]')!, { button: 0, clientX: x, clientY: 110 });
    // At the upper edge of tracks that are scrolled to their top.
    fireEvent.pointerMove(root(), { clientX: x, clientY: 40 });
    for (let at = 0; at < 5; at++) draw();
    expect(scroll.scrollTop).toBe(0);
    fireEvent.pointerUp(root(), { clientX: x, clientY: 40 });
  });
});
