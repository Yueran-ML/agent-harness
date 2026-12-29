// @vitest-environment jsdom
/**
 * The Deliver page (`src/studio/pages/DeliverPage.tsx`, `src/studio/deliver/`): what its Render Settings offer for the file and
 * the codec chosen, what a preset fills and keeps, what Add to Render Queue hands the shell, the name of the file as the engine
 * makes it beforehand, the panel of HDR Vivid in its HDR section, the render range, and the Render Queue as the engine tells
 * of it, with what each of its buttons asks.
 */
import { readFileSync } from 'node:fs';
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { appliedTo } from '../src/studio/deliver/mockDeliver';
import { expectRendererRequest } from './rendererRequests';
import { NAME_DELAY_MS } from '../src/studio/deliver/useNamePreview';
import { cannedPreview } from '../src/studio/deliver/vivid/canned';
import { targetCode } from '../src/studio/deliver/vivid/model';
import { PREVIEW_DELAY_MS } from '../src/studio/deliver/vivid/useVividPreview';
import { clockText, movedBefore, movedBy, progressOf, refusalWords } from '../src/studio/deliver/RenderQueue';
import { heldRange, withIn, withOut } from '../src/studio/deliver/RangeBar';
import { EngineError, type ColorSettings, type EngineEvent, type RenderVivid, type SubtitleTrack, type Timeline } from '../src/studio/engine';
import { DeliverPage, fileForSeveral, outputIsPq } from '../src/studio/pages/DeliverPage';
import type { QueueNameAsked, QueueNamed, RenderJob, RenderPreset, RenderQueue } from '../src/studio/render/queue';
import type { MonitorControls } from '../src/studio/useMonitor';
import { likeABrowser } from './mounted';
import { blockOf } from './stylesheet';
import { clip, media, timeline as fixtureTimeline } from './timeline-fixture';

const presets: RenderPreset[] = JSON.parse(readFileSync('../engine/crates/server/tests/data/render-presets.json', 'utf8')).presets;

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); delete document.body.dataset.overlay; });
const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });

const subtitles = (id: string, enabled: boolean): SubtitleTrack => ({ id, kind: 'subtitle', name: id, language: 'en', enabled, locked: false, cues: [] });
/** A timeline of a hundred frames at 25 a second, with a subtitle track that is shown and one that is not. */
const film = (): Timeline => {
  const base = fixtureTimeline([clip('c1', 0, 100)]);
  return { ...base, tracks: [...base.tracks, subtitles('S1', true), subtitles('S2', false)] };
};
const job = (id: string, status: RenderJob['status'], more: Partial<RenderJob> = {}): RenderJob => ({
  id, name: `Cut ${id}`, kind: 'timeline', settings: { timeline: 't1', path: `C:\\Exports\\${id}.mp4`, codec: 'h264', quality: 'high' }, utc_offset: 0, status,
  output: `C:\\Exports\\${id}.mp4`, added: '2026-11-21T00:00:00Z', ...more,
});

/** What the shell answers of the name of a job: nothing in its way, in a folder that is known, unless a test says otherwise. */
const named = (more: Partial<QueueNamed> = {}): QueueNamed => ({ name: null, files: more.name ? [more.name] : [], exists: [], duplicate: null, variables: [], placed: true, ...more });

function setup(given: {
  personal?: RenderPreset; queue?: RenderQueue; frame?: number; color?: Partial<ColorSettings>; selected?: Timeline | null;
  /** What the shell answers of the name of a job; without it the shell has no such call, as the replay of an older shell has none. */
  name?: (asked: QueueNameAsked) => Promise<unknown>;
} = {}) {
  const catalog = given.personal ? [...presets, given.personal] : presets;
  const selected = given.selected === undefined ? film() : given.selected;
  const listeners = new Set<(event: EngineEvent) => void>();
  const monitor = {
    monitor: 'timeline', state: { monitor: 'timeline', timeline: selected?.id ?? null, frame: given.frame ?? 0, shown: 0, playing: false, speed: 1, last: 99, exact: true, sound: 'off', source: null, proxies: true, late: 0 },
    rate: { num: 25, den: 1 }, frame: given.frame ?? 0, last: 99, loaded: true, held: false, context: () => ({ playing: false, speed: 1, fps: 25, last: 99 }),
    run: vi.fn(), seek: vi.fn(), drag: vi.fn(), proxies: vi.fn(),
  } as unknown as MonitorControls;
  const refusals = new Map<string, { code: number; message: string; data: unknown }>();
  const call = vi.fn(async (method: string, params?: Record<string, unknown>, _context?: unknown) => {
    const refusal = refusals.get(method);
    if (refusal) return { ok: false as const, error: refusal };
    if (method === 'render.queue.list') return { ok: true as const, result: given.queue ?? { jobs: [], running: false, serial: 1 } };
    if (method === 'render.presets.list') return { ok: true as const, result: { presets: catalog, unusable: [] } };
    if (method === 'render.presets.apply') return { ok: true as const, result: appliedTo(catalog.find(each => each.id === params!.preset)!, selected!) };
    if (method === 'render.presets.rename') return { ok: true as const, result: { ...given.personal, name: params!.name } };
    if (method === 'render.presets.save') return { ok: true as const, result: { id: params!.name, builtin: false, group: 'user', name: params!.name, extension: params!.extension, settings: params!.settings, quick_export: params!.quick_export } };
    if (method === 'audio.standards') return { ok: true as const, result: { standards: [{ id: 'ebu-r128', name: 'EBU R128', target: -23 }, { id: 'spotify', name: 'Spotify', target: -14 }] } };
    if (method === 'render.hdr.preview') return { ok: true as const, result: cannedPreview(params ?? {}) };
    return { ok: true as const, result: {} };
  });
  const shell = {
    addToQueue: vi.fn(async (_asked: unknown) => ({ ok: true as const, result: { jobs: [], folder: { folder: 'folder-1', path: 'C:\\Exports' } } })),
    changeQueueJob: vi.fn(async (_asked: unknown) => ({ ok: true as const, result: job('job-1', 'queued') })),
    chooseDeliverFolder: vi.fn(async (_asked: unknown) => ({ ok: true as const, result: { folder: 'folder-2', path: 'D:\\Masters' } })),
    chooseWatermark: vi.fn(async (_asked: unknown) => ({ ok: true as const, result: { image: 'watermark-1', name: 'logo.png' } })),
    revealQueueJob: vi.fn(async (_job: string) => true),
    importRenderPresets: vi.fn<NonNullable<EngineBridge['importRenderPresets']>>(async () => ({ ok: true, result: null })),
    exportRenderPresets: vi.fn(async (_asked: unknown) => ({ ok: true as const, result: { path: 'C:\\x.json', presets: 1 } })),
    ...(given.name === undefined ? {} : { nameQueueJob: given.name }),
  };
  const bridge = {
    call, onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    viewRect: vi.fn(async () => {}), viewShow: vi.fn(async () => {}), ...shell,
  } as unknown as EngineBridge;
  const onSelect = vi.fn();
  const view = render(<DeliverPage bridge={bridge} native={false} session={1} revision={7} language="en" media={[media]} timelines={selected ? [selected] : []} selected={selected}
    onSelect={onSelect} timelineMonitor={monitor} color={given.color as ColorSettings | undefined} noticeOf={() => null} onRetry={() => {}} onProblem={() => {}} />);
  const tell = (method: string, params: unknown) => act(() => { for (const listener of [...listeners]) listener({ kind: 'notification', session: 1, method, params }); });
  const asked = (method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params);
  return { ...view, call, shell, refusals, tell, asked, monitor, onSelect };
}
const field = <T extends HTMLElement = HTMLInputElement>(name: string) => document.querySelector<T>(`[data-test="${name}"]`)!;
const select = (name: string) => field<HTMLSelectElement>(name);
const choose = (name: string, value: string) => fireEvent.change(select(name), { target: { value } });
const options = (name: string) => [...select(name).options].map(option => option.value);
const tab = (name: string) => fireEvent.click(field(`deliver-tab-${name}`));
/** What the shell was last asked to add: the jobs, as the page gave them. */
const added = (shell: { addToQueue: ReturnType<typeof vi.fn> }) => (shell.addToQueue.mock.calls.at(-1)![0] as { folder: string | null; jobs: { options: Record<string, unknown>; file: string; extension: string; [key: string]: unknown }[] });
const jobs = () => [...document.querySelectorAll<HTMLElement>('[data-job]')];
const card = (id: string) => document.querySelector<HTMLElement>(`[data-job="${id}"]`)!;

