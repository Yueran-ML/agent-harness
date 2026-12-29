// @vitest-environment jsdom
/**
 * How long React takes over the main timeline of the benchmark project L (a film of 8000 clips,
 * 216000 frames) as it scrolls and zooms, at the zoom that a timeline opens at, with half an hour
 * in its window and with the whole film in view; and how long a media pool of 5000 media takes to
 * open, to choose one medium and to choose them all. Timed as timeline.perf.test.tsx times a
 * thousand clips: a Profiler of React says what each draw took (`actualDuration`), and the 95th
 * percentile of the draws is what is held. Beside it the time of each step is taken from its event
 * to the end of every draw that follows, which has what the DOM of the tests takes to be changed.
 *
 * TARGET_MS records the interactive targets. The thresholds below catch regressions in the
 * jsdom benchmark, whose rendering costs differ from those of the app. Calibrate on a quiet
 * machine with three separate runs of this file and record each JSON result.
 *
 * The perf project runs serially (see vitest.config.ts). For exact DOM budgets see
 * large-project.counts.test.tsx.
 */
import { cleanup } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { poolStage, timed, timelineStage, VIEW } from './large-project-stage';
import { bigPool, bigTimeline, L_MEDIA, L_TIMELINE, spread } from './timeline-perf-fixture';

afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.restoreAllMocks(); });

/** The times that phase 6 aims at on the project L, in milliseconds: written beside what is measured, and not yet held. */
const TARGET_MS = {
  /** A draw of a scroll or a zoom of the timeline at any zoom, at the 95th percentile: a frame of 60 Hz. P6 (timeline: coarse drawing at low zoom, windowing of tracks). */
  draw: 16,
  /** A bin of 5000 media, open. P5 (media pool: windowing, selection set, search). */
  poolOpen: 200,
  /** All the media of the pool chosen. P5. */
  chooseAll: 100,
} as const;

/**
 * Windows 11, Core i9-13980HX, Node 24.14.0, 2026-12-13.
 * Host CPU before each run was 16.2%, 22.8%, 20.2% respectively.
 * Run vitest run --project perf --maxWorkers=1 tests/large-project.perf.test.tsx three times.
 * Median of the three readings in ms. Render times use p95, bin opening uses p50 across
 * its three mounts, and the fit and selection actions use elapsed time.
 */
const BASELINE_MS = {
  drawAtUsualZoom: 28.49, // 28.49, 34.33, 27.17
  drawAtHalfAnHour: 82.2, // 82.2, 122.84, 70.32
  drawOfWholeFilm: 13.72, // 19, 13.72, 13.23
  arriveAtWholeFilm: 30.25, // 30.25, 24.81, 40.21
  poolOpen: 64.86, // 72.08, 56.31, 64.86
  chooseOne: 22.78, // 23.97, 15.3, 22.78
  chooseAll: 24.72, // 32.43, 19.22, 24.72
} as const;

// Each cap is five times the median from the first calibration, before the row and gain-line optimizations.
const SLACK = 5;
const ceiling = (baseline: number, previous: number) => Math.min(previous, baseline * SLACK);

/** Per-test timeout for shared runners. Each metric has its own stricter limit. */
const LONG = 600_000;
/** The frame in the middle of the film. */
const MIDDLE = L_TIMELINE.frames / 2;
const ms = (value: number) => Math.round(value * 100) / 100;
/** The spread of a list of times, to a hundredth of a millisecond, each number named with `prefix` before it. */
function spreadOf(prefix: string, times: readonly number[]): Record<string, number> {
  const { p50, p95, max } = spread(times);
  return { [`${prefix}count`]: times.length, [`${prefix}p50`]: ms(p50), [`${prefix}p95`]: ms(p95), [`${prefix}max`]: ms(max) };
}

