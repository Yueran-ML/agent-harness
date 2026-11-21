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
 * The times aimed at are those of a real page (`TARGET_MS`): a draw within a frame of 60 Hz, a bin
 * of 5000 media open in 200 ms, all of them chosen in 100 ms. The code of today is not expected to
 * meet them on a project of this size, and a time changes with how busy the machine is: so each
 * test holds only a loose bound, what today is expected to take (`TODAY_MS`) times `SLACK`, which
 * finds a draw that has become several times slower and no less. What it measured it writes as a
 * line of JSON, to be copied into the baseline: that line, read on a quiet machine, is the result.
 *
 * This file runs in the project of performance tests, alone in one process after the others (see
 * vitest.config.ts). The DOM of the tests draws 8000 clips in seconds, not in milliseconds, so the
 * steps with the whole film in view are few. What is in the DOM is counted, not timed, in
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
 * What the code of today is expected to take, in milliseconds, in the DOM of the tests. None of
 * them was measured when this was written: each was worked out by reading the code, from the 16 ms
 * that a draw of some 35 clips of the thousand-clip timeline takes (about 0.4 ms a clip of sound
 * drawn again, 1 ms one drawn for the first time), and is to be set to what the first run on a
 * quiet machine measures (the line of JSON of each test says it).
 */
const TODAY_MS = {
  /** A draw at 4 px a frame, 95th percentile: 32 track rows and some 50 clips, three times the rows of the thousand-clip timeline. */
  drawAtUsualZoom: 45, // from reading, to be set by the first run
  /** A draw with half an hour in the window, 95th percentile: some 1800 clips, 1100 of them of sound, each drawn again as the window moves or the zoom changes. */
  drawAtHalfAnHour: 450, // from reading, to be set by the first run
  /** A draw of a zoom with the whole film in view, 95th percentile: 5000 clips of sound drawn again. */
  drawOfWholeFilm: 2000, // from reading, to be set by the first run
  /** From Shift+Z to the whole film drawn: 8000 clips come into the DOM at once. */
  arriveAtWholeFilm: 6000, // from reading, to be set by the first run
  /** From mounting the pool to its 5000 rows in the DOM. */
  poolOpen: 750, // from reading, to be set by the first run
  /** From a click on a row to the pool drawn: every row is drawn again. */
  chooseOne: 150, // from reading, to be set by the first run
  /** From Ctrl+A to the pool drawn: every row again, and three times 5000 × 5000 comparisons of ids. */
  chooseAll: 400, // from reading, to be set by the first run
} as const;

/**
 * How many times what is expected a time may be before a test fails. Wide, because `TODAY_MS` was
 * guessed: once the first run has set it, 3 to 5 is enough to tell a busy machine from a slower draw.
 */
const SLACK = 10;
/** The file is given long enough for the DOM of the tests to draw 8000 clips a dozen times on a busy machine. */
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
    expect(p95, `the 95th percentile of ${stage.draws.length} draws is ${ms(p95)} ms`).toBeLessThan(TODAY_MS.drawAtUsualZoom * SLACK);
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
    expect(p95, `the 95th percentile of ${stage.draws.length} draws is ${ms(p95)} ms`).toBeLessThan(TODAY_MS.drawAtHalfAnHour * SLACK);
  }, LONG);

  it('draws the whole film as it is fitted to the view, and a zoom of it, within the times counted of it', async () => {
    const stage = await timelineStage(bigTimeline(L_TIMELINE));
    // Shift+Z: every clip of the film comes into the DOM at once.
    const arriving: number[] = [];
    stage.draws.length = 0;
    timed(arriving, () => stage.fit());
    const arrived = { arrive_ms: ms(arriving[0]), arrive_draw: ms(Math.max(...stage.draws)), clips: stage.clips(), coarse: stage.coarse(), nodes: stage.nodes(), scale: stage.scale() };
    // A zoom in and back that is not timed; then three of them, six zooms in all. They are few, because the DOM of the tests
    // takes seconds over each: all the clips of sound are drawn again, and the film stays whole in the window.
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
    expect(arriving[0], `the whole film was drawn ${arrived.arrive_ms} ms after Shift+Z`).toBeLessThan(TODAY_MS.arriveAtWholeFilm * SLACK);
    expect(p95, `the 95th percentile of ${zoomDraws.length} draws of a zoom is ${ms(p95)} ms`).toBeLessThan(TODAY_MS.drawOfWholeFilm * SLACK);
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
    expect(open.p50, `a bin of ${project.media.length} media opened in ${ms(open.p50)} ms`).toBeLessThan(TODAY_MS.poolOpen * SLACK);
    expect(one[0], `one of ${project.media.length} media was chosen in ${ms(one[0])} ms`).toBeLessThan(TODAY_MS.chooseOne * SLACK);
    expect(all[0], `all ${project.media.length} media were chosen in ${ms(all[0])} ms`).toBeLessThan(TODAY_MS.chooseAll * SLACK);
  }, LONG);
});
