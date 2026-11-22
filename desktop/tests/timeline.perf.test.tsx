// @vitest-environment jsdom
/**
 * How long React takes to draw a timeline of a thousand clips (six video tracks and four of sound
 * whose waveforms are ready) as it scrolls by 250 px at a time and zooms in and out: the 95th
 * percentile of all the draws is held below a frame of 60 Hz (16 ms). One round goes first that is
 * not timed, for the code to be compiled as it is when the page has been used a while.
 *
 * This file runs in the project of performance tests, alone in one process after the others (see
 * vitest.config.ts). What is drawn again, and what not, is counted in timeline-renders.test.tsx.
 */
import { Profiler } from 'react';
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Timeline } from '../src/studio/timeline/Timeline';
import { media } from './timeline-fixture';
import { COARSE } from '../src/studio/timeline/coarse';
import { bigTimeline, filmTimeline, readyBridge, spread } from './timeline-perf-fixture';
import { likeABrowser } from './mounted';

afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.restoreAllMocks(); });

describe('a thousand-clip timeline', () => {
  it('draws a scroll or a zoom in less than a frame of 60 Hz at the 95th percentile', async () => {
    likeABrowser();
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(956 + 156);
    let pending: FrameRequestCallback | null = null;
    vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { pending = callback; return 1; });
    vi.stubGlobal('cancelAnimationFrame', () => { pending = null; });
    const times: number[] = [];
    let timing = false;
    render(<Profiler id="timeline" onRender={(_id, phase, actual) => { if (timing && phase !== 'mount') times.push(actual); }}>
      <Timeline timeline={bigTimeline()} media={[media]} bridge={readyBridge()} session={1} revision={0} frame={0} playing={false} onSeek={vi.fn()} />
    </Profiler>);
    // The waveforms come from the engine at once; they are drawn once they have come.
    await act(async () => { for (let at = 0; at < 5; at++) await new Promise(resolve => setTimeout(resolve, 0)); });
    const scroll = document.querySelector<HTMLElement>('.timeline-scroll')!;
    const root = document.querySelector<HTMLElement>('.timeline')!;
    for (let round = 0; round < 4; round++) {
      timing = round > 0;
      for (let step = 1; step <= 60; step++) {
        scroll.scrollLeft = (round * 60 + step) * 250;
        fireEvent.scroll(scroll);
        act(() => { const frame = pending; pending = null; frame?.(0); });
        if (step % 10 === 0) fireEvent.keyDown(root, { key: step % 20 === 0 ? '-' : '=', ctrlKey: true });
        expect(document.querySelectorAll('[data-clip]').length).toBeLessThanOrEqual(60);
      }
    }
    expect(times.length).toBeGreaterThanOrEqual(180);
    const { p50, p95, max } = spread(times);
    if (process.env.COLUMBINA_PERF) console.info(`timeline perf: ${times.length} draws, p50 ${p50.toFixed(2)} ms, p95 ${p95.toFixed(2)} ms, max ${max.toFixed(2)} ms`);
    expect(p95).toBeLessThan(16);
  });
});

/**
 * A feature film: 8000 clips on 32 tracks, two and a half hours (`filmTimeline`). It is scrolled
 * across and down and zoomed in and out around the zoom at which the whole film is in view, where
 * every lane that holds the film is one canvas (the canvases of the tests paint nothing: what is
 * timed is what React does, as above).
 *
 * The aim is the same frame of 60 Hz at the 95th percentile, and half of the draws take 3 ms. The
 * slowest are the zooms at which lanes go from a canvas to elements or back: up to six hundred
 * clips came into the DOM of the tests at once, which took 59 to 73 ms at the 95th percentile in
 * the three runs of 2026-11-21 (`FILM_TODAY_MS`). The lanes now have no more than `COARSE.budget`
 * (240) elements between them, of a lighter clip, so the time is expected lower; until a run says
 * by how much, the bound stays what was measured then. What is held is three times that, as a time is
 * held only loosely where the machine may be busy with something else: a draw that has become
 * several times slower is caught, and the number itself is read with COLUMBINA_PERF on a machine
 * at rest. What does not depend on the machine is held exactly: never more clips as elements than
 * the budget (and counted at more zooms in timeline-large.test.tsx).
 */
const FILM_TODAY_MS = 75;
describe('a timeline as long as a film', () => {
  it('draws a scroll or a zoom with the whole film in view within three times what was counted of it at the 95th percentile, and never more clips as elements than the budget', async () => {
    likeABrowser();
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1200 + 156);
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(700);
    const brush = { fillStyle: '', globalAlpha: 1, clearRect() {}, fillRect() {} };
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(brush as unknown as CanvasRenderingContext2D);
    let pending: FrameRequestCallback | null = null;
    vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { pending = callback; return 1; });
    vi.stubGlobal('cancelAnimationFrame', () => { pending = null; });
    const times: number[] = [];
    let timing = false;
    render(<Profiler id="timeline" onRender={(_id, phase, actual) => { if (timing && phase !== 'mount') times.push(actual); }}>
      <Timeline timeline={filmTimeline()} media={[media]} bridge={readyBridge()} session={1} revision={0} frame={0} playing={false} onSeek={vi.fn()} />
    </Profiler>);
    await act(async () => { for (let at = 0; at < 5; at++) await new Promise(resolve => setTimeout(resolve, 0)); });
    const scroll = document.querySelector<HTMLElement>('.timeline-scroll')!;
    const root = document.querySelector<HTMLElement>('.timeline')!;
    // Shift+Z: the whole film in view.
    fireEvent.keyDown(root, { key: 'z', shiftKey: true });
    expect(document.querySelectorAll('canvas').length).toBeGreaterThan(5);
    for (let round = 0; round < 4; round++) {
      timing = round > 0;
      for (let step = 1; step <= 60; step++) {
        // Down the tracks and back, a row and a half at a time; across as far as the zoom leaves room.
        scroll.scrollTop = (step % 20) * 108;
        scroll.scrollLeft = (step % 7) * 250;
        fireEvent.scroll(scroll);
        act(() => { const frame = pending; pending = null; frame?.(0); });
        // In by a step, out by two and in again, around the zoom that shows the whole film.
        if (step % 5 === 0) fireEvent.keyDown(root, { key: step % 20 < 10 ? '=' : '-', ctrlKey: true });
        expect(document.querySelectorAll('[data-clip], [data-cue]').length).toBeLessThanOrEqual(COARSE.budget);
        expect(document.querySelectorAll('[data-track]').length).toBeLessThanOrEqual(17);
      }
    }
    expect(times.length).toBeGreaterThanOrEqual(180);
    const { p50, p95, max } = spread(times);
    if (process.env.COLUMBINA_PERF) console.info(`film timeline perf: ${times.length} draws, p50 ${p50.toFixed(2)} ms, p95 ${p95.toFixed(2)} ms, max ${max.toFixed(2)} ms`);
    expect(p95, `the 95th percentile of ${times.length} draws is ${p95.toFixed(2)} ms`).toBeLessThan(FILM_TODAY_MS * 3);
  }, 120_000);
});
