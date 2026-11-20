// @vitest-environment jsdom
/**
 * The presets of Quick Export (plan of phase 5, T12; DaVinci Resolve's Quick Export, Reference Manual 20, p. 650–652): the dialog
 * of the export has a row of presets at its top where the engine lists some (those marked for Quick Export, of the studio's and
 * of the user's), as icons or as a list, with Custom first, which is the codec and the quality that the dialog always had. A
 * preset chosen is applied to the timeline by the engine; the dialog says its size, its codec, its rate of bits or its quality
 * and its sound, and what the engine warns of, and exports with its settings through Save As, as it does with Custom. The
 * presets of the studio are read from the file that the engine's tests keep of them, not from a copy.
 */
import { readFileSync } from 'node:fs';
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import type { EngineBridge } from '../src/bridge';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import type { EngineAnswer, RenderOptions } from '../src/studio/engine';
import { RenderDialog } from '../src/studio/render/RenderDialog';
import { megabitsOf, presetFacts, quickOptions, quickPresets } from '../src/studio/render/quickExport';
import type { RenderPreset, RenderPresetApplied, RenderPresetWarning } from '../src/studio/render/queue';
import type { RenderStart } from '../src/studio/render/renders';
import { clip, timeline } from './timeline-fixture';
import { likeABrowser } from './mounted';

const studio = (JSON.parse(
  readFileSync(new URL('../../engine/crates/server/tests/data/render-presets.json', import.meta.url), 'utf8'),
) as { presets: RenderPreset[] }).presets;
const builtin = (key: string): RenderPreset => {
  const found = studio.find(preset => preset.id === `builtin:${key}`);
  if (!found) throw new Error(`The engine has no preset ${key}.`);
  return found;
};
/** Presets of the user's: one marked for Quick Export, one that is not, and one that renders each clip as a file of its own. */
const mine: RenderPreset = {
  id: 'Mine', builtin: false, group: 'user', name: 'Mine', extension: 'mov', quick_export: true,
  settings: { codec: 'dnxhr', quality: 'medium', profile: 'dnxhr_hq', audio: { codec: 'pcm_f32le' } },
};
const kept: RenderPreset = { ...mine, id: 'Kept', name: 'Kept', quick_export: false };
const dailies: RenderPreset = { ...mine, id: 'Dailies', name: 'Dailies', settings: { ...mine.settings, mode: 'clips', clips: { name: '{clip}_{index}' } } };
const everyPreset = [...studio, kept, dailies, mine];

/** What the engine makes of a preset for a timeline, as `render.presets.apply` answers it: here with the key frames of 25 frames a second. */
function appliedOf(preset: RenderPreset, timelineId: string, warnings: RenderPresetWarning[] = []): RenderPresetApplied {
  const settings = { ...preset.settings, timeline: timelineId, ...(preset.keyframe_seconds === undefined ? {} : { keyframe_interval: 13 }) };
  return { preset: preset.name, extension: preset.extension, settings, warnings };
}
const crop: RenderPresetWarning = {
  warning: 'crop', message: 'the picture of the timeline (1920x1080) is cut to its middle to fill 1080x1920',
  timeline: { width: 1920, height: 1080 }, size: { width: 1080, height: 1920 },
};
const enlarged: RenderPresetWarning = { ...crop, warning: 'enlarged', message: 'the picture of the timeline (1920x1080) is enlarged to 1080x1920' };

const settle = () => act(async () => { for (let i = 0; i < 15; i++) await Promise.resolve(); });
const one = (name: string) => document.querySelector<HTMLElement>(`[data-test="${name}"]`);
const text = (name: string) => one(name)?.textContent ?? null;
beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); delete document.body.dataset.overlay; });

/**
 * The dialog over two timelines, Main (1920 by 1080) and Alternate, with an engine that lists `presets` and applies each as the
 * engine would; `refuse` is what it answers `render.presets.apply` instead, where it is given.
 */
