// @vitest-environment jsdom
/**
 * The render cache on the timeline (plan of phase 6, RC9 and RC19): the two bands under the
 * ruler, cut to the frames drawn and laid where their frames are, red or blue as the engine tells
 * them, and taken anew as it tells them; and a render of the cache asked for, with how far it is
 * and its stop.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { CacheBands, EngineEvent } from '../src/studio/engine';
import {
  bandsOf, CacheBandsView, CacheJobBar, jobOf, runsIn, sequenceAsk, sequenceLabel, useCacheBands, useCacheRendering, type CacheRendering,
} from '../src/studio/timeline/cacheBands';
import { HEADER_WIDTH } from '../src/studio/timeline/geometry';

afterEach(cleanup);

/** A bridge that answers each method as `answers` says, and whose events the test tells. */
function bridgeOf(answers: Record<string, unknown>) {
  const listeners = new Set<(event: EngineEvent) => void>();
  const calls: [string, unknown][] = [];
  const fake = {
    call: vi.fn(async (method: string, params?: unknown) => {
      calls.push([method, params]);
      return method in answers ? { ok: true as const, result: answers[method] } : { ok: false as const, error: { code: -32601, message: 'no' } };
    }),
    onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  };
  const bridge = fake as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
  const tell = (method: string, params: unknown) => act(() => { listeners.forEach(listener => listener({ kind: 'notification', session: 1, method, params })); });
  return { bridge, calls, tell };
}

const told = {
  timeline: 't1', revision: 4,
  clip: [{ from: 0, to: 10, cached: true }, { from: 10, to: 30, cached: false }],
  span: [{ from: 20, to: 30, cached: false }],
};

describe('the bands of the render cache', () => {
  it('are read only where they are as the engine tells them', () => {
    expect(bandsOf(told)).toStrictEqual(told);
    expect(bandsOf({ ...told, clip: [{ from: 0, to: 1 }] })).toBeNull();
    expect(bandsOf({ timeline: 't1', clip: [], span: [] })).toBeNull();
    expect(bandsOf(null)).toBeNull();
  });

  it('are cut to the frames drawn', () => {
    expect(runsIn(told.clip, 5, 15)).toStrictEqual([{ from: 5, to: 10, cached: true }, { from: 10, to: 15, cached: false }]);
    expect(runsIn(told.clip, 40, 50)).toStrictEqual([]);
  });

  it('lay a block for each run, blue where cached and red where not, where its frames are', () => {
    const { container } = render(<CacheBandsView bands={told} scale={2} from={0} to={100} />);
    const clip = container.querySelectorAll<HTMLElement>('[data-band="clip"] .timeline-cache-run');
    expect(clip).toHaveLength(2);
    expect(clip[0].dataset.cached).toBe('true');
    expect(clip[1].dataset.cached).toBe('false');
    expect(clip[1].style.left).toBe(`${HEADER_WIDTH + 20}px`);
    expect(clip[1].style.width).toBe('40px');
    expect(container.querySelectorAll('[data-band="span"] .timeline-cache-run')).toHaveLength(1);
  });

  it('draw nothing of a timeline that the engine tells nothing of', () => {
    const { container } = render(<CacheBandsView bands={null} scale={2} from={0} to={100} />);
    expect(container.querySelector('.timeline-cache-band')).toBeNull();
  });

  it('are asked for once, then taken anew as the engine tells them, of the timeline shown alone', async () => {
    const { bridge, calls, tell } = bridgeOf({ 'cache.bands': told });
    const seen: { bands: CacheBands | null } = { bands: null };
    function Probe({ timeline }: { timeline: string }) { seen.bands = useCacheBands(bridge, 1, timeline); return null; }
    const { rerender } = render(<Probe timeline="t1" />);
    await act(async () => { await Promise.resolve(); });
    expect(calls.map(([method]) => method)).toStrictEqual(['cache.bands']);
    expect(seen.bands).toStrictEqual(told);
    const edited = { ...told, revision: 5, clip: [{ from: 0, to: 10, cached: false }, { from: 10, to: 30, cached: false }] };
    tell('cache.changed', edited);
    expect(seen.bands).toStrictEqual(edited);
    rerender(<Probe timeline="t2" />);
    expect(seen.bands).toBeNull();
  });
});

