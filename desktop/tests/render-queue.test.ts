/**
 * The render queue and the render presets as the page reads them (plan of phase 5, T9 and T10). The presets of the studio are one
 * table in the engine: the page has no copy of it, and is tested here against the file that the engine's tests keep of it
 * (`render_presets::tests`), so that a preset that the engine gains or changes is one that the page reads.
 */
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import {
  isRenderJob, isRenderPreset, isRenderPresetSettings, jobEnded, jobOf, latestQueue, quickExportPresets, RENDER_JOB_STATUSES,
  RENDER_PRESET_GROUPS, utcOffset, type RenderJob, type RenderPreset, type RenderPresetApplied, type RenderQueue,
} from '../src/studio/render/queue';

const table = JSON.parse(
  readFileSync(new URL('../../engine/crates/server/tests/data/render-presets.json', import.meta.url), 'utf8'),
) as { presets: unknown[] };
const presets = table.presets as RenderPreset[];
const studio = (key: string): RenderPreset => {
  const found = presets.find(preset => preset.id === `builtin:${key}`);
  if (!found) throw new Error(`The engine has no preset ${key}.`);
  return found;
};

describe('the render presets of the studio, as the engine has them', () => {
  it('are each a preset that the page reads', () => {
    expect(table.presets.length).toBe(15);
    for (const preset of table.presets) expect(isRenderPreset(preset), JSON.stringify(preset)).toBe(true);
    expect(presets.every(preset => preset.builtin && preset.id.startsWith('builtin:') && preset.official !== undefined)).toBe(true);
    expect(new Set(presets.map(preset => preset.id)).size).toBe(presets.length);
    expect(new Set(presets.map(preset => preset.name)).size).toBe(presets.length);
    // Every group that the page knows but the user's has presets, and there is no other.
    expect([...new Set(presets.map(preset => preset.group))].sort()).toEqual(RENDER_PRESET_GROUPS.filter(group => group !== 'user').sort());
  });

  it('are the platforms, the masters and the sound alone that were asked for', () => {
    const youtube = studio('youtube_1080p');
    expect(youtube.extension).toBe('mp4');
    expect(youtube.settings).toEqual({
      codec: 'h264', quality: 'high', profile: 'high', size: { width: 1920, height: 1080, scaling: 'fit' },
      bitrate: { average: 8_000_000, max: 12_000_000 }, audio: { codec: 'aac', bitrate: 320000, rate: 48000 },
    });
    expect(youtube.high_rate_bitrate).toEqual({ average: 12_000_000, max: 18_000_000 });
    expect(youtube.keyframe_seconds).toBe(0.5);
    expect(youtube.official).toBe(true);
    // Each size of YouTube has its AV1 beside it, of the same size and rates.
    for (const size of ['720p', '1080p', '1440p', '4k']) {
      const [h264, av1] = [studio(`youtube_${size}`), studio(`youtube_${size}_av1`)];
      expect(av1.settings.codec).toBe('av1');
      expect(av1.settings.size).toEqual(h264.settings.size);
      expect(av1.settings.bitrate).toEqual(h264.settings.bitrate);
      expect(av1.official).toBe(false);
    }
    // A vertical preset fills: a landscape timeline is cut to its middle.
    const vertical = studio('douyin_vertical');
    expect(vertical.settings.size).toEqual({ width: 1080, height: 1920, scaling: 'fill' });
    // What no platform publishes says so.
    for (const key of ['douyin_vertical', 'bilibili_1080p', 'bilibili_4k']) {
      expect(studio(key).official).toBe(false);
      expect(studio(key).note).toBeTruthy();
    }
    expect(studio('bilibili_4k').settings.size).toEqual({ width: 3840, height: 2160, scaling: 'fit' });
    // The masters are of the size of the timeline.
    const prores = studio('prores_master');
    expect(prores.extension).toBe('mov');
    expect(prores.settings).toEqual({ codec: 'prores', quality: 'high', profile: 'hq', audio: { codec: 'pcm_s24le' } });
    expect(studio('h264_master').settings.size).toBeUndefined();
    expect(studio('h265_master').settings.codec).toBe('hevc');
    const sound = studio('audio_only');
    expect(sound.extension).toBe('wav');
    expect(sound.settings).toEqual({ video: null, audio: { codec: 'pcm_s24le' } });
    // No Instagram, no Vimeo.
    expect(presets.some(preset => /instagram|vimeo/i.test(`${preset.id} ${preset.name}`))).toBe(false);
    expect(quickExportPresets(presets).map(preset => preset.id)).toEqual([
      'builtin:bilibili_1080p', 'builtin:douyin_vertical', 'builtin:youtube_1080p',
      'builtin:prores_master', 'builtin:h264_master', 'builtin:h265_master', 'builtin:audio_only',
    ]);
  });

  it('is no preset where it holds what is of one export, or what the engine does not read', () => {
    const good = studio('youtube_1080p');
    const mine: RenderPreset = { ...good, id: 'Mine', builtin: false, group: 'user', official: undefined, name: 'Mine' };
    expect(isRenderPreset(mine)).toBe(true);
    const withSettings = (settings: Record<string, unknown>) => ({ ...mine, settings: { ...mine.settings, ...settings } });
    for (const bad of [
      { ...mine, id: '' },
      { ...mine, id: 'builtin:mine' },
      { ...mine, group: 'vimeo' },
      { ...mine, group: 'youtube' },
      { ...good, group: 'user' },
      { ...mine, name: '' },
      { ...mine, extension: 'MP4' },
      { ...mine, extension: 'm p4' },
      { ...mine, quick_export: undefined },
      { ...mine, keyframe_seconds: 0 },
      { ...mine, high_rate_bitrate: { average: 12_000_000, max: 1 } },
      { ...mine, settings: { codec: 'h264', quality: 'high' }, high_rate_bitrate: { average: 12_000_000 } },
      withSettings({ keyframe_interval: 50 }),
      withSettings({ timeline: 't1' }),
      withSettings({ path: 'C:/film.mp4' }),
      withSettings({ start_timecode: '01:00:00:00' }),
      withSettings({ codec: 'vp9' }),
      withSettings({ quality: 'best' }),
      withSettings({ profile: 'extreme' }),
      withSettings({ size: { width: 1921, height: 1080 } }),
      withSettings({ size: { width: 1920, height: 1080, scaling: 'zoom' } }),
      withSettings({ bitrate: { average: 0 } }),
      withSettings({ audio: { bus: 'B1' } }),
      withSettings({ video: null }),
      // What is of one computer or of one timeline: the picture of a watermark, the tracks of clips.
      withSettings({ burn_in: { watermark: { image: 'watermark-1' } } }),
      withSettings({ clips: { tracks: ['V1'] } }),
      withSettings({ rate_conversion: 'blend' }),
      withSettings({ rate: { num: 0, den: 1 } }),
      withSettings({ subtitle_formats: ['ass'] }),
      withSettings({ subtitle_formats: [] }),
      withSettings({ mode: 'each' }),
      withSettings({ hdr: 'measure' }),
      { ...mine, settings: { codec: 'h264' } },
      { ...mine, settings: {} },
      null, 'preset', [],
    ]) expect(isRenderPreset(bad), JSON.stringify(bad)).toBe(false);
    expect(isRenderPresetSettings({ video: null })).toBe(true);
    expect(isRenderPresetSettings({ video: null, audio: { codec: 'aac', bitrate: 192000 } })).toBe(true);
    expect(isRenderPresetSettings({ video: 1 })).toBe(false);
    // What else an export takes, a preset may hold.
    expect(isRenderPresetSettings({
      codec: 'dnxhr', quality: 'high', profile: 'dnxhr_hq', rate: { num: 30000, den: 1001 }, rate_conversion: 'blend',
      subtitle_formats: ['srt', 'embedded'], burn_in: { watermark: { text: 'Draft', anchor: 'top_right' }, data: { timecode: true } },
      hdr: { light: 'measure' }, mode: 'clips', clips: { name: '{clip}_{index}', handles: 12 },
    })).toBe(true);
  });
});