describe('the Deliver page', () => {
  it('shows the settings, the queue and the timeline of the studio, showing only, and reads the queue and the presets once', async () => {
    const { call } = setup();
    await settle();
    expect(screen.getByRole('region', { name: 'Render settings' })).toBeDefined();
    expect(screen.getByRole('region', { name: 'Render Queue' })).toBeDefined();
    expect(field('deliver-queue-none').textContent).toBe('No job in the render queue');
    expect(document.querySelector<HTMLElement>('.timeline')!.dataset.readOnly).toBe('true');
    // A timeline that only shows has no tool bar, and its clips are not chosen.
    expect(document.querySelector('.timeline-toolbar')).toBeNull();
    fireEvent.pointerDown(document.querySelector('[data-clip="c1"]')!, { button: 0, clientX: 200, clientY: 50 });
    expect(document.querySelector('[data-clip="c1"]')!.getAttribute('aria-selected')).toBe('false');
    expect(call.mock.calls.map(([method]) => method).filter(method => method.startsWith('render.')).sort()).toEqual(['render.presets.list', 'render.queue.list']);
    // The presets of the studio in their groups, and Custom.
    expect([...select('deliver-preset').querySelectorAll('optgroup')].map(group => group.label)).toEqual(['Bilibili presets', 'Douyin and TikTok presets', 'YouTube presets', 'Masters', 'Audio only']);
    expect(select('deliver-preset').value).toBe('');
    expect(field('deliver-preview').textContent).toBe('{timeline}.mp4');
  });

  it('offers only what the file and the codec chosen take', async () => {
    setup();
    await settle();
    expect(options('deliver-format')).toEqual(['mp4', 'mov', 'mxf']);
    expect(options('deliver-codec')).toEqual(['h264', 'hevc', 'av1']);
    expect(options('deliver-profile')).toEqual(['auto', 'baseline', 'main', 'high']);
    expect(options('deliver-encoder')).toEqual(['auto', 'h264_nvenc', 'h264_qsv', 'h264_amf', 'h264_mf']);
    expect(field('deliver-b-frames')).not.toBeNull();
    // ProRes is named with its encoder, is in a .mov, and has no rate of bits, no key frames and no B-frames.
    choose('deliver-format', 'mov');
    expect(options('deliver-codec')).toEqual(['h264', 'hevc', 'prores', 'dnxhr']);
    choose('deliver-codec', 'prores');
    expect(select('deliver-codec').selectedOptions[0].textContent).toBe('ProRes (FFmpeg encoder)');
    expect(options('deliver-profile')).toEqual(['auto', 'proxy', 'lt', '422', 'hq', '4444', '4444xq']);
    expect(select('deliver-rate-control').querySelector<HTMLOptionElement>('option[value="bitrate"]')!.disabled).toBe(true);
    expect(field('deliver-keyframes-mode')).toBeNull();
    expect(field('deliver-b-frames')).toBeNull();
    // Alpha is of 4444 alone.
    expect(field('deliver-alpha')).toBeNull();
    choose('deliver-profile', '4444');
    expect(field('deliver-alpha')).not.toBeNull();
    // An .mxf holds DNxHR, PCM of 24 bits at 48 kHz, and no track of subtitles.
    choose('deliver-format', 'mxf');
    expect(options('deliver-codec')).toEqual(['dnxhr']);
    tab('audio');
    expect(options('deliver-sound-codec')).toEqual(['auto', 'pcm_s24le']);
    expect(field('deliver-sound-rate')).toBeNull();
    expect(field('deliver-sound-bitrate')).toBeNull();
    tab('file');
    expect([...field<HTMLElement>('deliver-subtitle-formats').querySelectorAll('input')].map(each => each.dataset.test)).toEqual(['deliver-subtitles-srt', 'deliver-subtitles-vtt', 'deliver-subtitles-burned']);
    // The sound alone: the files of the sound, and nothing of a picture.
    tab('video');
    fireEvent.click(field('deliver-video'));
    expect(options('deliver-format')).toEqual(['wav', 'm4a', 'flac', 'mp3', 'opus']);
    expect(field('deliver-codec')).toBeNull();
    expect(field<HTMLInputElement>('deliver-mode-clips').disabled).toBe(true);
  });

  it('fills the form by a preset applied to the timeline, and says where its picture is cropped', async () => {
    const { asked } = setup();
    await settle();
    choose('deliver-preset', 'builtin:youtube_1080p');
    await settle();
    expect(asked('render.presets.apply')).toEqual([{ preset: 'builtin:youtube_1080p', timeline: 't1' }]);
    expectRendererRequest('render.presets.apply', asked('render.presets.apply')[0]);
    expect(select('deliver-codec').value).toBe('h264');
    expect(select('deliver-profile').value).toBe('high');
    expect(select('deliver-size').value).toBe('1920x1080');
    expect(select('deliver-rate-control').value).toBe('bitrate');
    expect(field('deliver-bitrate').value).toBe('8000');
    expect(field('deliver-bitrate-max').value).toBe('12000');
    // A key frame every half second of 25 frames.
    expect(field('deliver-keyframes').value).toBe('13');
    expect(field('deliver-preset-note').textContent).toContain('YouTube');
    expect(document.querySelector('[data-test^="deliver-warning"]')).toBeNull();
    // A vertical preset on a landscape timeline keeps the middle of the picture: it is said.
    choose('deliver-preset', 'builtin:douyin_vertical');
    await settle();
    expect(field<HTMLElement>('deliver-warning-crop').textContent).toContain('the middle of the picture is kept');
    expect(field<HTMLElement>('deliver-warning-crop').textContent).toContain('1920 × 1080 → 1080 × 1920');
    expect(select('deliver-scaling').value).toBe('fill');
    // A preset of the sound alone.
    choose('deliver-preset', 'builtin:audio_only');
    await settle();
    expect(select('deliver-format').value).toBe('wav');
    expect(field<HTMLInputElement>('deliver-video').checked).toBe(false);
    // Custom leaves the form as it is, and names no preset.
    choose('deliver-preset', '');
    expect(select('deliver-format').value).toBe('wav');
  });

  it('hands the shell a job of what the form asks, into the folder that the shell named, and keeps that folder', async () => {
    const { shell } = setup();
    await settle();
    expect(field<HTMLElement>('deliver-folder').textContent).toBe('Asked for when the job is added');
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(shell.addToQueue).toHaveBeenCalledTimes(1);
    expect(shell.addToQueue.mock.calls[0][0]).toEqual({
      language: 'en', folder: 'folder-2', utc_offset: expect.any(Number),
      // The subtitle track that the timeline shows goes out, as SRT, until another is checked.
      jobs: [{ options: { timeline: 't1', subtitle_tracks: ['S1'], codec: 'h264', quality: 'high' }, file: '{timeline}', extension: 'mp4' }],
    });
    // The folder that the shell asked for is kept, and named to it the next time.
    expect(field<HTMLElement>('deliver-folder').textContent).toBe('C:\\Exports');
    fireEvent.change(field('deliver-job-name'), { target: { value: ' Final ' } });
    fireEvent.change(field('deliver-file-name'), { target: { value: '{timeline}_{resolution}' } });
    fireEvent.click(field('deliver-replace'));
    choose('deliver-preset', 'builtin:prores_master');
    await settle();
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(added(shell)).toMatchObject({ folder: 'folder-1', jobs: [{
      options: { timeline: 't1', codec: 'prores', quality: 'high', profile: 'hq', audio: { codec: 'pcm_s24le' } },
      file: '{timeline}_{resolution}', extension: 'mov', replace: true, name: 'Final', preset: 'ProRes Master',
    }] });
    // Browse names another folder.
    fireEvent.click(field('deliver-browse'));
    await settle();
    expect(shell.chooseDeliverFolder).toHaveBeenCalledWith({ language: 'en' });
    expect(field<HTMLElement>('deliver-folder').textContent).toBe('D:\\Masters');
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(added(shell).folder).toBe('folder-2');
  });

  it('adds a job of each preset checked at once, each named after its preset', async () => {
    const { shell, asked } = setup();
    await settle();
    fireEvent.click(field('deliver-several'));
    expect(field<HTMLButtonElement>('deliver-add').disabled).toBe(true);
    const list = within(field<HTMLElement>('deliver-several-list'));
    fireEvent.click(list.getByRole('checkbox', { name: 'YouTube 1080p' }));
    fireEvent.click(list.getByRole('checkbox', { name: 'ProRes Master' }));
    expect(field('deliver-add').textContent).toBe('Add to Render Queue (2)');
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(asked('render.presets.apply')).toEqual([{ preset: 'builtin:youtube_1080p', timeline: 't1' }, { preset: 'builtin:prores_master', timeline: 't1' }]);
    expect(added(shell).jobs.map(each => [each.preset, each.file, each.extension, each.options.codec])).toEqual([
      ['YouTube 1080p', '{timeline}_{preset}', 'mp4', 'h264'], ['ProRes Master', '{timeline}_{preset}', 'mov', 'prores'],
    ]);
    expect(fileForSeveral('{timeline}_{Preset}')).toBe('{timeline}_{Preset}');
    expect(fileForSeveral('{timeline}_{counter}')).toBe('{timeline}_{counter}');
    expect(fileForSeveral('cut')).toBe('cut_{preset}');
  });

  it('says what stands in the way of a job, and what the engine refused of one', async () => {
    const { shell } = setup();
    await settle();
    fireEvent.change(field('deliver-file-name'), { target: { value: 'a/b' } });
    expect(field<HTMLElement>('deliver-problems').textContent).toBe('Name the file, without a folder');
    expect(field<HTMLButtonElement>('deliver-add').disabled).toBe(true);
    fireEvent.change(field('deliver-file-name'), { target: { value: '{timeline}_{shot}' } });
    expect(field<HTMLElement>('deliver-problems').textContent).toBe('The name holds a variable that the queue does not fill');
    // A variable is put at the end of the name from the list.
    fireEvent.change(field('deliver-file-name'), { target: { value: 'cut_' } });
    choose('deliver-variable', 'date');
    expect(field('deliver-file-name').value).toBe('cut_{date}');
    expect(field('deliver-problems')).toBeNull();
    shell.addToQueue.mockResolvedValueOnce({ ok: false, error: { code: -32001, message: 'C:\\Exports\\cut.mp4 is there already', data: { reason: 'exists', index: 0, path: 'C:\\Exports\\cut.mp4' } } } as never);
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(field<HTMLElement>('deliver-queue-problem').textContent).toContain('A file of that name is there already');
    // A dialog that was cancelled adds nothing, and says nothing.
    shell.addToQueue.mockResolvedValueOnce({ ok: true, result: null } as never);
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(field('deliver-queue-problem')).toBeNull();
    // A start timecode is one at the frame rate of the film.
    tab('advanced');
    expect(field('deliver-start-timecode').placeholder).toBe('00:00:00:00');
    fireEvent.change(field('deliver-start-timecode'), { target: { value: '01:00:00:25' } });
    expect(field<HTMLElement>('deliver-problems').textContent).toContain('The start timecode is not a timecode');
    fireEvent.change(field('deliver-start-timecode'), { target: { value: '01:00:00;00' } });
    expect(field<HTMLElement>('deliver-problems').textContent).toContain('The start timecode is not a timecode');
    fireEvent.change(field('deliver-start-timecode'), { target: { value: '01:00:00:24' } });
    expect(field('deliver-problems')).toBeNull();
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(added(shell).jobs[0].options.start_timecode).toBe('01:00:00:24');
  });

  it('renders the entire timeline, or from an In to an Out point set at the playhead, typed or cleared', async () => {
    const { shell, monitor } = setup({ frame: 30 });
    await settle();
    expect(field<HTMLInputElement>('deliver-range-whole').checked).toBe(true);
    expect(field('deliver-range-duration').textContent).toBe('Duration 00:00:04:00');
    fireEvent.keyDown(document.body, { key: 'i' });
    expect(field<HTMLInputElement>('deliver-range-marked').checked).toBe(true);
    expect(field('deliver-in').value).toBe('00:00:01:05');
    expect(field('deliver-out').value).toBe('00:00:03:24');
    // The Out point is typed as the last frame rendered.
    fireEvent.change(field('deliver-out'), { target: { value: '00:00:02:00' } });
    fireEvent.keyDown(field('deliver-out'), { key: 'Enter' });
    expect(field('deliver-range-duration').textContent).toBe('Duration 00:00:00:21');
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(added(shell).jobs[0].options.range).toEqual({ from: 30, to: 51 });
    // What is no timecode is not taken.
    fireEvent.change(field('deliver-in'), { target: { value: 'soon' } });
    fireEvent.keyDown(field('deliver-in'), { key: 'Enter' });
    expect(field('deliver-in').getAttribute('aria-invalid')).toBe('true');
    fireEvent.keyDown(field('deliver-in'), { key: 'Escape' });
    expect(field('deliver-in').value).toBe('00:00:01:05');
    // The thumbs of the strip are sliders that the arrows move by a frame; a press on the strip moves the playhead.
    const out = field<HTMLElement>('deliver-range-out');
    expect(out.getAttribute('aria-valuetext')).toBe('00:00:02:00');
    fireEvent.keyDown(out, { key: 'ArrowRight' });
    expect(field('deliver-out').value).toBe('00:00:02:01');
    fireEvent.keyDown(field<HTMLElement>('deliver-range-in'), { key: 'Home' });
    expect(field('deliver-in').value).toBe('00:00:00:00');
    fireEvent.click(field('deliver-mark-out'));
    expect(field('deliver-out').value).toBe('00:00:01:05');
    expect(monitor.seek).not.toHaveBeenCalled();
    // Alt+X renders the entire timeline again.
    fireEvent.keyDown(document.body, { key: 'x', altKey: true });
    expect(field<HTMLInputElement>('deliver-range-whole').checked).toBe(true);
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(added(shell).jobs[0].options).not.toHaveProperty('range');
    expect([heldRange(null, 100), heldRange({ in: -5, out: 400 }, 100), heldRange({ in: 99, out: 20 }, 100), heldRange(null, 0)])
      .toEqual([{ in: 0, out: 100 }, { in: 0, out: 100 }, { in: 99, out: 100 }, { in: 0, out: 0 }]);
    expect([withIn({ in: 10, out: 20 }, 30, 100), withOut({ in: 10, out: 20 }, 5, 100), withOut({ in: 10, out: 20 }, 500, 100)])
      .toEqual([{ in: 30, out: 31 }, { in: 5, out: 6 }, { in: 10, out: 100 }]);
  });

  it('zooms its timeline by Ctrl+= and Ctrl+- with the keyboard outside it, and sets no In or Out by Ctrl+I', async () => {
    setup({ frame: 30 });
    await settle();
    const scale = () => Number(document.querySelector('.timeline')!.getAttribute('data-scale'));
    const before = scale();
    fireEvent.keyDown(document.body, { key: '=', ctrlKey: true });
    await settle();
    const zoomed = scale();
    expect(zoomed).toBeGreaterThan(before);
    fireEvent.keyDown(document.body, { key: '-', ctrlKey: true });
    await settle();
    expect(scale()).toBeLessThan(zoomed);
    fireEvent.keyDown(document.body, { key: 'i', ctrlKey: true });
    fireEvent.keyDown(document.body, { key: 'x', altKey: true, ctrlKey: true });
    expect(field<HTMLInputElement>('deliver-range-whole').checked).toBe(true);
  });

  it('renders the entire timeline again by ⌥X on a Mac, where Option types ≈ with X, and elsewhere by Alt with the key that types X', async () => {
    const marked = () => field<HTMLInputElement>('deliver-range-marked').checked;
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    setup({ frame: 30 });
    await settle();
    fireEvent.keyDown(document.body, { key: 'i' });
    expect(marked()).toBe(true);
    // Option with another letter, which is a dead key with E, keeps the range.
    fireEvent.keyDown(document.body, { key: 'Dead', code: 'KeyE', altKey: true });
    expect(marked()).toBe(true);
    fireEvent.keyDown(document.body, { key: '≈', code: 'KeyX', altKey: true });
    expect(field<HTMLInputElement>('deliver-range-whole').checked).toBe(true);
    // On Windows the letter is the one typed, wherever it lies: on a Dvorak keyboard the key where a US keyboard has X types Q.
    cleanup();
    vi.stubGlobal('clavilux', { platform: 'win32' });
    setup({ frame: 30 });
    await settle();
    fireEvent.keyDown(document.body, { key: 'i' });
    fireEvent.keyDown(document.body, { key: 'q', code: 'KeyX', altKey: true });
    expect(marked()).toBe(true);
    fireEvent.keyDown(document.body, { key: 'x', code: 'KeyB', altKey: true });
    expect(field<HTMLInputElement>('deliver-range-whole').checked).toBe(true);
  });

  it('sends out the subtitle tracks checked in their headers, by the ways chosen', async () => {
    const { shell } = setup();
    await settle();
    const switches = [...document.querySelectorAll<HTMLInputElement>('[data-test="deliver-track-out"]')];
    expect(switches.map(each => [each.getAttribute('aria-label'), each.checked]).sort()).toEqual([['Render this subtitle track: S1', true], ['Render this subtitle track: S2', false]]);
    fireEvent.click(switches.find(each => !each.checked)!);
    tab('file');
    fireEvent.click(field('deliver-subtitles-srt'));
    fireEvent.click(field('deliver-subtitles-vtt'));
    fireEvent.click(field('deliver-subtitles-embedded'));
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(added(shell).jobs[0].options).toMatchObject({ subtitle_tracks: ['S1', 'S2'], subtitle_formats: ['vtt', 'embedded'] });
  });

  it('holds the panel of HDR Vivid in its HDR section, which alone sets it, and hands on what the panel gives', async () => {
    vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    /** Let what the panel asks stand still for as long as it waits, and the engine answer. */
    const wait = async () => { act(() => { vi.advanceTimersByTime(PREVIEW_DELAY_MS); }); await settle(); };
    const panel = () => within(field<HTMLElement>('deliver-vivid'));
    const enable = () => panel().getByRole('checkbox', { name: 'Write HDR Vivid metadata' }) as HTMLInputElement;
    const reason = 'HDR Vivid is written into 10-bit HEVC in MP4 or QuickTime, of a project whose output is PQ';
    const { shell, unmount, asked } = setup();
    await settle();
    expect(outputIsPq(undefined)).toBe(false);
    expect(outputIsPq({ output: 'Rec.709 Gamma 2.4' })).toBe(false);
    expect(outputIsPq({ output: 'Rec.2020 ST2084' })).toBe(true);
    expect(outputIsPq({ output: 'Rec.2020 ST2084 (1000 nits)' })).toBe(true);
    expect(outputIsPq({ output: 'Rec.2100 HLG' })).toBe(false);
    tab('hdr');
    expect(field<HTMLElement>('deliver-not-pq').textContent).toBe('The output of the project is not PQ, so nothing of HDR is written');
    expect(select('deliver-light').disabled).toBe(true);
    // The panel is there, named as uncertified; it says why nothing of it can be written, and asks the engine nothing.
    expect(panel().getByRole('heading', { name: 'HDR Vivid metadata (uncertified)' })).toBeDefined();
    expect(panel().getByRole('note').textContent).toBe(reason);
    expect(enable().disabled).toBe(true);
    await wait();
    expect(asked('render.hdr.preview')).toEqual([]);
    unmount();
    const pq = setup({ color: { output: 'Rec.2020 ST2084' }, frame: 30 });
    await settle();
    tab('hdr');
    expect(field('deliver-not-pq')).toBeNull();
    expect(select('deliver-light').disabled).toBe(false);
    // H.264 carries none of it, and neither does HEVC of 8 bits.
    expect(panel().getByRole('note').textContent).toBe(reason);
    tab('video');
    choose('deliver-codec', 'hevc');
    choose('deliver-profile', 'main');
    tab('hdr');
    expect(enable().disabled).toBe(true);
    tab('video');
    choose('deliver-profile', 'main10');
    tab('hdr');
    expect(panel().queryByRole('note')).toBeNull();
    expect(enable().disabled).toBe(false);
    // One switch of HDR Vivid, one choice of its statistics and of its curve: the panel's. The page has none of its own, and no slot.
    expect(screen.getAllByRole('checkbox', { name: /HDR Vivid/ })).toHaveLength(1);
    expect(document.querySelector('[data-test="deliver-vivid-statistics"], [data-test="deliver-vivid-curve"], [data-test="deliver-vivid-target"], [data-slot]')).toBeNull();
    fireEvent.click(enable());
    await wait();
    // The panel measures the frame that the playhead of the monitor of the page is at, of the timeline shown, in the session of the page.
    expect(pq.asked('render.hdr.preview')).toEqual([{ timeline: 't1', frame: 30, targets: [500], scene: false, hdr: { vivid: { enabled: true } } }]);
    expect(pq.call.mock.calls.find(([method]) => method === 'render.hdr.preview')![2]).toEqual({ expectedSession: 1 });
    expect(panel().getByRole('img', { name: 'Tone mapping curves' })).toBeDefined();
    // What the panel gives goes into the job as it gave it, beside the light of the content.
    fireEvent.click(panel().getByRole('radio', { name: 'Per scene' }));
    fireEvent.click(panel().getByRole('radio', { name: 'Base' }));
    choose('deliver-light', 'given');
    fireEvent.change(field('deliver-max-cll'), { target: { value: '1200' } });
    fireEvent.blur(field('deliver-max-cll'));
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(added(pq.shell).jobs[0].options).toMatchObject({ codec: 'hevc', profile: 'main10' });
    expect(added(pq.shell).jobs[0].options.hdr).toEqual({ light: { max_cll: 1200, max_fall: 400 }, vivid: { enabled: true, statistics: 'scene', curve: 'base', targets: [500] } });
    // A curve of the user's own: its sets, and no displays beside them.
    fireEvent.click(panel().getByRole('radio', { name: 'Custom' }));
    fireEvent.click(field('deliver-add'));
    await settle();
    const given = (added(pq.shell).jobs[0].options.hdr as { vivid: RenderVivid }).vivid;
    expect(given).toMatchObject({ enabled: true, statistics: 'scene', curve: 'given', sets: [{ target: targetCode(500) }] });
    expect(given).not.toHaveProperty('targets');
    // The panel keeps what it was set to while another tab shows: the form holds it.
    tab('video');
    tab('hdr');
    expect((panel().getByRole('radio', { name: 'Custom' }) as HTMLInputElement).checked).toBe(true);
    expect(enable().checked).toBe(true);
    // A film that cannot carry it asks for none of it, and the form keeps it for the way back.
    tab('video');
    choose('deliver-codec', 'h264');
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(added(pq.shell).jobs[0].options.hdr).toEqual({ light: { max_cll: 1200, max_fall: 400 } });
    choose('deliver-codec', 'hevc');
    tab('hdr');
    expect(enable().checked).toBe(true);
    expect(shell.addToQueue).not.toHaveBeenCalled();
    await wait();
    // No logo of HDR Vivid is shown: the one picture is the plot of its curves.
    expect(document.querySelector('.deliver-panel img')).toBeNull();
    expect([...document.querySelectorAll('.deliver-panel svg')].map(each => each.getAttribute('aria-label'))).toEqual(['Tone mapping curves']);
  });

  it('shows under the name of the file what the engine makes of it, and what is in its way', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const wait = async () => { act(() => { vi.advanceTimersByTime(NAME_DELAY_MS); }); await settle(); };
    const answers: ((asked: QueueNameAsked) => unknown)[] = [];
    const name = vi.fn(async (asked: QueueNameAsked) => (answers.shift() ?? (() => ({ ok: true, result: named({ name: `${asked.job.file.replace('{timeline}', 'Main')}.${asked.job.extension}` }) })))(asked));
    const waiting = job('job-7', 'queued', { name: 'Opening', settings: { timeline: 't1', path: 'D:\\Out\\open.mp4', codec: 'h264', quality: 'high', subtitle_tracks: [] } });
    const { shell, tell } = setup({ name, queue: { jobs: [waiting], running: false, serial: 3 } });
    await settle();
    // Until the engine has answered, the name as it is written.
    expect(field('deliver-preview').textContent).toBe('{timeline}.mp4');
    expect(name).not.toHaveBeenCalled();
    await wait();
    // What Add would hand the shell, without the name of the job: no folder is chosen yet.
    expect(name).toHaveBeenCalledTimes(1);
    expect(name.mock.calls[0][0]).toEqual({
      folder: null, utc_offset: expect.any(Number),
      job: { options: { timeline: 't1', subtitle_tracks: ['S1'], codec: 'h264', quality: 'high' }, file: '{timeline}', extension: 'mp4' },
    });
    expect(field('deliver-preview-name').textContent).toBe('Main.mp4');
    expect(field('deliver-preview-pattern')).toBeNull();
    expect(document.body.textContent).not.toContain('The engine fills the variables when the job starts');
    // Typed quickly, the name is asked once it stands still; the name of the job is no part of what is asked.
    fireEvent.change(field('deliver-file-name'), { target: { value: '{timeline}_a' } });
    fireEvent.change(field('deliver-file-name'), { target: { value: '{timeline}_ab' } });
    fireEvent.change(field('deliver-job-name'), { target: { value: 'Final' } });
    expect(field<HTMLElement>('deliver-preview').dataset.pending).toBe('true');
    await wait();
    expect(name).toHaveBeenCalledTimes(2);
    expect(name.mock.calls[1][0].job).toMatchObject({ file: '{timeline}_ab' });
    expect(name.mock.calls[1][0].job).not.toHaveProperty('name');
    expect(field('deliver-preview-name').textContent).toBe('Main_ab.mp4');
    expect(field<HTMLElement>('deliver-preview').dataset.pending).toBeUndefined();
    // A file that is there: a warning, with whether the job may replace it beside it.
    answers.push(() => ({ ok: true, result: named({ name: 'cut.mp4', exists: ['cut.mp4'] }) }));
    fireEvent.change(field('deliver-file-name'), { target: { value: 'cut' } });
    await wait();
    const exists = field<HTMLElement>('deliver-preview-exists');
    expect(exists.textContent).toBe('A file of this name is there already cut.mp4 · The job is not added unless it may replace it');
    expect(exists.nextElementSibling!.querySelector('[data-test="deliver-replace"]')).not.toBeNull();
    answers.push(asked => ({ ok: true, result: named({ name: 'cut.mp4', exists: asked.job.replace ? ['cut.mp4'] : [] }) }));
    fireEvent.click(field('deliver-replace'));
    await wait();
    expect(name.mock.calls.at(-1)![0].job).toMatchObject({ replace: true });
    expect(field<HTMLElement>('deliver-preview-exists').textContent).toContain('The job replaces it when it renders');
    // Another job of the queue that writes the file is named.
    answers.push(() => ({ ok: true, result: named({ name: 'open.mp4', duplicate: 'job-7' }) }));
    fireEvent.change(field('deliver-file-name'), { target: { value: 'open' } });
    await wait();
    expect(field('deliver-preview-exists')).toBeNull();
    expect(field<HTMLElement>('deliver-preview-duplicate').textContent).toBe('Another job of the queue writes this file · Opening');
    // What the engine refuses of the name is said in the words of the page, and the field is marked.
    answers.push(() => ({ ok: false, error: { code: -32602, message: 'the name of a device', data: { reason: 'device' } } }));
    fireEvent.change(field('deliver-file-name'), { target: { value: 'CON' } });
    await wait();
    expect(field<HTMLElement>('deliver-preview-refused').textContent).toBe('The export could not be completed: the name of a device');
    expect(field('deliver-file-name').getAttribute('aria-invalid')).toBe('true');
    expect(field('deliver-preview-name')).toBeNull();
    answers.push(() => ({ ok: false, error: { code: -32602, message: 'x', data: { reason: 'variable', variable: 'reel' } } }));
    fireEvent.change(field('deliver-file-name'), { target: { value: 'CON2' } });
    await wait();
    expect(field<HTMLElement>('deliver-preview-refused').textContent).toBe('The name holds a variable that the queue does not fill');
    // A name that the page itself finds wrong is not asked of the engine.
    const before = name.mock.calls.length;
    fireEvent.change(field('deliver-file-name'), { target: { value: 'a/b' } });
    await wait();
    expect(name.mock.calls.length).toBe(before);
    expect(field('deliver-preview-refused')).toBeNull();
    expect(field('deliver-preview').textContent).toBe('a/b.mp4');
    // Once a folder is known, it is named to the shell; and as the queue changes, the name is asked again.
    fireEvent.change(field('deliver-file-name'), { target: { value: 'cut' } });
    fireEvent.click(field('deliver-browse'));
    await settle();
    await wait();
    expect(name.mock.calls.at(-1)![0]).toMatchObject({ folder: 'folder-2', job: { file: 'cut' } });
    const asked = name.mock.calls.length;
    await tell('render.queue.changed', { jobs: [waiting], running: false, serial: 4 });
    await wait();
    expect(name.mock.calls.length).toBe(asked + 1);
    // A job that is being changed is named, in its own folder, so that it is not in its own way.
    fireEvent.click(within(card('job-7')).getByRole('button', { name: 'Change job Opening' }));
    await wait();
    expect(name.mock.calls.at(-1)![0]).toMatchObject({ folder: null, editing: 'job-7', job: { file: 'open', extension: 'mp4' } });
    // Several presets at once are several names: none is asked.
    fireEvent.click(field('deliver-edit-cancel'));
    await wait();
    const single = name.mock.calls.length;
    fireEvent.click(field('deliver-several'));
    await wait();
    expect(name.mock.calls.length).toBe(single);
    expect(field('deliver-preview-pattern').textContent).toBe('open.mp4');
    expect(shell.addToQueue).not.toHaveBeenCalled();
  });

  it('offers the variables of each kind of job, and says how many files a job of clips writes', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const wait = async () => { act(() => { vi.advanceTimersByTime(NAME_DELAY_MS); }); await settle(); };
    const name = vi.fn(async (_asked: QueueNameAsked) => ({ ok: true as const, result: named({ name: 'Main__.mp4', files: ['Main_c1_001.mp4', 'Main_c2_002.mp4', 'Main_c3_003.mp4'], clips_name: 'Main_{clip}_{index}' }) }));
    const { shell } = setup({ name });
    await settle();
    const variables = (test: string) => options(test).filter(Boolean);
    expect(variables('deliver-variable')).toEqual(['timeline', 'project', 'preset', 'codec', 'resolution', 'width', 'height', 'fps', 'date', 'time', 'counter']);
    fireEvent.change(field('deliver-file-name'), { target: { value: '{timeline}_{clip}' } });
    expect(field<HTMLElement>('deliver-problems').textContent).toBe('The name holds a variable that the queue does not fill');
    // Each clip as a file of its own: those of each clip in the place of the counter, and the names of the films take those of the queue too.
    fireEvent.click(field('deliver-mode-clips'));
    expect(field('deliver-problems')).toBeNull();
    expect(variables('deliver-variable')).toEqual(['timeline', 'project', 'preset', 'codec', 'resolution', 'width', 'height', 'fps', 'date', 'time', 'clip', 'reel', 'index', 'track']);
    expect(variables('deliver-clip-variable')).toEqual(['stem', 'index', 'clip', 'reel', 'track', 'timeline', 'project', 'preset', 'codec', 'resolution', 'width', 'height', 'fps', 'date', 'time']);
    choose('deliver-variable', 'index');
    expect(field('deliver-file-name').value).toBe('{timeline}_{clip}{index}');
    await wait();
    // The first film as the engine names it, and how many there are.
    expect(field('deliver-preview-name').textContent).toBe('Main_c1_001.mp4');
    expect(field('deliver-preview-count').textContent).toBe(' · 3 files');
    expect(name.mock.calls.at(-1)![0].job).toMatchObject({ file: '{timeline}_{clip}{index}', options: { mode: 'clips', clips: {}, subtitle_tracks: [] } });
    // Written in both places, the page says so before the engine is asked; a counter is not of a job of clips.
    choose('deliver-clip-variable', 'reel');
    expect(field('deliver-clip-name').value).toBe('{stem}_{index}{reel}');
    expect(field<HTMLElement>('deliver-problems').textContent).toBe('Write the variables of each clip in the file name or in the clip file names, not in both');
    expect(field('deliver-clip-name').getAttribute('aria-invalid')).toBe('true');
    expect(field<HTMLButtonElement>('deliver-add').disabled).toBe(true);
    fireEvent.change(field('deliver-clip-name'), { target: { value: '{stem}_{index}' } });
    fireEvent.change(field('deliver-file-name'), { target: { value: '{timeline}_{counter}' } });
    expect(field<HTMLElement>('deliver-problems').textContent).toBe('The name holds a variable that the queue does not fill');
    fireEvent.change(field('deliver-file-name'), { target: { value: 'rushes' } });
    fireEvent.change(field('deliver-clip-name'), { target: { value: '{timeline}_{clip}' } });
    fireEvent.change(field('deliver-handles'), { target: { value: '12' } });
    fireEvent.blur(field('deliver-handles'));
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(added(shell).jobs[0]).toMatchObject({ file: 'rushes', extension: 'mp4', options: { mode: 'clips', clips: { handles: 12, name: '{timeline}_{clip}' }, subtitle_tracks: [] } });
  });

  it('keeps in a preset what is burned in but for a picture, HDR, another frame rate and each clip as a file, and fills the form with them', async () => {
    const saved: RenderPreset = {
      id: 'Dailies', builtin: false, group: 'user', name: 'Dailies', extension: 'mov', quick_export: false,
      settings: {
        codec: 'hevc', quality: 'medium', profile: 'main10', rate: { num: 30000, den: 1001 }, rate_conversion: 'blend', subtitle_formats: ['vtt', 'burned'],
        burn_in: { watermark: { text: 'Dailies', anchor: 'top_right', size: 0.05 }, data: { timecode: true, clip_name: true, anchor: 'bottom' } },
        hdr: { light: 'measure', vivid: { enabled: true, statistics: 'scene', curve: 'base', targets: [600, 1000] } }, mode: 'clips', clips: { handles: 8, name: '{clip}_{index}' },
      },
    };
    presets.push(saved);
    try {
      const { asked, shell } = setup({ color: { output: 'Rec.2020 ST2084' } });
      await settle();
      // The picture of a watermark is chosen for this export: no preset keeps it, and one that says nothing of a watermark leaves it.
      tab('burn');
      choose('deliver-watermark', 'image');
      fireEvent.click(field('deliver-watermark-choose'));
      await settle();
      fireEvent.click(field('deliver-data-frame'));
      fireEvent.click(field('deliver-preset-save'));
      fireEvent.change(field('deliver-preset-name'), { target: { value: 'Marked' } });
      fireEvent.click(field('deliver-preset-name-done'));
      await settle();
      const kept = asked('render.presets.save').at(-1) as { settings: Record<string, unknown> };
      expect(kept.settings).toEqual({ codec: 'h264', quality: 'high', burn_in: { data: { frame: true, anchor: 'bottom' } } });
      expect(JSON.stringify(kept)).not.toContain('watermark');
      // A preset of the user's fills everything that it keeps.
      choose('deliver-preset', 'Dailies');
      await settle();
      expect(select('deliver-watermark').value).toBe('text');
      expect(field('deliver-watermark-text').value).toBe('Dailies');
      expect([field<HTMLInputElement>('deliver-data-timecode').checked, field<HTMLInputElement>('deliver-data-clip').checked, field<HTMLInputElement>('deliver-data-frame').checked]).toEqual([true, true, false]);
      expect(field<HTMLInputElement>('deliver-mode-clips').checked).toBe(true);
      expect(field('deliver-handles').value).toBe('8');
      expect(field('deliver-clip-name').value).toBe('{clip}_{index}');
      tab('hdr');
      expect(select('deliver-light').value).toBe('measure');
      const panel = within(field<HTMLElement>('deliver-vivid'));
      expect((panel.getByRole('checkbox', { name: 'Write HDR Vivid metadata' }) as HTMLInputElement).checked).toBe(true);
      expect([(panel.getByRole('radio', { name: 'Per scene' }) as HTMLInputElement).checked, (panel.getByRole('radio', { name: 'Base' }) as HTMLInputElement).checked]).toEqual([true, true]);
      fireEvent.click(field('deliver-add'));
      await settle();
      expect(added(shell).jobs[0]).toMatchObject({
        extension: 'mov', preset: 'Dailies',
        options: {
          codec: 'hevc', quality: 'medium', profile: 'main10', rate: { num: 30000, den: 1001 }, rate_conversion: 'blend', mode: 'clips', clips: { handles: 8, name: '{clip}_{index}' },
          burn_in: { watermark: { text: 'Dailies', anchor: 'top_right', size: 0.05 }, data: { timecode: true, clip_name: true, anchor: 'bottom' } },
          hdr: { light: 'measure', vivid: { enabled: true, statistics: 'scene', curve: 'base', targets: [600, 1000] } },
        },
      });
      // Updated, the preset is saved with all of it again.
      fireEvent.click(field('deliver-preset-update'));
      await settle();
      expect(asked('render.presets.save').at(-1)).toMatchObject({ name: 'Dailies', preset: 'Dailies', extension: 'mov', settings: saved.settings });
    } finally { presets.pop(); }
  });

  it('burns in a watermark chosen in the dialog of the shell, and a line of data', async () => {
    const { shell } = setup();
    await settle();
    tab('burn');
    choose('deliver-watermark', 'image');
    expect(field<HTMLElement>('deliver-problems').textContent).toBe('Choose the picture of the watermark');
    fireEvent.click(field('deliver-watermark-choose'));
    await settle();
    expect(shell.chooseWatermark).toHaveBeenCalledWith({ language: 'en' });
    expect(screen.getByText('logo.png')).toBeDefined();
    choose('deliver-watermark-anchor', 'top_left');
    fireEvent.click(field('deliver-data-timecode'));
    fireEvent.change(field('deliver-data-text'), { target: { value: 'Draft' } });
    fireEvent.click(field('deliver-add'));
    await settle();
    expect(added(shell).jobs[0].options.burn_in).toEqual({
      watermark: { image: 'watermark-1', anchor: 'top_left', size: 0.15 }, data: { timecode: true, text: 'Draft', anchor: 'bottom' },
    });
  });

  it('saves the form as a preset of the user, and asks before one is deleted', async () => {
    const { asked, refusals } = setup();
    await settle();
    choose('deliver-codec', 'hevc');
    fireEvent.click(field('deliver-preset-save'));
    fireEvent.change(field('deliver-preset-name'), { target: { value: ' Mine ' } });
    fireEvent.click(field('deliver-preset-quick'));
    refusals.set('render.presets.save', { code: -32001, message: 'a preset has that name already', data: { reason: 'name_taken' } });
    fireEvent.click(field('deliver-preset-name-done'));
    await settle();
    // What the engine refused is said beside the name, which stays to be written anew.
    expect(field<HTMLElement>('deliver-preset-problem').textContent).toBe('A preset with that name already exists');
    expect(field('deliver-preset-name')).not.toBeNull();
    refusals.clear();
    fireEvent.keyDown(field('deliver-preset-name'), { key: 'Enter' });
    await settle();
    expect(asked('render.presets.save').at(-1)).toEqual({ name: 'Mine', extension: 'mp4', settings: { codec: 'hevc', quality: 'high' }, quick_export: true });
    expectRendererRequest('render.presets.save', asked('render.presets.save').at(-1));
    expect(field('deliver-preset-naming')).toBeNull();
    expect(field('deliver-preset-problem')).toBeNull();
  });
});

