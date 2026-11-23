// @vitest-environment jsdom
/**
 * The waveform of a long source, asked for by chunks of 30000 bins (300 s) as the views need them
 * (PROTOCOL.md, "Bins of a waveform, in chunks"): what is asked follows the view, a chunk being made
 * is asked for again when its notification comes, a whole waveform refused as too large is asked for
 * by chunks, the chunks far from every view are let go, and a long clip is drawn from the chunks in
 * its view alone.
 */
import { act, cleanup, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { EngineEvent } from '../src/studio/engine';
import { Waveform } from '../src/studio/timeline/Waveform';
import { CHUNK_BINS, ChunkedPeaks, chunksOfView, PeakData, Waveforms } from '../src/studio/timeline/waveforms';
import { clip } from './timeline-fixture';
import { likeABrowser } from './mounted';

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

/** Two hours of sound: 24 chunks. */
const LENGTH = 720000;
const settle = () => act(async () => { for (let i = 0; i < 25; i++) await Promise.resolve(); });
const tick = () => act(async () => { for (let at = 0; at < 5; at++) await new Promise(resolve => setTimeout(resolve, 0)); });

/** One channel of `to - from` bins, each at ±(the chunk's number + 1), so that a drawing tells which chunk it read. */
function peaksOf(from: number, to: number): string {
  const level = Math.floor(from / CHUNK_BINS) + 1;
  const values = new Int8Array((to - from) * 2);
  for (let at = 0; at < values.length; at += 2) { values[at] = -level; values[at + 1] = level; }
  return Buffer.from(values.buffer).toString('base64');
}

type Params = { media: string; from?: number; to?: number };
type Reply = 'pending' | 'ready' | 'too_large';
/** An engine whose answer to each request of a waveform `reply` chooses; `tell` sends a notification of it. */
function engine(reply: (params: Params) => Reply) {
  const listeners = new Set<(event: EngineEvent) => void>();
  const call = vi.fn(async (_method: string, params?: Record<string, unknown>) => {
    const asked = params as Params;
    const answer = reply(asked);
    if (answer === 'pending') return { ok: true, result: { pending: true } };
    if (answer === 'too_large') return { ok: false, error: { code: -32002, message: 'the waveform asked for exceeds one protocol message', data: { path: 'long.wav', reason: 'too_large', message: 'too large' } } };
    const from = asked.from ?? 0;
    const to = Math.min(asked.to ?? LENGTH, LENGTH);
    return { ok: true, result: { rate: 100, channels: 1, from, to, peaks: peaksOf(from, to) } };
  });
  const bridge = { call, onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => listeners.delete(listener); } } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
  const tell = (params: Params) => act(() => { for (const listener of listeners) listener({ kind: 'notification', session: 1, method: 'media.waveform', params } as EngineEvent); });
  /** The bins of each request of a waveform, in order: `whole` for one without them. */
  const asked = () => call.mock.calls.filter(([method]) => method === 'media.waveform').map(([, params]) => {
    const { from, to } = params as Params;
    return from === undefined ? 'whole' : [from, to];
  });
  return { bridge, call, tell, asked };
}

/** The chunks of the waveform of m1 that the cache holds. */
function held(cache: Waveforms): number[] {
  const state = cache.get('m1');
  return state.state === 'ready' && state.data instanceof ChunkedPeaks ? [...state.data.chunks.keys()].sort((a, b) => a - b) : [];
}

