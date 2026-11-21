// @vitest-environment jsdom
/**
 * How long the media pool takes over what must stay quick in a large project, held to the targets
 * of phase 6: of a bin of 5000 media, opening it in less than 200 ms, a keystroke of the search in
 * less than 50 ms, and choosing everything in less than 100 ms; of a bin of 20 000, in less than
 * 500, 150 and 150 ms.
 *
 * Opening a bin and choosing everything are timed by the clock, around the click or the key: the
 * handler, the drawing and the effects, all of which the DOM of the tests does at once. A keystroke
 * is the time that React spends drawing for it (its `Profiler`), since the pool searches a moment
 * after the key and that moment is not work: what is typed is drawn, and then what was found, whose
 * search, sort and order are worked out as the pool is drawn. The first keystroke of a project
 * works out the words of every medium, once; it is held to the time of opening a bin, and the
 * others, at their 95th percentile, to the time of a keystroke. One round goes first that is not
 * timed, as in timeline.perf.test.tsx. The DOM of the tests lays out and paints nothing, so these
 * are not the times of a frame on the screen.
 *
 * This file runs in the project of performance tests, alone in one process after the others (see
 * vitest.config.ts). What is drawn, and how many rows, is in media-pool-large.test.tsx.
 */
import { Profiler } from 'react';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MediaPool } from '../src/studio/MediaPool';
import type { Bin, EngineAnswer, Media } from '../src/studio/engine';
import { largeBin } from '../src/studio/media/largeBin';
import { SEARCH_DELAY_MS } from '../src/studio/media/search';
import { likeABrowser } from './mounted';
import { spread } from './timeline-perf-fixture';

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.restoreAllMocks(); });

const BINS: Bin[] = [{ id: 'b1', name: 'Shoot', parent: null }];
const row = (id: string) => document.querySelector<HTMLElement>(`[data-test="pool-item"][data-media="${id}"]`)!;
const rows = () => document.querySelectorAll('[data-test="pool-item"]').length;
const bin = (id: string) => document.querySelector<HTMLElement>(`[data-bin="${id}"]`)!;
const field = () => document.querySelector<HTMLInputElement>('[data-test="pool-search-field"]')!;
const told = (what: string, times: readonly number[]) => {
  const { p50, p95, max } = spread(times);
  if (process.env.COLUMBINA_PERF) console.info(`media pool perf: ${what}: ${times.length} times, p50 ${p50.toFixed(2)} ms, p95 ${p95.toFixed(2)} ms, max ${max.toFixed(2)} ms`);
  return { p50, p95, max };
};

/** A pool of a few media in the master bin and `count` in the bin `b1`, and the time that React spends drawing it. */
function pool(count: number) {
  const media: Media[] = [...largeBin({ count: 20, seed: 9, first: 90_001 }), ...largeBin({ count, bin: 'b1' })];
  const drawing = { spent: 0 };
  const call = async (method: string): Promise<EngineAnswer> => { throw new Error(method); };
  render(<Profiler id="pool" onRender={(_id, _phase, actual) => { drawing.spent += actual; }}>
    <MediaPool media={media} bins={BINS} timelines={[]} proxies={{}} loaded={null} bridge={{ call, onEvent: () => () => {} }} session={1}
      onImport={() => {}} onLoad={() => {}} onMakeAgain={() => {}} />
  </Profiler>);
  return drawing;
}

describe.each([
  [5000, 200, 50, 100],
  [20_000, 500, 150, 150],
])('the media pool of a bin of %i media', (count, toOpen, toType, toChooseAll) => {
  it(`opens the bin in less than ${toOpen} ms`, () => {
    pool(count);
    const times: number[] = [];
    for (let round = 0; round < 6; round += 1) {
      const began = performance.now();
      fireEvent.click(bin('b1'));
      const took = performance.now() - began;
      if (round > 0) times.push(took);
      expect(row('m1')).not.toBeNull();
      expect(rows()).toBeLessThanOrEqual(50);
      fireEvent.click(bin(''));
      expect(row('m1')).toBeNull();
    }
    expect(told(`opening a bin of ${count}`, times).p50).toBeLessThan(toOpen);
  });

  it(`searches at a keystroke in less than ${toType} ms, and at the first one of all in less than ${toOpen} ms`, async () => {
    const drawing = pool(count);
    fireEvent.click(bin('b1'));
    fireEvent.click(screen.getByRole('button', { name: 'Search' }));
    const key = async (text: string) => {
      drawing.spent = 0;
      // What is typed is drawn at once; what is found is drawn when the moment that the pool waits has passed.
      fireEvent.change(field(), { target: { value: text } });
      await act(async () => { await new Promise(resolve => setTimeout(resolve, SEARCH_DELAY_MS + 20)); });
      return drawing.spent;
    };
    // The first keystroke works out what is searched of every medium.
    const first = await key('p');
    expect(document.querySelector('[data-test="pool-matches"]')).not.toBeNull();
    const times: number[] = [];
    // Typed a letter at a time, as it is typed by hand: many matches at first, then few, in Latin letters and in kana.
    for (const whole of ['snd_00012', 'a0 prores 3840', 'インタビュー_0', 'c00 hevc', '00:01:']) {
      for (let length = 1; length <= whole.length; length += 1) times.push(await key(whole.slice(0, length)));
      times.push(await key(''));
    }
    expect(times.length).toBeGreaterThanOrEqual(40);
    expect(rows()).toBeLessThanOrEqual(50);
    if (process.env.COLUMBINA_PERF) console.info(`media pool perf: the first keystroke in a bin of ${count}: ${first.toFixed(2)} ms`);
    expect(first).toBeLessThan(toOpen);
    expect(told(`a keystroke in a bin of ${count}`, times).p95).toBeLessThan(toType);
    // Fifty keystrokes, each with the moment that the pool waits after it: more than the five seconds that a test is given.
  }, 60_000);

  it(`chooses everything in less than ${toChooseAll} ms`, () => {
    pool(count);
    fireEvent.click(bin('b1'));
    const times: number[] = [];
    for (let round = 0; round < 6; round += 1) {
      fireEvent.click(row('m1'));
      const began = performance.now();
      fireEvent.keyDown(row('m1'), { key: 'a', ctrlKey: true });
      const took = performance.now() - began;
      if (round > 0) times.push(took);
      expect(document.querySelector('[data-test="pool-selected"]')!.textContent).toBe(`${count} selected`);
      expect(rows()).toBeLessThanOrEqual(50);
    }
    expect(told(`choosing all of ${count}`, times).p50).toBeLessThan(toChooseAll);
  });
});
