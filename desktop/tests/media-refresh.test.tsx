// @vitest-environment jsdom
/**
 * Refresh Media Info in the right-click menu of the media pool: the engine reads the files of the
 * media chosen again (`media.refresh`), for what an older import did not read of them, and the
 * pool says how many it set again and which it could not read.
 */
import { cleanup, fireEvent, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { zhCN } from '../src/messages/zh-CN';
import { stampOf } from '../src/studio/color/gradedThumbnails';
import type { Media, MediaRefreshed, VideoFacts } from '../src/studio/engine';
import { Thumbnails } from '../src/studio/media/Thumbnails';
import { calls, mount, projectOf, settle } from './colorEngine';
import { likeABrowser } from './mounted';
import { clip, media } from './timeline-fixture';

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const item = (id: string) => document.querySelector<HTMLElement>(`[data-test="pool-item"][data-media="${id}"]`)!;
const told = () => document.querySelector<HTMLElement>('[data-test="pool-told"]');

/** The engine answers `media.refresh` with `answer`, or refuses it with `error`, and the rest as before. */
function answering(bridge: { call: ReturnType<typeof vi.fn> }, answer: Omit<MediaRefreshed, 'revision'> | { error: { code: number; message: string } }) {
  const before = bridge.call.getMockImplementation()!;
  bridge.call.mockImplementation(async (method: string, params?: Record<string, unknown>, context?: unknown) => {
    if (method !== 'media.refresh') return before(method, params, context);
    return 'error' in answer ? { ok: false, error: answer.error } : { ok: true, result: { revision: 1, ...answer } };
  });
}

describe('Refresh Media Info of the media pool', () => {
  it('reads the files of the media chosen again, and says how many it set and which it could not read', async () => {
    const { bridge } = await mount(projectOf());
    answering(bridge, {
      refreshed: [{ id: 'm1', changed: { rotation: 90, mirror: true } }],
      failed: [{ id: 'm2', reason: 'not_found', message: 'C:/media/interview.mov: not found' }],
    });
    fireEvent.click(item('m1'));
    fireEvent.click(item('m2'), { ctrlKey: true });
    fireEvent.contextMenu(item('m2'), { clientX: 40, clientY: 40 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Refresh media info' }));
    await settle();
    expect(calls(bridge, 'media.refresh')).toEqual([{ ids: ['m1', 'm2'] }]);
    expect(bridge.call).toHaveBeenCalledWith('media.refresh', { ids: ['m1', 'm2'] }, expect.objectContaining({ expectedSession: expect.any(Number) }));
    // The engine sets the facts itself, as one step to undo: the page sends no transaction of its own.
    expect(calls(bridge, 'transaction.apply')).toEqual([]);
    expect(told()?.getAttribute('role')).toBe('status');
    expect(told()?.textContent).toContain('Updated the info of 1 media item.');
    // Those it could not read are named as the pool names them.
    expect(told()?.textContent).toContain('Could not read: Street');
    fireEvent.click(told()!.querySelector('button')!);
    expect(told()).toBeNull();
  });

  it('reads the medium right-clicked outside what is chosen alone, and says in the words of the page that nothing was out of date', async () => {
    const { bridge } = await mount(projectOf(), { words: zhCN });
    answering(bridge, { refreshed: [], failed: [] });
    fireEvent.click(item('m1'));
    fireEvent.contextMenu(item('m3'), { clientX: 40, clientY: 40 });
    fireEvent.click(screen.getByRole('menuitem', { name: '重新读取媒体信息' }));
    await settle();
    expect(calls(bridge, 'media.refresh')).toEqual([{ ids: ['m3'] }]);
    expect(told()?.textContent).toBe('媒体信息已是最新。');
  });

  it('says that the pool could not be changed where the engine refuses the call', async () => {
    const { bridge } = await mount(projectOf());
    answering(bridge, { error: { code: -32602, message: 'media.refresh takes at least one id' } });
    fireEvent.contextMenu(item('m1'), { clientX: 40, clientY: 40 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Refresh media info' }));
    await settle();
    expect(screen.getByRole('alert').textContent).toContain('The media pool could not be changed.');
    expect(screen.getByRole('alert').textContent).toContain('media.refresh takes at least one id');
    expect(told()).toBeNull();
  });
});

describe('the pictures kept of media whose file is read again', () => {
  const turned = (fields: Partial<VideoFacts>): Media => ({ ...media, facts: { ...media.facts, video: { ...media.facts.video!, ...fields } } });

  it('are asked for again once its size, turn or mirror is set anew, and kept while they are as they were', async () => {
    const call = vi.fn(async () => ({ ok: true as const, result: { width: 160, height: 90, png: 'AAAA' } }));
    const cache = new Thumbnails({ call });
    const first = cache.get(media);
    expect(cache.get({ ...media, name: 'Renamed' })).toBe(first);
    for (const fields of [{ rotation: 90 }, { mirror: true }, { width: 4032, height: 3024 }, { still: true }]) {
      expect(cache.get(turned(fields)), JSON.stringify(fields)).not.toBe(first);
    }
    await first;
    expect(call).toHaveBeenCalledTimes(5);
  });

  it('of the clips of the Color page depend on the facts of the picture of their media', () => {
    const before = stampOf(clip('c1'), [], new Map([['m1', media]]), undefined);
    expect(stampOf(clip('c1'), [], new Map([['m1', { ...media, name: 'Renamed' }]]), undefined)).toBe(before);
    expect(stampOf(clip('c1'), [], new Map([['m1', turned({ rotation: 270, mirror: true })]]), undefined)).not.toBe(before);
  });
});