describe('a render of the render cache asked for', () => {
  const running = { job: 'cache-1', state: 'running', done: 0, total: null, message: null };

  it('is read only where it is as the engine tells it', () => {
    expect(jobOf(running)).toStrictEqual(running);
    expect(jobOf({ ...running, state: 'sleeping' })).toBeNull();
    expect(jobOf({ ...running, total: 40 })?.total).toBe(40);
  });

  it('shows how far it is as the engine tells it, and its stop asks the engine to cancel it', async () => {
    const { bridge, calls, tell } = bridgeOf({ 'cache.render': running, 'cache.cancel': { ...running, state: 'cancelled' } });
    const held: { rendering: CacheRendering | null } = { rendering: null };
    function Bar() { const rendering = useCacheRendering(bridge, 1); held.rendering = rendering; return <CacheJobBar rendering={rendering} />; }
    render(<Bar />);
    expect(screen.queryByRole('status')).toBeNull();
    await act(async () => { await held.rendering?.render({ clips: ['c1'] }); });
    expect(calls).toContainEqual(['cache.render', { clips: ['c1'] }]);
    tell('cache.progress', { ...running, done: 12, total: 40 });
    expect(screen.getByRole('status').textContent).toContain('12 / 40');
    fireEvent.click(screen.getByText('Stop rendering cache'));
    await act(async () => { await Promise.resolve(); });
    expect(calls).toContainEqual(['cache.cancel', { job: 'cache-1' }]);
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('waits, said so, while the studio is not in front, and ends with a button that puts it away', () => {
    const { bridge, tell } = bridgeOf({});
    const held: { rendering: CacheRendering | null } = { rendering: null };
    function Bar() { const rendering = useCacheRendering(bridge, 1); held.rendering = rendering; return <CacheJobBar rendering={rendering} />; }
    render(<Bar />);
    tell('cache.progress', { ...running, state: 'paused', done: 3, total: 10 });
    expect(screen.getByRole('status').textContent).toContain('Waiting for the studio to come to the front');
    tell('cache.progress', { ...running, state: 'done', done: 10, total: 10 });
    fireEvent.click(screen.getByRole('button'));
    expect(screen.queryByRole('status')).toBeNull();
    expect(held.rendering?.job).toBeNull();
  });
});

describe('a render of the sequence cache asked for', () => {
  it('asks for the frames between In and Out, from either alone, or of the whole timeline, and for nothing where Out is not after In', () => {
    expect(sequenceAsk({ in: 10, out: 50 })).toStrictEqual({ span: true, from: 10, to: 50 });
    expect(sequenceAsk({ in: 10, out: null })).toStrictEqual({ span: true, from: 10 });
    expect(sequenceAsk({ in: null, out: 50 })).toStrictEqual({ span: true, to: 50 });
    expect(sequenceAsk({ in: null, out: null })).toStrictEqual({ span: true });
    expect(sequenceAsk({ in: 50, out: 50 })).toBeNull();
    expect(sequenceAsk({ in: 50, out: 20 })).toBeNull();
  });

  it('is named by the In and the Out where either is set, and by the whole timeline where neither is', () => {
    expect(sequenceLabel({ in: 10, out: 50 })).toBe('Render Sequence Cache Between In and Out');
    expect(sequenceLabel({ in: null, out: 50 })).toBe('Render Sequence Cache Between In and Out');
    expect(sequenceLabel({ in: null, out: null })).toBe('Render Sequence Cache for the Whole Timeline');
  });

  it('is asked of the engine as it is, and shown as any render of the cache', async () => {
    const running = { job: 'cache-2', state: 'running', done: 0, total: null, message: null };
    const { bridge, calls, tell } = bridgeOf({ 'cache.render': running });
    const held: { rendering: CacheRendering | null } = { rendering: null };
    function Bar() { const rendering = useCacheRendering(bridge, 1); held.rendering = rendering; return <CacheJobBar rendering={rendering} />; }
    render(<Bar />);
    const asked = sequenceAsk({ in: 10, out: 50 });
    await act(async () => { if (asked) await held.rendering?.render(asked); });
    expect(calls).toContainEqual(['cache.render', { span: true, from: 10, to: 50 }]);
    tell('cache.progress', { ...running, done: 15, total: 40 });
    expect(screen.getByRole('status').textContent).toContain('15 / 40');
    expect(screen.getByRole('status').textContent).toContain('Rendering cache');
  });
});