describe('the Render Queue', () => {
  const queue = (serial: number, list: RenderJob[], running = false): RenderQueue => ({ jobs: list, running, serial });

  it('lists the jobs as the engine tells of them, each with where it stands, and follows the one that renders', async () => {
    const { tell } = setup({ queue: queue(3, [job('job-1', 'done', { preset: 'YouTube 1080p', result: { path: 'C:\\Exports\\Cut_1920x1080.mp4', bytes: 10_485_760, frame: 250, frames: 250, fps: 48.2, encoder: 'h264_nvenc' } })]) });
    await settle();
    expect(jobs().map(each => [each.dataset.job, each.dataset.status])).toEqual([['job-1', 'done']]);
    expect(within(card('job-1')).getByText('Rendered')).toBeDefined();
    expect(card('job-1').querySelector('[data-test="deliver-job-preset"]')!.textContent).toBe('YouTube 1080p · ');
    expect(card('job-1').querySelector('[data-test="deliver-job-output"]')!.textContent).toBe('Cut_1920x1080.mp4');
    expect(card('job-1').querySelector('[data-test="deliver-job-result"]')!.textContent).toBe('250 of 250 frames · 10.0 MB');
    expect(card('job-1').querySelector('[data-test="deliver-job-encoder"]')!.textContent).toBe('Encoder: h264_nvenc');
    // A change that is told with a lesser serial is an older one, and is not taken.
    await tell('render.queue.changed', queue(2, []));
    expect(jobs()).toHaveLength(1);
    await tell('render.queue.changed', queue(5, [
      job('job-1', 'done'), job('job-2', 'rendering', { render: 'render-2', progress: { frame: 0, frames: 200, fps: 0 } }), job('job-3', 'queued'),
      job('job-4', 'failed', { error: 'no encoder of HEVC opens' }), job('job-5', 'interrupted', { error: 'the engine ended while this job rendered' }),
    ], true));
    expect(jobs().map(each => each.dataset.status)).toEqual(['done', 'rendering', 'queued', 'failed', 'interrupted']);
    expect(card('job-4').querySelector('[data-test="deliver-job-error"]')!.textContent).toBe('The export could not be completed · no encoder of HEVC opens');
    expect(card('job-5').querySelector('[data-test="deliver-job-status"]')!.textContent).toBe('Interrupted: the engine ended while it rendered');
    await tell('render.queue.progress', { job: 'job-2', render: 'render-2', state: 'running', frame: 50, frames: 200, fps: 25, encoder: 'hevc_mf', fallback: true, message: 'Media Foundation wrote the film' });
    const going = card('job-2').querySelector('[data-test="deliver-job-progress"]')!;
    expect(going.querySelector('progress')!.value).toBe(0.25);
    expect(going.textContent).toBe('25% · 25.0 fps · Time left 00:06');
    expect(card('job-2').querySelector('[data-test="deliver-job-encoder"]')!.textContent).toBe('Encoder: hevc_mf · Not the encoder that was asked for');
    expect(card('job-2').querySelector('[data-test="deliver-job-message"]')!.textContent).toBe('The graphics card has no encoder for this video, so Windows encoded it (Media Foundation). That is slower, and the file is the one you asked for. Media Foundation wrote the film');
    // While the film is drawn once to be measured, that is said.
    await tell('render.queue.progress', { job: 'job-2', render: 'render-2', state: 'running', frame: 0, frames: 200, fps: 0, light_pass: { frame: 100, frames: 200 } });
    expect(card('job-2').querySelector('[data-test="deliver-job-progress"]')!.textContent).toBe('50% · Measuring HDR brightness');
  });

  it('shows of a job of clips the folder of its films, how many it writes, and those that it has written', async () => {
    const films = ['C:\\Exports\\Cut_c1_001.mov', 'C:\\Exports\\Cut_c2_002.mov', 'C:\\Exports\\Cut_c3_003.mov'];
    const clips = (status: RenderJob['status'], more: Partial<RenderJob> = {}) => job('job-1', status, {
      settings: { timeline: 't1', path: 'C:\\Exports\\{timeline}_{clip}_{index}.mov', codec: 'prores', quality: 'high', mode: 'clips' }, output: 'C:\\Exports', files: films, ...more,
    });
    const shown = (test: string) => card('job-1').querySelector<HTMLElement>(`[data-test="${test}"]`);
    const listed = () => [...shown('deliver-job-films')!.querySelectorAll('li')].map(each => each.textContent);
    const { tell, shell } = setup({ queue: queue(3, [clips('queued'), job('job-2', 'queued')]) });
    await settle();
    // Its output is the folder of its films.
    expect(shown('deliver-job-output')!.textContent).toBe('Exports');
    expect(shown('deliver-job-files')!.textContent).toBe(' · 3 files');
    // While it waits, the films that it would write are listed by their names.
    expect(shown('deliver-job-films')!.querySelector('summary')!.textContent).toBe('The files of each clip');
    expect(listed()).toEqual(['Cut_c1_001.mov', 'Cut_c2_002.mov', 'Cut_c3_003.mov']);
    // A job of one film has none of it.
    expect(card('job-2').querySelector('[data-test="deliver-job-files"], [data-test="deliver-job-films"]')).toBeNull();
    // While it renders: which film of how many, by the frames of all of them, and the films that are finished.
    await tell('render.queue.changed', queue(4, [clips('rendering', { render: 'render-1' }), job('job-2', 'queued')], true));
    expect(shown('deliver-job-films')).toBeNull();
    await tell('render.queue.progress', {
      job: 'job-1', render: 'render-1', state: 'running', frame: 3, frames: 40, fps: 30, path: films[1],
      clips: { index: 2, count: 3, clip: 'c2', frame: 43, frames: 120 }, written: [films[0]],
    });
    expect(shown('deliver-job-progress')!.textContent).toBe('36% · 30.0 fps · Clip 2 / 3 · Time left 00:03');
    expect(shown('deliver-job-films')!.querySelector('summary')!.textContent).toBe('1 / 3 files written');
    expect(listed()).toEqual(['Cut_c1_001.mov']);
    // The folder, never the film that is being written.
    expect(shown('deliver-job-output')!.textContent).toBe('Exports');
    // Stopped, it keeps the films that it had finished; done, it wrote them all.
    await tell('render.queue.changed', queue(5, [clips('cancelled', { error: 'the job was stopped', result: { frame: 43, frames: 120, fps: 30, written: films.slice(0, 2) } }), job('job-2', 'queued')]));
    expect(shown('deliver-job-films')!.querySelector('summary')!.textContent).toBe('2 / 3 files written');
    await tell('render.queue.changed', queue(6, [clips('done', { result: { frame: 120, frames: 120, fps: 30, written: films } }), job('job-2', 'queued')]));
    expect(shown('deliver-job-films')!.querySelector('summary')!.textContent).toBe('3 / 3 files written');
    expect(listed()).toEqual(['Cut_c1_001.mov', 'Cut_c2_002.mov', 'Cut_c3_003.mov']);
    // Show in folder names the job to the shell, which opens the folder of its films.
    fireEvent.click(within(card('job-1')).getByRole('button', { name: 'Show in folder Cut job-1' }));
    await settle();
    expect(shell.revealQueueJob).toHaveBeenCalledWith('job-1');
    // A job of one clip writes one file.
    await tell('render.queue.changed', queue(7, [clips('queued', { files: films.slice(0, 1) })]));
    expect(shown('deliver-job-files')!.textContent).toBe(' · 1 file');
  });

  it('writes the size of a film and shows it as the system does: in units of 1000 and in the Finder on macOS', async () => {
    const result = { path: 'C:\\Exports\\Cut_1920x1080.mp4', bytes: 10_485_760, frame: 250, frames: 250, fps: 48.2, encoder: 'h264_nvenc' };
    const named = { darwin: ['10.5 MB', 'Show in Finder'], win32: ['10.0 MB', 'Show in folder'] };
    for (const [platform, [size, reveal]] of Object.entries(named)) {
      cleanup();
      vi.stubGlobal('clavilux', { platform });
      const { shell } = setup({ queue: queue(3, [job('job-1', 'done', { result })]) });
      await settle();
      expect(card('job-1').querySelector('[data-test="deliver-job-result"]')!.textContent, platform).toBe(`250 of 250 frames · ${size}`);
      expect(card('job-1').querySelector<HTMLElement>('[data-test="deliver-job-reveal"]')!.title, platform).toBe(reveal);
      fireEvent.click(within(card('job-1')).getByRole('button', { name: `${reveal} Cut job-1` }));
      await settle();
      expect(shell.revealQueueJob, platform).toHaveBeenCalledWith('job-1');
    }
  });

  it('starts every job that waits or those ticked, stops the run, and tries again, removes, clears and moves jobs', async () => {
    const { tell, asked, shell, refusals } = setup({ queue: queue(3, [job('job-1', 'done'), job('job-2', 'queued'), job('job-3', 'queued'), job('job-4', 'failed')]) });
    await settle();
    expect(field('deliver-start').textContent).toBe('Render all');
    fireEvent.click(field('deliver-start'));
    expect(asked('render.queue.start')).toEqual([{}]);
    // Ticked, only those that wait among them are rendered; those that ended are tried again, and all of them removed.
    fireEvent.click(within(card('job-3')).getByRole('checkbox'));
    fireEvent.click(within(card('job-4')).getByRole('checkbox'));
    expect(field('deliver-queue-count').textContent).toBe('2 selected');
    expect(field('deliver-start').textContent).toBe('Render selected');
    fireEvent.click(field('deliver-start'));
    expect(asked('render.queue.start').at(-1)).toEqual({ jobs: ['job-3'] });
    fireEvent.click(field('deliver-retry-selected'));
    expect(asked('render.queue.retry')).toEqual([{ jobs: ['job-4'] }]);
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(true).mockReturnValueOnce(false);
    fireEvent.click(field('deliver-remove-selected'));
    expect(asked('render.queue.remove')).toEqual([]);
    expect(confirm).toHaveBeenCalledWith('Remove · 2?');
    fireEvent.click(field('deliver-remove-selected'));
    expect(asked('render.queue.remove')).toEqual([{ jobs: ['job-3', 'job-4'] }]);
    fireEvent.click(field('deliver-clear-finished'));
    fireEvent.click(field('deliver-clear-all'));
    expect(asked('render.queue.clear')).toEqual([{ which: 'finished' }, { which: 'all' }]);
    // Each job: tried again once it ended, removed, moved up and down, and its file shown.
    expect(within(card('job-2')).getByRole('button', { name: 'Render again Cut job-2' })).toHaveProperty('disabled', true);
    fireEvent.click(within(card('job-1')).getByRole('button', { name: 'Render again Cut job-1' }));
    expect(asked('render.queue.retry').at(-1)).toEqual({ jobs: ['job-1'] });
    fireEvent.click(within(card('job-2')).getByRole('button', { name: 'Remove Cut job-2' }));
    expect(asked('render.queue.remove').at(-1)).toEqual({ jobs: ['job-2'] });
    expect(within(card('job-1')).getByRole('button', { name: 'Move up Cut job-1' })).toHaveProperty('disabled', true);
    fireEvent.click(within(card('job-2')).getByRole('button', { name: 'Move up Cut job-2' }));
    fireEvent.click(within(card('job-2')).getByRole('button', { name: 'Move down Cut job-2' }));
    expect(asked('render.queue.reorder')).toEqual([{ jobs: ['job-2', 'job-1', 'job-3', 'job-4'] }, { jobs: ['job-1', 'job-3', 'job-2', 'job-4'] }]);
    for (const action of ['retry', 'remove', 'clear', 'reorder']) {
      const method = 'render.queue.' + action;
      expectRendererRequest(method, asked(method)[0]);
    }
    fireEvent.click(within(card('job-1')).getByRole('button', { name: 'Show in folder Cut job-1' }));
    await settle();
    expect(shell.revealQueueJob).toHaveBeenCalledWith('job-1');
    shell.revealQueueJob.mockResolvedValueOnce(false);
    fireEvent.click(within(card('job-1')).getByRole('button', { name: 'Show in folder Cut job-1' }));
    await settle();
    expect(field<HTMLElement>('deliver-queue-problem').textContent).toContain('The file is not there');
    // A job dragged onto another is put before it.
    const data = { effectAllowed: '', dropEffect: '', setData: vi.fn() };
    fireEvent.dragStart(card('job-4'), { dataTransfer: data });
    fireEvent.dragOver(card('job-2'), { dataTransfer: data });
    fireEvent.drop(card('job-2'), { dataTransfer: data });
    expect(asked('render.queue.reorder').at(-1)).toEqual({ jobs: ['job-1', 'job-4', 'job-2', 'job-3'] });
    // While a run goes on, Stop ends it; the job that renders is neither changed nor removed.
    await tell('render.queue.changed', queue(8, [job('job-1', 'done'), job('job-2', 'rendering'), job('job-3', 'queued')], true));
    expect(field('deliver-start')).toBeNull();
    expect(within(card('job-2')).getByRole('button', { name: 'Remove Cut job-2' })).toHaveProperty('disabled', true);
    expect(within(card('job-2')).getByRole('button', { name: 'Change job Cut job-2' })).toHaveProperty('disabled', true);
    fireEvent.click(field('deliver-stop'));
    expect(asked('render.queue.stop')).toEqual([{}]);
    expectRendererRequest('render.queue.stop', asked('render.queue.stop')[0]);
    // What the engine refuses is said in the words of the page.
    refusals.set('render.queue.start', { code: -32001, message: 'no job waits', data: { reason: 'empty' } });
    await tell('render.queue.changed', queue(9, [job('job-3', 'queued')]));
    fireEvent.click(field('deliver-start'));
    await settle();
    expect(field<HTMLElement>('deliver-queue-problem').textContent).toContain('No job waits to be rendered');
  });

  it('loads a job that waits into the Render Settings, and changes it in its own folder', async () => {
    const waiting = job('job-2', 'queued', {
      name: 'Opening', preset: 'YouTube 1080p',
      settings: { timeline: 't1', path: 'D:\\Out\\{timeline}_open.mov', codec: 'hevc', quality: 'medium', range: { from: 10, to: 40 }, subtitle_tracks: ['S2'], replace: true, audio: { bus: 'B1' } },
    });
    const { shell } = setup({ queue: queue(3, [waiting]) });
    await settle();
    fireEvent.click(within(card('job-2')).getByRole('button', { name: 'Change job Opening' }));
    expect(card('job-2').dataset.editing).toBe('true');
    expect(field('deliver-job-name').value).toBe('Opening');
    expect(field('deliver-file-name').value).toBe('{timeline}_open');
    expect(select('deliver-format').value).toBe('mov');
    expect(select('deliver-codec').value).toBe('hevc');
    expect(select('deliver-quality').value).toBe('medium');
    expect(field<HTMLInputElement>('deliver-replace').checked).toBe(true);
    // Its folder is shown to read, and its range is the one of the timeline.
    expect(field<HTMLElement>('deliver-folder').textContent).toBe('D:\\Out');
    expect(field('deliver-in').value).toBe('00:00:00:10');
    expect(field('deliver-out').value).toBe('00:00:01:14');
    expect(field('deliver-add')).toBeNull();
    choose('deliver-quality', 'high');
    fireEvent.click(field('deliver-update'));
    await settle();
    expect(shell.changeQueueJob).toHaveBeenCalledWith({
      job: 'job-2', folder: null, name: 'Opening',
      change: {
        options: { timeline: 't1', subtitle_tracks: ['S2'], range: { from: 10, to: 40 }, audio: { bus: 'B1' }, codec: 'hevc', quality: 'high' },
        file: '{timeline}_open', extension: 'mov', replace: true,
      },
    });
    // Once it is changed, the form makes new jobs again.
    expect(field('deliver-add')).not.toBeNull();
    expect(card('job-2').dataset.editing).toBeUndefined();
    // Cancel leaves the job as it is.
    fireEvent.click(within(card('job-2')).getByRole('button', { name: 'Change job Opening' }));
    fireEvent.click(field('deliver-edit-cancel'));
    expect(field('deliver-update')).toBeNull();
    expect(shell.changeQueueJob).toHaveBeenCalledTimes(1);
  });

  it('counts how far a job is, how long it has left, and where a job goes that is moved', () => {
    expect(progressOf(job('job-1', 'queued'), undefined)).toBeNull();
    expect(progressOf(job('job-1', 'rendering'), undefined)).toEqual({ frame: 0, frames: 0, share: 0, fps: 0, left: null, measuring: false });
    expect(progressOf(job('job-1', 'rendering', { progress: { frame: 50, frames: 200, fps: 50 } }), undefined)).toEqual({ frame: 50, frames: 200, share: 0.25, fps: 50, left: 3, measuring: false });
    // Of each clip as a file of its own, the frames of all the films.
    const clips = { job: 'job-1', render: 'r', state: 'running' as const, frame: 3, frames: 40, fps: 30, clips: { index: 2, count: 3, clip: 'c2', frame: 43, frames: 120 } };
    expect(progressOf(job('job-1', 'rendering'), clips)).toMatchObject({ frame: 43, frames: 120, fps: 30 });
    expect([clockText(0), clockText(65.4), clockText(3725), clockText(-3)]).toEqual(['00:00', '01:05', '1:02:05', '00:00']);
    expect(movedBefore(['a', 'b', 'c', 'd'], 'd', 'b')).toEqual(['a', 'd', 'b', 'c']);
    expect(movedBefore(['a', 'b', 'c'], 'a', 'c')).toEqual(['b', 'a', 'c']);
    expect(movedBefore(['a', 'b'], 'a', 'a')).toEqual(['a', 'b']);
    expect(movedBefore(['a', 'b'], 'x', 'a')).toEqual(['a', 'b']);
    expect([movedBy(['a', 'b', 'c'], 'b', -1), movedBy(['a', 'b', 'c'], 'b', 1), movedBy(['a', 'b', 'c'], 'a', -1), movedBy(['a', 'b', 'c'], 'c', 1)])
      .toEqual([['b', 'a', 'c'], ['a', 'c', 'b'], ['a', 'b', 'c'], ['a', 'b', 'c']]);
    // A refusal is said by its reason where the page has words for it, else as it was said.
    const t = (key: string) => key;
    expect(refusalWords(new EngineError({ code: -32001, message: 'x', data: { reason: 'duplicate' } }), t as never)).toContain('Another job that waits writes the same file');
    expect(refusalWords({ code: -32602, message: 'a size cannot be', data: { reason: 'size' } }, t as never)).toBe('Check the export settings and the selected format');
    expect(refusalWords(new Error("Error invoking remote method 'clavilux:engine-queue-add': Error: Name 1 to 64 jobs to add to the render queue."), t as never))
      .toBe('The export could not be completed: Name 1 to 64 jobs to add to the render queue.');
  });
});

