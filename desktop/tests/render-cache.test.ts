// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { writtenCacheSettings, writtenClipCache } from '../src/studio/engine';
import { seenAt } from '../src/studio/presence';
import { budgetParams, DEFAULT_MACHINE, GIB, storeCacheMachine, storedCacheMachine } from '../src/studio/settings/cacheMachine';
import { cacheSettingsOf, gigabytes } from '../src/studio/settings/CachePanel';

describe('the marks and the settings of the render cache, as the engine writes them', () => {
  it('leave out what is the default, and are none where nothing is left', () => {
    expect(writtenClipCache({ fusion_output: 'on', color_output: false })).toStrictEqual({ fusion_output: 'on' });
    expect(writtenClipCache({ color_output: true })).toStrictEqual({ color_output: true });
    expect(writtenClipCache({ fusion_output: 'auto' })).toBeUndefined();
    expect(writtenCacheSettings({ mode: 'user', format: 'lossless', user_fusion_effects: false }))
      .toStrictEqual({ mode: 'user', user_fusion_effects: false });
    expect(writtenCacheSettings({ mode: 'smart', user_fusion_effects: true })).toBeUndefined();
  });

  it('are read with the defaults filled in', () => {
    expect(cacheSettingsOf(null)).toStrictEqual({
      mode: 'smart', format: 'lossless', user_transitions: false, user_composites: false, user_fusion_effects: true,
    });
  });
});

describe('what the engine is told of the user', () => {
  const page = (front: boolean, visible: boolean) => ({ hasFocus: () => front, visibilityState: visible ? 'visible' as const : 'hidden' as const });

  it('is whether the window has the focus and is shown, and how long since the last input', () => {
    expect(seenAt(10_500, 10_000, page(true, true))).toStrictEqual({ front: true, idle_ms: 500 });
    expect(seenAt(10_500, 10_000, page(false, true)).front).toBe(false);
    expect(seenAt(10_500, 10_000, page(true, false)).front).toBe(false);
    expect(seenAt(9_000, 10_000, page(true, true)).idle_ms).toBe(0);
  });
});

describe('what this computer keeps to for the caches', () => {
  afterEach(() => localStorage.clear());

  it('is 100 GB of room and 20 GB kept free, not paused, until it is set, and is kept', () => {
    expect(storedCacheMachine()).toStrictEqual(DEFAULT_MACHINE);
    expect(budgetParams(DEFAULT_MACHINE)).toStrictEqual({ project_bytes: 100 * GIB, free_bytes: 20 * GIB });
    storeCacheMachine({ paused: true, projectGib: 50, freeGib: 10 });
    expect(storedCacheMachine()).toStrictEqual({ paused: true, projectGib: 50, freeGib: 10 });
  });

  it('takes the default of a setting that is kept out of its range', () => {
    localStorage.setItem('columbina-studio-cache-machine', JSON.stringify({ paused: 'yes', projectGib: 0, freeGib: 5000 }));
    expect(storedCacheMachine()).toStrictEqual(DEFAULT_MACHINE);
    expect(gigabytes(1.5 * GIB)).toBe('1.50 GB');
    expect(gigabytes(250 * GIB)).toBe('250.0 GB');
  });
});