async function mount(presets: readonly RenderPreset[] | null = everyPreset, words?: typeof zhCN) {
  const started: (RenderOptions & { name: string })[] = [];
  const state: { refuse: EngineAnswer | null } = { refuse: null };
  const call = vi.fn(async (method: string, params?: Record<string, unknown>): Promise<EngineAnswer> => {
    if (method === 'render.presets.list') return { ok: true, result: presets === null ? {} : { presets, unusable: [] } };
    if (method === 'render.presets.apply') {
      if (state.refuse !== null) return state.refuse;
      const preset = everyPreset.find(each => each.id === params?.preset);
      if (!preset) return { ok: false, error: { code: -32602, message: `there is no render preset ${String(params?.preset)}`, data: { reason: 'missing' } } };
      const vertical = preset.id === 'builtin:douyin_vertical';
      return { ok: true, result: appliedOf(preset, String(params?.timeline), vertical ? [crop, enlarged] : []) };
    }
    return { ok: false, error: { code: -32601, message: `no ${method}`, data: null } };
  });
  const onStart = vi.fn(async (options: RenderOptions & { name: string }): Promise<RenderStart> => { started.push(options); return { kind: 'cancelled' }; });
  const onClose = vi.fn();
  const timelines = [timeline(), { ...timeline([clip('c3')]), id: 't2', name: 'Alternate' }];
  const tree = <RenderDialog timelines={timelines} chosen="t1" marks={null} running={false} bridge={{ call } as unknown as Pick<EngineBridge, 'call'>} onStart={onStart} onClose={onClose} />;
  const view = render(words ? <Words.Provider value={words}>{tree}</Words.Provider> : tree);
  await settle();
  return { ...view, call, onStart, onClose, started, state };
}
const pick = async (id: string) => { fireEvent.click(one(`render-preset-${id}`)!); await settle(); };
const exportTo = async () => { fireEvent.click(one('export-to')!); await settle(); };
const applications = (call: { mock: { calls: unknown[][] } }) => call.mock.calls.filter(([method]) => method === 'render.presets.apply').map(([, params]) => params);

describe('the row of presets of Quick Export', () => {
  it('is not there where the engine lists no preset, and the dialog is as it always was', async () => {
    for (const presets of [null, [], [kept, dailies]]) {
      const { started, unmount } = await mount(presets);
      expect(one('render-presets')).toBeNull();
      expect(one('render-preset-summary')).toBeNull();
      expect((one('codec-h264') as HTMLInputElement).checked).toBe(true);
      expect((one('render-quality') as HTMLSelectElement).value).toBe('high');
      await exportTo();
      expect(started).toEqual([{ timeline: 't1', name: 'Main', codec: 'h264', quality: 'high', subtitle_tracks: [] }]);
      unmount();
    }
  });

  it('is not there without an engine to ask, as the dialog was before it had presets', async () => {
    const onStart = vi.fn(async (): Promise<RenderStart> => ({ kind: 'cancelled' }));
    render(<RenderDialog timelines={[timeline()]} chosen="t1" marks={null} running={false} onStart={onStart} onClose={() => {}} />);
    await settle();
    expect(one('render-presets')).toBeNull();
    await exportTo();
    expect(onStart).toHaveBeenCalledWith({ timeline: 't1', name: 'Main', codec: 'h264', quality: 'high', subtitle_tracks: [] });
  });

  it('offers Custom first, then the presets marked for Quick Export, the studio\'s and the user\'s, each a film of its own kind', async () => {
    const { call } = await mount();
    const row = one('render-presets')!.querySelector('[role="radiogroup"]')!;
    const offered = [...row.querySelectorAll<HTMLElement>('[role="radio"]')].map(each => each.dataset.test);
    expect(offered).toEqual([
      'render-preset-custom', 'render-preset-builtin:bilibili_1080p', 'render-preset-builtin:douyin_vertical', 'render-preset-builtin:youtube_1080p',
      'render-preset-builtin:prores_master', 'render-preset-builtin:h264_master', 'render-preset-builtin:h265_master', 'render-preset-builtin:audio_only',
      // Of the user's: the one marked for Quick Export. One that is not, and one that renders each clip as a file, are of the Deliver page.
      'render-preset-Mine',
    ]);
    expect(text('render-preset-builtin:youtube_1080p')).toBe('YouTube 1080p');
    // Custom is chosen: the codec and the quality are below, and nothing was asked to be applied.
    expect(one('render-preset-custom')!.getAttribute('aria-checked')).toBe('true');
    expect(one('codec-h264')).not.toBeNull();
    expect(one('render-preset-summary')).toBeNull();
    expect(applications(call)).toEqual([]);
    expect(call).toHaveBeenCalledWith('render.presets.list', {});
  });

  it('is shown as a list too, each preset with whose it is', async () => {
    await mount();
    const row = () => one('render-presets')!.querySelector<HTMLElement>('[role="radiogroup"]')!;
    expect(row().dataset.view).toBe('icons');
    expect(one('render-preset-view')!.getAttribute('aria-pressed')).toBe('false');
    expect(one('render-preset-builtin:youtube_1080p')!.querySelector('.caption')).toBeNull();
    expect(one('render-preset-builtin:youtube_1080p')!.title).toBe('YouTube');
    fireEvent.click(one('render-preset-view')!);
    expect(row().dataset.view).toBe('list');
    expect(one('render-preset-view')!.getAttribute('aria-pressed')).toBe('true');
    const whose = (id: string) => one(`render-preset-${id}`)!.querySelector('.caption')!.textContent;
    expect(whose('builtin:bilibili_1080p')).toBe('Bilibili');
    expect(whose('builtin:douyin_vertical')).toBe('Douyin / TikTok');
    expect(whose('builtin:youtube_1080p')).toBe('YouTube');
    expect(whose('builtin:prores_master')).toBe('Master');
    expect(whose('builtin:audio_only')).toBe('Audio');
    expect(whose('Mine')).toBe('My presets');
    fireEvent.click(one('render-preset-view')!);
    expect(row().dataset.view).toBe('icons');
  });
});