describe('the Deliver page as the body of the studio', () => {
  it('is a grid whichever stylesheet is loaded last, as the Color and the Photo page are', () => {
    // The DOM of the tests lays nothing out: the rules that lay the page out are read. Studio.css, which makes the body of the
    // studio a row of panes, is loaded after the stylesheet of the page, so the grid names both classes.
    const css = readFileSync('src/studio/deliver/deliver.css', 'utf8');
    const studio = readFileSync('src/studio/Studio.css', 'utf8');
    expect(blockOf(studio, '.studio-body')).toContain('display: flex;');
    expect(blockOf(css, '.studio-body.deliver-page')).toContain('display: grid;');
    expect(css).not.toMatch(/^\.deliver-page \{[^}]*display:/m);
  });
});

describe('the Deliver page in a narrow studio', () => {
  it('lays the Render Settings and the Render Queue side by side under the viewer and the timeline, and scrolls', () => {
    const css = readFileSync('src/studio/deliver/deliver.css', 'utf8');
    const start = css.indexOf('@container studio (max-width: 760px) {');
    expect(start).toBeGreaterThan(-1);
    const narrow = css.slice(start, css.indexOf('\n}', start));
    expect(narrow).toContain('overflow-y: auto;');
    expect(narrow).toContain('grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);');
    expect(narrow.replace(/\s+/g, ' ')).toContain('grid-template-areas: "bar bar" "viewer viewer" "timeline timeline" "settings queue";');
  });
});