describe('the render queue, as the page reads it', () => {
  const job: RenderJob = {
    id: 'job-1', name: 'Timeline 1', kind: 'timeline', utc_offset: 480, status: 'queued', added: '2026-11-20T07:30:45Z',
    settings: { timeline: 't1', path: 'C:/Exports/{timeline}.mp4', codec: 'h264', quality: 'high' },
    output: 'C:/Exports/Timeline 1.mp4',
  };
  const queue = (serial: number, jobs: RenderJob[] = [job]): RenderQueue => ({ jobs, running: false, serial });

  it('reads a job, and says what is none', () => {
    expect(isRenderJob(job)).toBe(true);
    const done: RenderJob = {
      ...job, status: 'done', started: '2026-11-20T07:31:00Z', ended: '2026-11-20T07:31:06Z', revision: 42,
      progress: { frame: 250, frames: 250, fps: 48.2 },
      result: { path: 'C:/Exports/Timeline 1.mp4', bytes: 1024, frame: 250, frames: 250, fps: 48.2, encoder: 'h264_nvenc' },
    };
    expect(isRenderJob(done)).toBe(true);
    expect(isRenderJob({ ...job, kind: 'photos', settings: { photos: ['p1'], folder: 'C:/Exports', format: 'jpeg' } })).toBe(true);
    // A job of clips: its folder, and the films that it writes.
    const clips: RenderJob = {
      ...job, output: 'C:/Exports', files: ['C:/Exports/Cut_a_001.mov', 'C:/Exports/Cut_b_002.mov'],
      settings: { timeline: 't1', path: 'C:/Exports/{timeline}_{clip}_{index}.mov', codec: 'prores', quality: 'high', mode: 'clips' },
    };
    expect(isRenderJob(clips)).toBe(true);
    expect(isRenderJob({ ...clips, files: [1] })).toBe(false);
    expect(isRenderJob({ ...clips, files: 'C:/Exports' })).toBe(false);
    for (const bad of [
      { ...job, status: 'paused' }, { ...job, kind: 'clips' }, { ...job, settings: null }, { ...job, id: 1 },
      { ...job, added: undefined }, { ...job, revision: -1 }, { ...job, error: 5 }, null,
    ]) expect(isRenderJob(bad), JSON.stringify(bad)).toBe(false);
    for (const status of RENDER_JOB_STATUSES) {
      expect(isRenderJob({ ...job, status })).toBe(true);
      expect(jobEnded({ status })).toBe(status !== 'queued' && status !== 'rendering');
    }
  });

  it('keeps the later of two tellings, whatever order they come in', () => {
    expect(latestQueue(null, queue(3))).toEqual(queue(3));
    expect(latestQueue(queue(3), queue(4, []))).toEqual(queue(4, []));
    expect(latestQueue(queue(5), queue(4, []))).toEqual(queue(5));
    // The same serial is the same table: what is told stands.
    expect(latestQueue(queue(5), queue(5, []))).toEqual(queue(5, []));
  });

  it('makes a job of a preset applied to a timeline', () => {
    const applied: RenderPresetApplied = {
      preset: 'YouTube 1080p', extension: 'mp4', warnings: [],
      settings: { ...studio('youtube_1080p').settings, timeline: 't1', keyframe_interval: 13 },
    };
    expect(jobOf(applied, 'C:/Exports/{timeline}_{preset}.mp4')).toEqual({
      preset: 'YouTube 1080p',
      settings: { ...applied.settings, path: 'C:/Exports/{timeline}_{preset}.mp4' },
    });
    const ranged = jobOf(applied, 'C:/Exports/cut.mp4', { name: 'The cut', range: { from: 0, to: 250 }, replace: true, subtitle_tracks: ['S1'] });
    expect(ranged.name).toBe('The cut');
    expect(ranged.settings).toEqual({
      ...applied.settings, path: 'C:/Exports/cut.mp4', range: { from: 0, to: 250 }, replace: true, subtitle_tracks: ['S1'],
    });
    expect('name' in ranged.settings).toBe(false);
  });

  it('says how far the clock here is ahead of UTC, in minutes', () => {
    const now = new Date('2026-11-20T07:30:45Z');
    expect(utcOffset(now)).toBe(-now.getTimezoneOffset());
    expect(utcOffset()).toBeGreaterThanOrEqual(-720);
    expect(utcOffset()).toBeLessThanOrEqual(840);
  });
});