describe('a preset of Quick Export that is chosen', () => {
  it('is applied to the timeline by the engine, and the dialog says what it writes and what the engine warns of', async () => {
    const { call } = await mount();
    await pick('builtin:douyin_vertical');
    expect(applications(call)).toEqual([{ preset: 'builtin:douyin_vertical', timeline: 't1' }]);
    expect(one('render-preset-builtin:douyin_vertical')!.getAttribute('aria-checked')).toBe('true');
    expect(one('render-preset-custom')!.getAttribute('aria-checked')).toBe('false');
    // The codec and the quality of Custom give way to what the preset writes.
    expect(one('codec-h264')).toBeNull();
    expect(one('render-quality')).toBeNull();
    expect(text('render-preset-size')).toBe('1080 × 1920');
    expect(text('render-preset-codec')).toBe('H.264');
    expect(text('render-preset-rate')).toBe('8 Mb/s');
    expect(text('render-preset-sound')).toBe('AAC · 256 kb/s');
    expect(one('render-preset-applying')).toBeNull();
    // A vertical preset on a landscape timeline: the middle of it is kept, and the dialog says so, with both sizes.
    expect(text('render-preset-warning-crop')).toBe('This preset fills a picture of another shape than the timeline: the middle of the picture is kept, and the rest is cut away. 1920 × 1080 → 1080 × 1920');
    expect(text('render-preset-warning-enlarged')).toContain('This preset makes the picture larger than the timeline is.');
    // What no platform publishes is said to be recommended.
    expect(text('render-preset-unofficial')).toBe('This platform publishes no upload specification. These are recommended values.');
    expect(one('render-preset-refused')).toBeNull();
  });

  it('exports with the settings that the engine gave, through Save As as Custom does, with the extension of the preset first', async () => {
    const { started, onClose, onStart } = await mount();
    await pick('builtin:youtube_1080p');
    expect(text('render-preset-size')).toBe('1920 × 1080');
    expect(text('render-preset-rate')).toBe('8 Mb/s');
    expect(text('render-preset-sound')).toBe('AAC · 320 kb/s');
    expect(one('render-preset-unofficial')).toBeNull();
    expect(document.querySelector('.render-preset-warning')).toBeNull();
    await exportTo();
    expect(started).toEqual([{
      timeline: 't1', name: 'Main', subtitle_tracks: [], extension: 'mp4',
      codec: 'h264', quality: 'high', profile: 'high', size: { width: 1920, height: 1080, scaling: 'fit' },
      bitrate: { average: 8_000_000, max: 12_000_000 }, keyframe_interval: 13, audio: { codec: 'aac', bitrate: 320000, rate: 48000 },
    }]);
    // Save As was cancelled: the dialog stays, with the preset chosen.
    expect(onClose).not.toHaveBeenCalled();
    expect(one('render-preset-builtin:youtube_1080p')!.getAttribute('aria-checked')).toBe('true');
    // It closes as the export starts.
    onStart.mockResolvedValueOnce({ kind: 'started' });
    await exportTo();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('says of a master that it is of the size of the timeline, at a quality, and of the sound alone that it has no picture', async () => {
    const { started } = await mount();
    await pick('builtin:prores_master');
    expect(text('render-preset-size')).toBe('Same as the timeline');
    expect(text('render-preset-codec')).toBe('ProRes (FFmpeg encoder)');
    expect(text('render-preset-rate')).toBe('High');
    expect(text('render-preset-sound')).toBe('PCM, 24 bits');
    await pick('builtin:audio_only');
    expect(text('render-preset-codec')).toBe('Sound only');
    expect(one('render-preset-rate')).toBeNull();
    expect(text('render-preset-sound')).toBe('PCM, 24 bits');
    await exportTo();
    expect(started).toEqual([{ timeline: 't1', name: 'Main', subtitle_tracks: [], extension: 'wav', video: null, audio: { codec: 'pcm_s24le' } }]);
    // One of the user's, of a codec that the dialog itself does not offer.
    await pick('Mine');
    expect(text('render-preset-codec')).toBe('DNxHR');
    expect(text('render-preset-rate')).toBe('Medium');
    expect(text('render-preset-sound')).toBe('PCM, 32-bit float');
    await exportTo();
    expect(started[1]).toEqual({
      timeline: 't1', name: 'Main', subtitle_tracks: [], extension: 'mov', codec: 'dnxhr', quality: 'medium', profile: 'dnxhr_hq', audio: { codec: 'pcm_f32le' },
    });
  });

  it('is applied again for another timeline, and gives way to Custom as it was', async () => {
    const { call, started } = await mount();
    await pick('builtin:h264_master');
    fireEvent.change(one('render-timeline')!, { target: { value: 't2' } }); await settle();
    expect(applications(call)).toEqual([{ preset: 'builtin:h264_master', timeline: 't1' }, { preset: 'builtin:h264_master', timeline: 't2' }]);
    await exportTo();
    expect(started[0]).toMatchObject({ timeline: 't2', name: 'Alternate', extension: 'mov', codec: 'h264', profile: 'high' });
    // Custom again: the codec and the quality that were chosen before are there, and are what is exported.
    fireEvent.click(one('render-preset-custom')!); await settle();
    expect(one('render-preset-summary')).toBeNull();
    fireEvent.click(one('codec-prores')!);
    await exportTo();
    expect(started[1]).toEqual({ timeline: 't2', name: 'Alternate', codec: 'prores', quality: 'high', subtitle_tracks: [] });
    expect(applications(call)).toHaveLength(2);
  });

  it('says why the engine would not apply it, and exports nothing with it', async () => {
    const { state, started } = await mount();
    state.refuse = { ok: false, error: { code: -32602, message: 'an output of HDR (PQ or HLG) is exported as hevc or prores, in 10 bits: this preset writes h264', data: { reason: 'hdr_codec' } } };
    await pick('builtin:youtube_1080p');
    expect(one('render-preset-refused')!.firstChild!.textContent).toBe('This preset cannot be used with this timeline.');
    expect(one('render-preset-refused')!.querySelector('.caption')!.textContent).toContain('an output of HDR');
    expect(one('render-preset-size')).toBeNull();
    expect((one('export-to') as HTMLButtonElement).disabled).toBe(true);
    await exportTo();
    expect(started).toEqual([]);
    // Another preset that the engine applies is exported with.
    state.refuse = null;
    await pick('builtin:h265_master');
    expect(one('render-preset-refused')).toBeNull();
    expect((one('export-to') as HTMLButtonElement).disabled).toBe(false);
    expect(text('render-preset-codec')).toBe('HEVC (H.265)');
  });

  it('is said in Chinese and Japanese too, the platforms by their own names', async () => {
    const chinese = await mount(everyPreset, zhCN);
    expect(document.getElementById('render-presets-name')!.textContent).toBe('预设');
    expect(text('render-preset-custom')).toBe('自定义');
    fireEvent.click(one('render-preset-view')!);
    expect(one('render-preset-builtin:bilibili_1080p')!.querySelector('.caption')!.textContent).toBe('Bilibili');
    expect(one('render-preset-builtin:h264_master')!.querySelector('.caption')!.textContent).toBe('母版');
    expect(one('render-preset-Mine')!.querySelector('.caption')!.textContent).toBe('我的预设');
    await pick('builtin:douyin_vertical');
    expect(text('render-preset-warning-crop')).toContain('这个预设的画面形状和时间线不同：只保留画面中间，其余部分会被裁掉。');
    expect(text('render-preset-unofficial')).toBe('这个平台没有公布上传规格，这里用的是推荐值。');
    await pick('builtin:prores_master');
    expect(text('render-preset-size')).toBe('与时间线相同');
    expect(text('render-preset-sound')).toBe('PCM 24 位');
    chinese.unmount();
    await mount(everyPreset, ja);
    expect(text('render-preset-custom')).toBe('カスタム');
    await pick('builtin:audio_only');
    expect(text('render-preset-codec')).toBe('音声のみ');
  });
});

describe('what Quick Export works out of the presets', () => {
  it('offers those marked for it that write one film or the sound alone, and nothing that is no preset', () => {
    expect(quickPresets({ presets: everyPreset }).map(preset => preset.id)).toEqual([
      'builtin:bilibili_1080p', 'builtin:douyin_vertical', 'builtin:youtube_1080p', 'builtin:prores_master', 'builtin:h264_master',
      'builtin:h265_master', 'builtin:audio_only', 'Mine',
    ]);
    expect(quickPresets({ presets: [{ ...mine, settings: { codec: 'vp9', quality: 'high' } }, null, 'Mine', { ...mine, id: '' }] })).toEqual([]);
    for (const none of [null, undefined, {}, { presets: 'all' }, []]) expect(quickPresets(none)).toEqual([]);
  });

  it('says the size, the codec, the rate of bits or the quality, and the sound of what a preset gave', () => {
    expect(presetFacts(builtin('youtube_4k').settings)).toEqual({
      size: { width: 3840, height: 2160 }, codec: 'h264', megabits: '40', quality: null, sound: { codec: 'aac', kilobits: 320 },
    });
    expect(presetFacts(builtin('youtube_720p').settings).megabits).toBe('5');
    expect(presetFacts(builtin('h265_master').settings)).toEqual({ size: null, codec: 'hevc', megabits: null, quality: 'high', sound: { codec: 'aac', kilobits: 320 } });
    expect(presetFacts(builtin('audio_only').settings)).toEqual({ size: null, codec: null, megabits: null, quality: null, sound: { codec: 'pcm_s24le', kilobits: null } });
    expect(presetFacts({ codec: 'av1', quality: 'small' })).toEqual({ size: null, codec: 'av1', megabits: null, quality: 'small', sound: { codec: null, kilobits: null } });
    expect([7_500_000, 11_200_000, 100_000, 60_000_000].map(megabitsOf)).toEqual(['7.5', '11.2', '0.1', '60']);
  });

  it('asks for an export of the settings given, with the range marked and the subtitle tracks checked', () => {
    const applied = appliedOf(builtin('bilibili_4k'), 't1');
    expect(quickOptions(applied, { name: 'Main', subtitle_tracks: ['s1'], range: { from: 10, to: 50 } })).toEqual({
      ...applied.settings, name: 'Main', subtitle_tracks: ['s1'], extension: 'mp4', range: { from: 10, to: 50 },
    });
    const whole = quickOptions(applied, { name: 'Main', subtitle_tracks: [], range: null });
    expect(whole).not.toHaveProperty('range');
    expect(whole.timeline).toBe('t1');
    expect(whole.codec).toBe('hevc');
  });
});