describe('managing user presets on the Deliver page', () => {
  const personal: RenderPreset = { ...presets[0], id: 'my-preset', name: 'My preset', group: 'user', builtin: false };
  it.each(['rename', 'remove'])('confirms, reports errors and retries %s', async action => {
    const { asked, refusals } = setup({ personal });
    await settle();
    choose('deliver-preset', personal.id);
    await settle();
    const method = 'render.presets.' + action;
    const show = () => fireEvent.click(field('deliver-preset-' + action));
    const confirm = action === 'rename' ? 'deliver-preset-name-done' : 'deliver-preset-remove-yes';
    show();
    fireEvent.click(within(field(confirm).parentElement!).getByRole('button', { name: 'Cancel' }));
    expect(asked(method)).toEqual([]);
    show();
    if (action === 'rename') fireEvent.change(field('deliver-preset-name'), { target: { value: '  Studio master  ' } });
    refusals.set(method, { code: -32001, message: 'Preset is busy', data: {} });
    fireEvent.click(field(confirm));
    await settle();
    expect(field('deliver-preset-problem').textContent).toContain('Preset is busy');
    refusals.clear();
    fireEvent.click(field(confirm));
    await settle();
    const request = { preset: personal.id, ...(action === 'rename' ? { name: 'Studio master' } : {}) };
    expect(asked(method)).toEqual([request, request]);
    expect(field(confirm)).toBeNull();
    expect(field('deliver-preset-problem')).toBeNull();
  });

  it('handles cancelled, refused and accepted imports from the system picker', async () => {
    const { shell, asked } = setup();
    const run = async () => { fireEvent.click(field('deliver-preset-import')); await settle(); };
    await settle();
    await run();
    expect(asked('render.presets.import')).toEqual([]);
    expect(field('deliver-preset-problem')).toBeNull();
    shell.importRenderPresets.mockRejectedValueOnce(new Error('Unreadable file'));
    await run();
    expect(field('deliver-preset-problem').textContent).toContain('Unreadable file');
    shell.importRenderPresets.mockResolvedValueOnce({ ok: true, result: { imported: [personal] } });
    await run();
    expect(shell.importRenderPresets).toHaveBeenLastCalledWith({ language: 'en' });
    expect(field('deliver-preset-problem')).toBeNull();
  });
});