describe('the waveform of a long source in chunks', () => {
  it('asks for the chunks that the view needs, a little ahead of it, and follows the view as it moves', async () => {
    const { bridge, asked } = engine(() => 'ready');
    const cache = new Waveforms(bridge, 1);
    cache.connect();
    const owner = {};
    cache.subscribe('m1', () => {}, undefined, undefined, undefined, LENGTH);
    await settle();
    // Nothing is asked before a drawing says what it shows: a long source is never asked for whole.
    expect(asked()).toEqual([]);
    cache.show(owner, 'm1', { from: 100000, to: 101000 });
    await settle();
    expect(asked()).toEqual([[90000, 120000]]);
    // Near the end of chunk 3, the next one is asked for ahead of the view.
    cache.show(owner, 'm1', { from: 117500, to: 118000 });
    await settle();
    expect(asked()).toEqual([[90000, 120000], [120000, 150000]]);
    expect(held(cache)).toEqual([3, 4]);
    // The same view again asks for nothing.
    cache.show(owner, 'm1', { from: 117500, to: 118000 });
    await settle();
    expect(asked()).toHaveLength(2);
    cache.disconnect();
  });

  it('asks for a chunk being made again when the notification of its bins comes, and not for another chunk', async () => {
    let made = false;
    const { bridge, asked, tell } = engine(() => made ? 'ready' : 'pending');
    const cache = new Waveforms(bridge, 1);
    cache.connect();
    const owner = {};
    cache.subscribe('m1', () => {}, undefined, undefined, undefined, LENGTH);
    cache.show(owner, 'm1', { from: 117500, to: 118000 });
    await settle();
    expect(asked()).toEqual([[90000, 120000], [120000, 150000]]);
    expect(cache.get('m1').state).toBe('pending');
    made = true;
    await tell({ media: 'm1', from: 120000, to: 150000 });
    await settle();
    expect(asked()).toEqual([[90000, 120000], [120000, 150000], [120000, 150000]]);
    expect(held(cache)).toEqual([4]);
    // The notification of another waveform, or of bins that no chunk asked for overlaps, asks nothing.
    await tell({ media: 'm2', from: 90000, to: 120000 });
    await tell({ media: 'm1', from: 300000, to: 330000 });
    await settle();
    expect(asked()).toHaveLength(3);
    await tell({ media: 'm1', from: 90000, to: 120000 });
    await settle();
    expect(asked()).toEqual([[90000, 120000], [120000, 150000], [120000, 150000], [90000, 120000]]);
    expect(held(cache)).toEqual([3, 4]);
    cache.disconnect();
  });

  it('asks for the chunks of the view after the whole waveform is refused as too large', async () => {
    const { bridge, asked } = engine(params => params.from === undefined ? 'too_large' : 'ready');
    const cache = new Waveforms(bridge, 1);
    cache.connect();
    const owner = {};
    // Without the length of its source, a waveform is asked for whole, as it always was.
    cache.subscribe('m1', () => {});
    cache.show(owner, 'm1', { from: 0, to: 1000 });
    await settle();
    expect(asked()).toEqual(['whole', [0, 30000]]);
    expect(cache.get('m1').state).toBe('ready');
    expect(held(cache)).toEqual([0]);
    cache.disconnect();
  });

  it('lets go of the chunks far from every view and keeps those next to it', async () => {
    const { bridge } = engine(() => 'ready');
    const cache = new Waveforms(bridge, 1);
    cache.connect();
    const owner = {};
    cache.subscribe('m1', () => {}, undefined, undefined, undefined, LENGTH);
    cache.show(owner, 'm1', { from: 615000, to: 616000 });
    await settle();
    expect(held(cache)).toEqual([20]);
    cache.show(owner, 'm1', { from: 105000, to: 106000 });
    await settle();
    // Chunk 20 is seventeen chunks from the view: it is let go.
    expect(held(cache)).toEqual([3]);
    cache.show(owner, 'm1', { from: 135000, to: 136000 });
    await settle();
    // Chunk 3 is next to the view: it is kept for a scroll back.
    expect(held(cache)).toEqual([3, 4]);
    cache.disconnect();
  });

  it('draws a long clip from the chunks in its view alone', async () => {
    const { bridge, asked } = engine(() => 'ready');
    const cache = new Waveforms(bridge, 1);
    cache.connect();
    // Two hours of a clip at 25 frames a second, four pixels a frame, shown four seconds an hour in.
    const long = clip('long', 0, 180000);
    const view = render(<Waveform cache={cache} media="m1" clip={long} rate={{ num: 25, den: 1 }} from={90000} to={90100} scale={4} length={LENGTH} />);
    await settle();
    await tick();
    expect(asked()).toEqual([[330000, 360000], [360000, 390000]]);
    expect(held(cache)).toEqual([11, 12]);
    const heights = [...view.container.querySelectorAll('path')].flatMap(path => [...(path.getAttribute('d') ?? '').matchAll(/M[\d.]+,([\d.]+)V([\d.]+)/g)].map(([, top, bottom]) => [top, bottom]));
    expect(heights.length).toBeGreaterThan(0);
    // ±12 (chunk 11) or ±13 (chunk 12) of 127, on a lane of 30 px about 32: never the silence of a chunk not held.
    for (const [top, bottom] of heights) {
      expect(['29.2', '28.9']).toContain(top);
      expect(['34.8', '35.1']).toContain(bottom);
    }
    view.unmount();
    await settle();
    cache.disconnect();
  });

  it('reads a chunk not held as nothing, and the chunks held by the bins of the whole source', () => {
    const peaks = new ChunkedPeaks(100, 1, new Map([[1, new PeakData(100, 1, peaksOf(30000, 60000))], [3, new PeakData(100, 1, peaksOf(90000, 120000))]]));
    expect(peaks.range(0, 1000, 0)).toEqual([0, 0]);
    expect(peaks.range(30000, 30010, 0)).toEqual([-2, 2]);
    expect(peaks.range(59000, 95000, 0)).toEqual([-4, 4]);
    expect(peaks.range(60000, 90000, 0)).toEqual([0, 0]);
  });

  it('asks for no chunk past the end of its source, and for at most 96 of one view', () => {
    expect(chunksOfView({ from: 0, to: 100 }, 50)).toEqual([0]);
    expect(chunksOfView({ from: 29000, to: 29500 }, 40000)).toEqual([0, 1]);
    expect(chunksOfView({ from: 50000, to: 50100 }, 40000)).toEqual([]);
    expect(chunksOfView({ from: 0, to: 1e9 }, undefined)).toHaveLength(96);
  });
});
