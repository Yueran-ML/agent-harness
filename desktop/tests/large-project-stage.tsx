/**
 * What the tests of a large project share to mount its timeline and its media pool, as
 * timeline.perf.test.tsx mounts a timeline: a view 956 px wide, the frames of a scroll run by
 * hand, waveforms that are ready, and a Profiler of React around what is mounted that keeps how
 * long each draw took. The tests that count (large-project.counts.test.tsx) read the DOM of it;
 * those that time (large-project.perf.test.tsx) read the times as well.
 *
 * A test file that uses it begins with `// @vitest-environment jsdom`, and puts back what is
 * stubbed here after each test (`cleanup`, `vi.unstubAllGlobals`, `vi.restoreAllMocks`).
 */
import { Profiler } from 'react';
import { act, fireEvent, render } from '@testing-library/react';
import { vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { Project, Timeline as TimelineModel } from '../src/studio/engine';
import { MediaPool } from '../src/studio/MediaPool';
import { HEADER_WIDTH, scrollWindow, visible } from '../src/studio/timeline/geometry';
import { Timeline } from '../src/studio/timeline/Timeline';
import { likeABrowser } from './mounted';
import { media } from './timeline-fixture';
import { readyBridge } from './timeline-perf-fixture';

/** How wide the view of the timeline is, beside the headers of its tracks, in pixels. */
export const VIEW = 956;

/** The time that a step takes from its event to the end of every draw that follows from it, added to `steps`, in milliseconds. */
export function timed(steps: number[], step: () => void): void {
  const began = performance.now();
  step();
  steps.push(performance.now() - began);
}

/**
 * A timeline mounted as the Edit page mounts it, the playhead at `frame`, at the zoom that a
 * timeline opens at (4 px a frame) and scrolled to its start.
 */
export async function timelineStage(model: TimelineModel, frame = 0) {
  likeABrowser();
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(VIEW + HEADER_WIDTH);
  let pending: FrameRequestCallback | null = null;
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { pending = callback; return 1; });
  vi.stubGlobal('cancelAnimationFrame', () => { pending = null; });
  /** How long React took over each draw after the first, in milliseconds (`actualDuration`); a test empties it to begin again. */
  const draws: number[] = [];
  render(<Profiler id="timeline" onRender={(_id, phase, actual) => { if (phase !== 'mount') draws.push(actual); }}>
    <Timeline timeline={model} media={[media]} bridge={readyBridge()} session={1} revision={0} frame={frame} playing={false} onSeek={vi.fn()} />
  </Profiler>);
  // The waveforms come from the engine at once; they are drawn once they have come.
  await act(async () => { for (let at = 0; at < 5; at++) await new Promise(resolve => setTimeout(resolve, 0)); });
  const root = document.querySelector<HTMLElement>('.timeline')!;
  const scroll = document.querySelector<HTMLElement>('.timeline-scroll')!;
  const scale = () => Number(root.dataset.scale);
  return {
    root, scroll, draws,
    /** The pixels of a frame, as the timeline says them. */
    scale,
    /** The clips in the DOM: `[data-clip]`, one element for each clip drawn (`ClipView`). */
    clips: () => document.querySelectorAll('[data-clip]').length,
    /** The lanes drawn coarsely: `canvas.timeline-coarse`, one canvas for a lane whose clips are too narrow to be elements (`CoarseLane`). */
    coarse: () => document.querySelectorAll('canvas.timeline-coarse').length,
    /** The track rows in the DOM: `[data-track]`, one element for each track drawn (`TrackRow`). */
    rows: () => document.querySelectorAll('[data-track]').length,
    /** Every element of the timeline. */
    nodes: () => root.querySelectorAll('*').length,
    /** The elements of the clips in the DOM: each clip element and every element in it. */
    clipNodes: () => [...document.querySelectorAll('[data-clip]')].reduce((sum, each) => sum + 1 + each.querySelectorAll('*').length, 0),
    /** The clips of the model that lie in the window drawn (`scrollWindow`, `visible`), for a count of the DOM to be read beside. */
    held: () => {
      const { from, to } = scrollWindow(scroll.scrollLeft, VIEW, scale());
      return model.tracks.reduce((sum, track) => sum + (track.kind === 'subtitle' ? 0 : visible(track.clips, from, to).length), 0);
    },
    /** Scroll to `left` pixels, and run the frame that draws it. */
    scrollTo: (left: number) => {
      scroll.scrollLeft = left;
      fireEvent.scroll(scroll);
      act(() => { const drawing = pending; pending = null; drawing?.(0); });
    },
    /** Ctrl with plus or minus: a zoom in by a quarter, or out by a fifth, around the playhead. */
    zoomKey: (direction: 1 | -1) => { fireEvent.keyDown(root, { key: direction > 0 ? '=' : '-', ctrlKey: true }); },
    /** Alt with the wheel, turned as far as multiplies the pixels of a frame by `factor`, around the playhead. */
    zoomBy: (factor: number) => { fireEvent.wheel(scroll, { altKey: true, deltaY: -Math.log(factor) / 0.002 }); },
    /** Shift+Z: the whole timeline fitted to the view. */
    fit: () => { fireEvent.keyDown(root, { key: 'z', shiftKey: true }); },
  };
}

/** No proxy is being made: the same object at every draw. */
const NO_PROXIES = {};

/**
 * The media pool of a project mounted as a page mounts it, as a list, showing the master bin.
 * `opened` is the time from the call that mounts it to its rows being in the DOM, in milliseconds;
 * `draws.mount` what React took over that first draw, and `draws.updates` over each one after.
 */
export function poolStage(project: Project) {
  likeABrowser();
  const draws = { mount: 0, updates: [] as number[] };
  const bridge = { call: vi.fn(async () => ({ ok: true, result: null })), onEvent: () => () => {} } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
  const began = performance.now();
  render(<Profiler id="pool" onRender={(_id, phase, actual) => { if (phase === 'mount') draws.mount += actual; else draws.updates.push(actual); }}>
    <MediaPool media={project.media} bins={project.bins} timelines={project.timelines} proxies={NO_PROXIES} loaded={null}
      bridge={bridge} session={1} onImport={vi.fn()} onLoad={vi.fn()} onMakeAgain={vi.fn()} />
  </Profiler>);
  const opened = performance.now() - began;
  const row = (id: string) => document.querySelector<HTMLElement>(`[data-media="${id}"]`)!;
  return {
    draws, opened,
    /** The rows in the DOM: `[data-test="pool-item"]`, one element for each medium drawn (`Row` of media/Clips.tsx). */
    rows: () => document.querySelectorAll('[data-test="pool-item"]').length,
    /** The rows in the DOM that are chosen. */
    chosen: () => document.querySelectorAll('[data-test="pool-item"][aria-selected="true"]').length,
    /** A click on the row of a medium, which chooses it alone. */
    choose: (id: string) => { fireEvent.click(row(id)); },
    /** Ctrl+A on the row of a medium, which chooses every medium of the bin shown. */
    chooseAll: (from: string) => { fireEvent.keyDown(row(from), { key: 'a', ctrlKey: true }); },
  };
}