describe('the timeline of a film of 8000 clips', () => {
  it('draws a scroll or a zoom at its usual zoom within the time counted of it, at the 95th percentile', async () => {
    const stage = await timelineStage(bigTimeline(L_TIMELINE));
    const steps: number[] = [];
    let clips = 0;
    // As the thousand-clip timeline is timed: 250 px at a time, a zoom in or out at every tenth step; the first round is not timed.
    for (let round = 0; round < 4; round++) {
      if (round === 1) { stage.draws.length = 0; steps.length = 0; }
      for (let step = 1; step <= 60; step++) {
        timed(steps, () => stage.scrollTo((round * 60 + step) * 250));
        if (step % 10 === 0) timed(steps, () => stage.zoomKey(step % 20 === 0 ? -1 : 1));
        clips = Math.max(clips, stage.clips());
      }
    }
    expect(stage.draws.length).toBeGreaterThanOrEqual(180);
    const { p95 } = spread(stage.draws);
    console.log(JSON.stringify({ name: 'L timeline: scroll and zoom at the usual zoom', ...spreadOf('', stage.draws), ...spreadOf('step_', steps),
      clips, nodes: stage.nodes(), target_p95: TARGET_MS.draw }));
    expect(clips).toBeGreaterThan(0);
    expect(p95, `the 95th percentile of ${stage.draws.length} draws is ${ms(p95)} ms`).toBeLessThan(ceiling(BASELINE_MS.drawAtUsualZoom, 139.05));
  }, LONG);

  it('draws a scroll or a zoom with half an hour in its window within the time counted of it, at the 95th percentile', async () => {
    const stage = await timelineStage(bigTimeline(L_TIMELINE), MIDDLE);
    // The playhead, in the middle of the film, in the middle of the view; then out to 0.04 px a frame, 33 minutes in the window.
    stage.scrollTo(MIDDLE * 4 - VIEW / 2);
    stage.zoomBy(0.01);
    expect(stage.scale()).toBeCloseTo(0.04, 6);
    // A zoom in and back that is not timed; then two of them, and eight scrolls of half a view, at each of which the window moves on.
    stage.zoomKey(1); stage.zoomKey(-1);
    stage.draws.length = 0;
    const steps: number[] = [];
    for (let pair = 0; pair < 2; pair++) { timed(steps, () => stage.zoomKey(1)); timed(steps, () => stage.zoomKey(-1)); }
    const left = stage.scroll.scrollLeft;
    for (let step = 1; step <= 8; step++) timed(steps, () => stage.scrollTo(left + step * VIEW / 2));
    const clips = stage.clips();
    expect(stage.draws.length).toBeGreaterThanOrEqual(12);
    const { p95 } = spread(stage.draws);
    console.log(JSON.stringify({ name: 'L timeline: scroll and zoom with half an hour in the window', ...spreadOf('', stage.draws), ...spreadOf('step_', steps),
      clips, nodes: stage.nodes(), scale: stage.scale(), target_p95: TARGET_MS.draw }));
    expect(clips).toBeGreaterThan(0);
    expect(p95, `the 95th percentile of ${stage.draws.length} draws is ${ms(p95)} ms`).toBeLessThan(ceiling(BASELINE_MS.drawAtHalfAnHour, 334.75));
  }, LONG);

  it('draws the whole film as it is fitted to the view, and a zoom of it, within the times counted of it', async () => {
    const stage = await timelineStage(bigTimeline(L_TIMELINE));
    // Shift+Z fits the whole timeline. Dense tracks can switch to canvas drawing.
    const arriving: number[] = [];
    stage.draws.length = 0;
    timed(arriving, () => stage.fit());
    const arrived = { arrive_ms: ms(arriving[0]), arrive_draw: ms(Math.max(...stage.draws)), clips: stage.clips(), coarse: stage.coarse(), nodes: stage.nodes(), scale: stage.scale() };
    // Warm up once, then time six zooms with the whole film in view.
    stage.zoomKey(1); stage.zoomKey(-1);
    stage.draws.length = 0;
    const zooms: number[] = [];
    for (let pair = 0; pair < 3; pair++) { timed(zooms, () => stage.zoomKey(1)); timed(zooms, () => stage.zoomKey(-1)); }
    const zoomDraws = [...stage.draws];
    // The film fitted can be scrolled by less than half a view, within which the window does not move: four such scrolls.
    stage.draws.length = 0;
    const scrolls: number[] = [];
    for (let step = 1; step <= 4; step++) timed(scrolls, () => stage.scrollTo(step * 100));
    const scrollDraws = [...stage.draws];
    expect(zoomDraws.length).toBeGreaterThanOrEqual(6);
    expect(scrollDraws.length).toBeGreaterThanOrEqual(4);
    const { p95 } = spread(zoomDraws);
    console.log(JSON.stringify({ name: 'L timeline: the whole film in view', ...arrived, ...spreadOf('zoom_', zoomDraws), ...spreadOf('zoom_step_', zooms),
      ...spreadOf('scroll_', scrollDraws), ...spreadOf('scroll_step_', scrolls), target_p95: TARGET_MS.draw }));
    expect(arrived.clips + arrived.coarse).toBeGreaterThan(0);
    expect(arriving[0], `the whole film was drawn ${arrived.arrive_ms} ms after Shift+Z`).toBeLessThan(ceiling(BASELINE_MS.arriveAtWholeFilm, 115.8));
    expect(p95, `the 95th percentile of ${zoomDraws.length} draws of a zoom is ${ms(p95)} ms`).toBeLessThan(ceiling(BASELINE_MS.drawOfWholeFilm, 66.2));
  }, LONG);
});

