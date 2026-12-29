// @vitest-environment jsdom
/**
 * Media of camera raw that cannot be read now (`raw.status`: its plugin is not installed, or
 * failed, or the file is unreadable) is marked in the media pool and on its clips of the timeline,
 * with the plugin and the reason when pointed at; the engine is asked as the project opens and
 * when it is asked again, never by a timer.
 */
import { act, cleanup, render, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { Media, RawMediaState } from '../src/studio/engine';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import { MediaPool } from '../src/studio/MediaPool';
import {
  mayBeCameraRaw, RawStatusContext, rawLabel, rawProblem, rawSourceName, rawTooltip, useRawStatus, type RawStanding,
} from '../src/studio/media/rawStatus';
import { ClipView } from '../src/studio/timeline/ClipView';
import { Waveforms } from '../src/studio/timeline/waveforms';
import { clip, media } from './timeline-fixture';
import { likeABrowser } from './mounted';

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const settle = () => act(async () => { await Promise.resolve(); await Promise.resolve(); });

const plugin = { id: 'blackmagic-raw', name: 'Blackmagic RAW' };
const available: RawMediaState = { id: 'm1', state: 'available', plugin };
const needs: RawMediaState = {
  id: 'm4', state: 'needs_plugin', plugin, format: 'Blackmagic RAW',
  message: 'it is Blackmagic RAW, which the plugin Blackmagic RAW (blackmagic-raw) reads, and that plugin is not installed',
};
const standing = (...states: RawMediaState[]): RawStanding => ({ states: new Map(states.map(each => [each.id, each])), refresh: () => {} });
const braw: Media = { ...media, id: 'm4', name: 'A001_C003.braw', path: 'C:/media/A001_C003.braw' };
const bridgeOf = (call: EngineBridge['call']) => ({ call, onEvent: () => () => {} }) as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;

describe('the state of camera raw', () => {
  it('is a problem only of media that cannot be read now', () => {
    const { states } = standing(available, needs);
    expect(rawProblem(states, 'm1')).toBeNull();
    expect(rawProblem(states, 'm4')).toBe(needs);
    // Media that is not camera raw is not among them, and a clip of no media has none.
    expect(rawProblem(states, 'm9')).toBeNull();
    expect(rawProblem(states, null)).toBeNull();
  });

  it('is said in a few words in each language, and names the plugin and the reason when pointed at', () => {
    expect(rawLabel(en, needs)).toBe('Plugin needed');
    expect(rawLabel(zhCN, needs)).toBe('需要插件');
    expect(rawLabel(ja, needs)).toBe('プラグインが必要');
    expect(rawTooltip(en, needs)).toBe(`Blackmagic RAW · Plugin needed · ${needs.message}`);
    // With a reason and no message, the reason; with neither, what the mark says.
    expect(rawTooltip(en, { id: 'm5', state: 'unreadable', plugin, reason: 'unreadable' })).toBe('Blackmagic RAW · Unreadable · unreadable');
    expect(rawTooltip(en, { id: 'm5', state: 'plugin_failed', plugin })).toBe('Blackmagic RAW · Plugin failed');
  });

  it('is a problem of media whose pictures are read and whose sound is not, said as having no sound', () => {
    const silent: RawMediaState = {
      id: 'm6', state: 'available', plugin,
      sound: { state: 'silent', reason: 'unsupported', plugin: 'blackmagic-raw', message: 'the plugin of the clip reads no sound' },
    };
    const { states } = standing(available, silent);
    expect(rawProblem(states, 'm6')).toBe(silent);
    expect(rawProblem(states, 'm1')).toBeNull();
    expect(rawLabel(en, silent)).toBe('No sound');
    expect(rawLabel(zhCN, silent)).toBe('没有声音');
    expect(rawLabel(ja, silent)).toBe('音声なし');
    expect(rawTooltip(en, silent)).toBe('Blackmagic RAW · No sound · the plugin of the clip reads no sound');
  });

  it('names ProRes RAW in the words of each language, the decoder named, and a plugin by its own name', () => {
    const proRes = { id: 'prores-raw', name: 'ProRes RAW (FFmpeg decoder)' };
    expect(rawSourceName(en, proRes)).toBe('ProRes RAW (FFmpeg decoder)');
    expect(rawSourceName(zhCN, proRes)).toBe('ProRes RAW（FFmpeg 解码器）');
    expect(rawSourceName(ja, proRes)).toBe('ProRes RAW（FFmpeg デコーダー）');
    expect(rawSourceName(zhCN, plugin)).toBe('Blackmagic RAW');
    const off: RawMediaState = {
      id: 'm7', state: 'needs_plugin', plugin: proRes, format: 'ProRes RAW',
      message: 'it is ProRes RAW, which the plugin ProRes RAW (FFmpeg decoder) (prores-raw) reads, and that plugin cannot be used: '
        + 'it is switched off in the settings of camera raw',
    };
    expect(rawTooltip(zhCN, off).startsWith('ProRes RAW（FFmpeg 解码器） · ')).toBe(true);
    // Media that the engine read as ProRes RAW is asked of, whatever its extension.
    expect(mayBeCameraRaw({ path: 'C:/media/C003.mov', read_by: 'prores-raw' })).toBe(true);
  });
});

describe('the media pool', () => {
  it('marks a medium that needs a plugin, and no medium that can be read', () => {
    const call = vi.fn().mockResolvedValue({ ok: true, result: {} });
    render(<RawStatusContext.Provider value={standing(available, needs)}>
      <MediaPool media={[media, braw]} bins={[]} timelines={[]} proxies={{}} loaded={null} bridge={bridgeOf(call)} session={1}
        onImport={vi.fn()} onLoad={vi.fn()} onMakeAgain={vi.fn()} />
    </RawStatusContext.Provider>);
    const mark = document.querySelector<HTMLElement>('[data-media="m4"] [data-test="raw-mark"]');
    expect(mark?.textContent).toBe('Plugin needed');
    expect(mark?.dataset.raw).toBe('needs_plugin');
    expect(mark?.dataset.tone).toBe('bad');
    expect(mark?.title).toBe(`Blackmagic RAW · Plugin needed · ${needs.message}`);
    expect(document.querySelector('[data-media="m1"] [data-test="raw-mark"]')).toBeNull();
  });
});

describe('a clip of the timeline', () => {
  const waves = () => new Waveforms(bridgeOf(vi.fn()), 1);
  const drawn = (of: string, states: RawStanding) => {
    const cut = clip('c1', 0, 50, { source: { kind: 'media', media: of, in: { ticks: 0, scale: 25 } } });
    const view = render(<RawStatusContext.Provider value={states}>
      <ClipView clip={cut} kind="video" media={of === 'm4' ? braw : media} rate={{ num: 25, den: 1 }} from={0} to={100} waves={waves()} />
    </RawStatusContext.Provider>);
    return view.container.querySelector<HTMLElement>('[data-clip="c1"]')!;
  };

  it('is marked as its media is in the pool where the media needs a plugin', () => {
    const shown = drawn('m4', standing(available, needs));
    expect(shown.dataset.raw).toBe('needs_plugin');
    const mark = shown.querySelector<HTMLElement>('[data-test="raw-mark"]');
    expect(mark?.textContent).toBe('Plugin needed');
    expect(mark?.title).toBe(`Blackmagic RAW · Plugin needed · ${needs.message}`);
  });

  it('is not marked where its media can be read', () => {
    const shown = drawn('m1', standing(available, needs));
    expect(shown.dataset.raw).toBeUndefined();
    expect(shown.querySelector('[data-test="raw-mark"]')).toBeNull();
  });
});

describe('asking the engine', () => {
  it('asks only of media that a plugin read or of a format of camera raw that the engine knows', () => {
    expect(mayBeCameraRaw({ path: 'D:/day1/A001.braw' })).toBe(true);
    expect(mayBeCameraRaw({ path: 'D:/day1/A001.BRAW' })).toBe(true);
    expect(mayBeCameraRaw({ path: 'D:/day1/A001.r3d', read_by: 'red' })).toBe(true);
    expect(mayBeCameraRaw({ path: 'D:/day1/talk.mov' })).toBe(false);
    expect(mayBeCameraRaw({ path: 'D:/day1/talk.braw.mov' })).toBe(false);
  });

  it('asks raw.status as a project opens and when it is asked again, and at no other time', async () => {
    const call = vi.fn().mockResolvedValue({ ok: true, result: { media: [available, needs] } });
    const bridge = bridgeOf(call);
    const hook = renderHook(({ session, count }: { session: number | null; count: number }) => useRawStatus(bridge, session, count),
      { initialProps: { session: 1 as number | null, count: 2 } });
    await settle();
    expect(call.mock.calls.map(([method]) => method)).toEqual(['raw.status']);
    expect([...hook.result.current.states.keys()]).toEqual(['m1', 'm4']);
    // Drawn again with the same project: nothing is asked.
    hook.rerender({ session: 1, count: 2 });
    await settle();
    expect(call).toHaveBeenCalledTimes(1);
    // Asked again, as after the plugins were rescanned: the plugin is installed now.
    call.mockResolvedValue({ ok: true, result: { media: [available, { ...needs, state: 'available' }] } });
    act(() => hook.result.current.refresh());
    await settle();
    expect(call).toHaveBeenCalledTimes(2);
    expect(rawProblem(hook.result.current.states, 'm4')).toBeNull();
    // Another project.
    hook.rerender({ session: 2, count: 2 });
    await settle();
    expect(call).toHaveBeenCalledTimes(3);
  });

  it('marks nothing where the engine does not answer, or the project has no media', async () => {
    const call = vi.fn().mockResolvedValue({ ok: false, error: { code: -32601, message: 'no such method', data: null } });
    const refusing = bridgeOf(call);
    const hook = renderHook(() => useRawStatus(refusing, 1, 2));
    await settle();
    expect(call).toHaveBeenCalledTimes(1);
    expect(hook.result.current.states.size).toBe(0);
    const none = vi.fn();
    const unasked = bridgeOf(none);
    renderHook(() => useRawStatus(unasked, 1, 0));
    await settle();
    expect(none).not.toHaveBeenCalled();
  });
});
