// @vitest-environment jsdom
/**
 * A sync of media as the page follows it (`useSyncJob`, PROTOCOL.md "Sync by sound as a job"): what the engine makes at once is
 * given at once; a job is followed through `sync.analysis`, how far it is told as it goes, and what it made given as it ends; a job
 * that is cancelled ends as cancelled, and one that failed is an error with the engine's words.
 */
import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { EngineAnswer } from '../src/studio/engine';
import { useSyncJob, type SyncEnded } from '../src/studio/media/syncJob';

type Listener = Parameters<EngineBridge['onEvent']>[0];

/** A bridge whose answers the test gives, and which tells the page `sync.analysis` when the test says. */
function engine() {
  let listener: Listener | null = null;
  const call = vi.fn<(...args: any[]) => Promise<EngineAnswer>>();
  const onEvent = (heard: Listener) => { listener = heard; return () => { listener = null; }; };
  const tell = (params: Record<string, unknown>) => act(() => {
    listener?.({ kind: 'notification', session: 1, method: 'sync.analysis', params } as Parameters<Listener>[0]);
  });
  return { bridge: { call, onEvent } as Pick<EngineBridge, 'call' | 'onEvent'>, call, tell };
}

/**
 * Starts `run` and lets the engine's answer be taken, without waiting for the job to end: how it ends is given in a box, as an
 * async function that returned it bare would wait for it.
 */
async function started(run: () => Promise<SyncEnded>): Promise<{ ended: Promise<SyncEnded> }> {
  let ended: Promise<SyncEnded> = Promise.resolve({ cancelled: true });
  await act(async () => {
    ended = run();
    // The answer of the bridge, then of `callEngine`, then the step of `run` after it.
    for (let turn = 0; turn < 10; turn++) await Promise.resolve();
  });
  return { ended };
}

afterEach(cleanup);

describe('a sync of media', () => {
  it('gives at once what the engine made at once', async () => {
    const { bridge, call } = engine();
    call.mockResolvedValueOnce({ ok: true, result: { revision: 2, timeline: 't9', unsynced: [] } } as EngineAnswer);
    const { result } = renderHook(() => useSyncJob(bridge, 1));
    const { ended } = await started(() => result.current.run('multicam.create', { media: ['m1', 'm2'], sync: 'timecode' }));
    await expect(ended).resolves.toEqual({ cancelled: false, made: { revision: 2, timeline: 't9', unsynced: [] } });
    expect(result.current.progress).toBeNull();
  });

  it('follows its job, telling how far it is, and gives what the job made', async () => {
    const { bridge, call, tell } = engine();
    call.mockResolvedValueOnce({ ok: true, result: { job: 'sync-1' } } as EngineAnswer);
    const { result } = renderHook(() => useSyncJob(bridge, 1));
    const { ended } = await started(() => result.current.run('multicam.create', { media: ['m1', 'm2'], sync: 'sound' }));
    // Another page's job is not this one's.
    tell({ job: 'sync-9', state: 'running', read: 5, files: 9, matched: 0, pairs: 1, done: 1, total: 2 });
    tell({ job: 'sync-1', state: 'running', read: 1, files: 2, matched: 0, pairs: 1, done: 1, total: 2 });
    expect(result.current.progress).toEqual({ read: 1, files: 2, matched: 0, pairs: 1 });
    tell({ job: 'sync-1', state: 'done', method: 'multicam.create', revision: 3, timeline: 't9', unsynced: [] });
    // The job's end is drawn once what follows the answer has run.
    await act(async () => { await expect(ended).resolves.toEqual({ cancelled: false, made: expect.objectContaining({ timeline: 't9' }) }); });
    expect(result.current.progress).toBeNull();
  });

  it('cancels its job, which ends as cancelled with nothing made', async () => {
    const { bridge, call, tell } = engine();
    call.mockResolvedValueOnce({ ok: true, result: { job: 'sync-2' } } as EngineAnswer);
    call.mockResolvedValueOnce({ ok: true, result: {} } as EngineAnswer);
    const { result } = renderHook(() => useSyncJob(bridge, 1));
    const { ended } = await started(() => result.current.run('media.auto_sync_audio', { media: ['m1', 'm3'], by: 'waveform' }));
    act(() => result.current.cancel());
    expect(call.mock.calls[1][0]).toBe('sync.cancel');
    expect(call.mock.calls[1][1]).toEqual({ job: 'sync-2' });
    tell({ job: 'sync-2', state: 'cancelled' });
    await expect(ended).resolves.toEqual({ cancelled: true });
  });

  it('throws the words of the engine where the job failed', async () => {
    const { bridge, call, tell } = engine();
    call.mockResolvedValueOnce({ ok: true, result: { job: 'sync-3' } } as EngineAnswer);
    const { result } = renderHook(() => useSyncJob(bridge, 1));
    const { ended } = await started(() => result.current.run('timeline.auto_align', { timeline: 't1', clips: ['c1', 'c2'], by: 'waveform' }));
    tell({ job: 'sync-3', state: 'failed', method: 'timeline.auto_align', message: 'none of the clips could be aligned', reason: 'unsynced' });
    await expect(ended).rejects.toThrow('none of the clips could be aligned');
  });

  it('cancels the job of a page that goes away', async () => {
    const { bridge, call } = engine();
    call.mockResolvedValueOnce({ ok: true, result: { job: 'sync-4' } } as EngineAnswer);
    call.mockResolvedValueOnce({ ok: true, result: {} } as EngineAnswer);
    const { result, unmount } = renderHook(() => useSyncJob(bridge, 1));
    const { ended } = await started(() => result.current.run('multicam.create', { media: ['m1', 'm2'], sync: 'sound' }));
    unmount();
    await expect(ended).rejects.toThrow('The engine connection ended.');
    expect(call.mock.calls[1][0]).toBe('sync.cancel');
  });
});