describe('the media pool of 5000 media', () => {
  it('opens a bin of them all, chooses one of them and chooses them all within the times counted of it', () => {
    // All of them loose, in the master bin: the bin of 5000 media that the pool opens on.
    const project = bigPool(L_MEDIA, { binned: 0 });
    // A still, which has no sound: chosen, the pool shows what it holds and no pane of its channels.
    const still = project.media.find(each => !each.facts.audio)!;
    // Opened once that is not timed, then three times: the middle one of the three is what is held.
    let pool = poolStage(project);
    const opens: number[] = [];
    const mounts: number[] = [];
    for (let round = 0; round < 3; round++) {
      cleanup();
      pool = poolStage(project);
      expect(pool.rows()).toBeGreaterThan(0);
      opens.push(pool.opened);
      mounts.push(pool.draws.mount);
    }
    const rows = pool.rows();
    const one: number[] = [];
    pool.draws.updates.length = 0;
    timed(one, () => pool.choose(still.id));
    const oneDraw = Math.max(0, ...pool.draws.updates);
    expect(pool.chosen()).toBe(1);
    const all: number[] = [];
    pool.draws.updates.length = 0;
    timed(all, () => pool.chooseAll(still.id));
    const allDraw = Math.max(0, ...pool.draws.updates);
    expect(pool.chosen()).toBeGreaterThan(1);
    const open = spread(opens);
    console.log(JSON.stringify({ name: 'L pool: open, choose one, choose all', media: project.media.length, rows,
      open_p50: ms(open.p50), open_max: ms(open.max), open_draw_p50: ms(spread(mounts).p50),
      one_ms: ms(one[0]), one_draw: ms(oneDraw), all_ms: ms(all[0]), all_draw: ms(allDraw),
      target_open: TARGET_MS.poolOpen, target_all: TARGET_MS.chooseAll }));
    expect(open.p50, `a bin of ${project.media.length} media opened in ${ms(open.p50)} ms`).toBeLessThan(ceiling(BASELINE_MS.poolOpen, 309.7));
    expect(one[0], `one of ${project.media.length} media was chosen in ${ms(one[0])} ms`).toBeLessThan(ceiling(BASELINE_MS.chooseOne, 94.95));
    expect(all[0], `all ${project.media.length} media were chosen in ${ms(all[0])} ms`).toBeLessThan(ceiling(BASELINE_MS.chooseAll, 206.6));
  }, LONG);
});
