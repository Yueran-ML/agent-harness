/**
 * The render queue and the render presets as the Deliver page follows them (`src/studio/deliver/store.ts`), and those of the
 * replay in a browser (`src/studio/deliver/mockDeliver.ts`, `src/mock.ts`): the queue of the greatest serial is kept whatever
 * order the engine tells them in, what a job tells is kept while it renders, the presets are listed again as the library
 * changes, and the replay's presets are those that the engine's tests keep. The replay works out what a job would write as the
 * engine does, of one film and of each clip as a file of its own.
 */
import { readFileSync } from 'node:fs';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { createMockEngine } from '../src/mock';
import { appliedTo, REPLAY_PRESETS } from '../src/studio/deliver/mockDeliver';
import { Deliver, deliverOf } from '../src/studio/deliver/store';
import { emptyGrade, type EngineEvent, type Timeline } from '../src/studio/engine';
import { isRenderPreset, type RenderJob, type RenderPreset, type RenderQueue } from '../src/studio/render/queue';
import { clip, timeline as fixtureTimeline } from './timeline-fixture';

const builtin: RenderPreset[] = JSON.parse(readFileSync(new URL('../../engine/crates/server/tests/data/render-presets.json', import.meta.url), 'utf8')).presets;
const job = (id: string, status: RenderJob['status'], more: Partial<RenderJob> = {}): RenderJob =>
  ({ id, name: 'Cut', kind: 'timeline', settings: { timeline: 't1', path: `C:\\Exports\\${id}.mp4` }, utc_offset: 0, status, added: '2026-11-21T00:00:00Z', ...more });
const queueOf = (serial: number, jobs: RenderJob[] = [], running = false): RenderQueue => ({ jobs, running, serial });
const settle = async () => { for (let i = 0; i < 12; i++) await Promise.resolve(); };

/** An engine that answers what it is told to, and tells what a test has it tell. */
function engine(session = 1) {
  const listeners = new Set<(event: EngineEvent) => void>();
  const answers = new Map<string, () => unknown>([
    ['render.queue.list', () => queueOf(1)],
    ['render.presets.list', () => ({ presets: builtin, unusable: [] })],
  ]);
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>, _context?: unknown) => {
    const answer = answers.get(method);
    return answer ? { ok: true as const, result: answer() } : { ok: false as const, error: { code: -32601, message: `no ${method}`, data: null } };
  });
  const bridge = { call, onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; } } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
  const tell = (method: string, params: unknown, of = session) => { for (const listener of [...listeners]) listener({ kind: 'notification', session: of, method, params }); };
  const event = (told: EngineEvent) => { for (const listener of [...listeners]) listener(told); };
  return { bridge, call, answers, tell, event };
}

describe('the queue and the presets that the Deliver page follows', () => {
  it('reads both as the page is shown, and is one for a bridge', async () => {
    const { bridge, call } = engine();
    const store = deliverOf(bridge);
    expect(deliverOf(bridge)).toBe(store);
    expect(store.getSnapshot()).toMatchObject({ session: null, queue: null, presets: [], problem: null });
    // Nothing is asked of the engine before the page is shown.
    expect(call).not.toHaveBeenCalled();
    let told = 0;
    store.subscribe(() => { told += 1; });
    await store.refresh(1);
    expect(call.mock.calls.map(([method]) => method).sort()).toEqual(['render.presets.list', 'render.queue.list']);
    expect(call.mock.calls.every(([, , context]) => (context as { expectedSession: number }).expectedSession === 1)).toBe(true);
    expect(store.getSnapshot()).toMatchObject({ session: 1, queue: queueOf(1), presets: builtin, unusable: [], problem: null });
    expect(told).toBeGreaterThan(0);
  });

  it('keeps the queue of the greatest serial, whatever order they are told in', async () => {
    const { bridge, tell } = engine();
    const store = new Deliver(bridge);
    await store.refresh(1);
    tell('render.queue.changed', queueOf(4, [job('job-1', 'queued')]));
    tell('render.queue.changed', queueOf(3, []));
    expect(store.getSnapshot().queue).toEqual(queueOf(4, [job('job-1', 'queued')]));
    tell('render.queue.changed', queueOf(5, [job('job-1', 'queued'), job('job-2', 'queued')], true));
    expect(store.getSnapshot().queue?.jobs.map(each => each.id)).toEqual(['job-1', 'job-2']);
    expect(store.getSnapshot().queue?.running).toBe(true);
    // What is no queue, and what another engine tells, changes nothing.
    tell('render.queue.changed', { jobs: 'none' });
    tell('render.queue.changed', null);
    tell('render.queue.changed', queueOf(9, []), 2);
    expect(store.getSnapshot().queue?.serial).toBe(5);
    // An answer that comes late is no later than what was told meanwhile.
    await store.refresh(1);
    expect(store.getSnapshot().queue?.serial).toBe(5);
  });

  it('keeps what a job tells while it renders, and no longer', async () => {
    const { bridge, tell } = engine();
    const store = new Deliver(bridge);
    await store.refresh(1);
    tell('render.queue.changed', queueOf(2, [job('job-1', 'rendering'), job('job-2', 'queued')], true));
    const step = { job: 'job-1', render: 'render-1', state: 'running', frame: 24, frames: 100, fps: 48, encoder: 'h264_nvenc' };
    tell('render.queue.progress', step);
    expect(store.getSnapshot().progress.get('job-1')).toEqual(step);
    tell('render.queue.progress', { ...step, frame: 48 });
    expect(store.getSnapshot().progress.get('job-1')?.frame).toBe(48);
    // The table says how the job ended: what it told is put away.
    tell('render.queue.changed', queueOf(3, [job('job-1', 'done'), job('job-2', 'rendering')], true));
    expect([...store.getSnapshot().progress.keys()]).toEqual([]);
    tell('render.queue.progress', { ...step, job: 'job-2', render: 'render-2' });
    tell('render.queue.progress', { ...step, job: 'job-2', render: 'render-2', state: 'failed' });
    expect(store.getSnapshot().progress.size).toBe(0);
    tell('render.queue.progress', { state: 'running' });
    expect(store.getSnapshot().progress.size).toBe(0);
  });

  it('lists the presets again as the library changes', async () => {
    const { bridge, call, answers, tell } = engine();
    const store = new Deliver(bridge);
    await store.refresh(1);
    const mine: RenderPreset = { id: 'Mine', builtin: false, group: 'user', name: 'Mine', extension: 'mp4', settings: { codec: 'h264', quality: 'high' }, quick_export: false };
    answers.set('render.presets.list', () => ({ presets: [...builtin, mine], unusable: [{ id: 'x', file: 'x.json', message: 'not JSON' }] }));
    const asked = call.mock.calls.length;
    tell('render.presets.changed', {});
    await settle();
    expect(call.mock.calls.slice(asked).map(([method]) => method)).toEqual(['render.presets.list']);
    expect(store.getSnapshot().presets.at(-1)).toEqual(mine);
    expect(store.getSnapshot().unusable).toEqual([{ id: 'x', file: 'x.json', message: 'not JSON' }]);
  });

  it('starts anew with another engine, whose serial counts from its own start', async () => {
    const { bridge, answers, tell, event } = engine();
    const store = new Deliver(bridge);
    await store.refresh(1);
    tell('render.queue.changed', queueOf(40, [job('job-7', 'done')]));
    answers.set('render.queue.list', () => queueOf(2, [job('job-7', 'interrupted')]));
    event({ kind: 'opened', session: 2, project: 'C:\\film\\.columbina\\studio', owned: true, pid: 1, revision: 0 });
    expect(store.getSnapshot()).toMatchObject({ session: 2, queue: null });
    await settle();
    expect(store.getSnapshot().queue).toEqual(queueOf(2, [job('job-7', 'interrupted')]));
    // What the engine that ended still tells is not of this one.
    tell('render.queue.changed', queueOf(41, []), 1);
    expect(store.getSnapshot().queue?.serial).toBe(2);
  });

  it('says what the engine said where it could not be read, and takes no answer that is no queue', async () => {
    const { bridge, answers } = engine();
    const store = new Deliver(bridge);
    answers.delete('render.queue.list');
    await store.refresh(1);
    expect(store.getSnapshot()).toMatchObject({ queue: null, problem: 'no render.queue.list' });
    answers.set('render.queue.list', () => ({}));
    answers.set('render.presets.list', () => ({}));
    await store.refresh(1);
    expect(store.getSnapshot()).toMatchObject({ queue: null, presets: [], unusable: [], problem: null });
  });
});

describe('the queue and the presets of the replay in a browser', () => {
  afterEach(() => { vi.useRealTimers(); });

  it('has one preset of each group of the studio, as the engine lists it but for its note', () => {
    expect(REPLAY_PRESETS.map(preset => preset.group)).toEqual(['bilibili', 'douyin', 'youtube', 'master', 'audio']);
    for (const preset of REPLAY_PRESETS) {
      const { note: _note, ...listed } = builtin.find(each => each.id === preset.id)!;
      expect(preset, preset.id).toEqual(listed);
      expect(isRenderPreset(preset), preset.id).toBe(true);
    }
  });

  it('applies a preset to a timeline by its frame rate, and warns of a picture that is cropped or enlarged', () => {
    const landscape: Timeline = fixtureTimeline([clip('c1', 0, 100)]);
    const [bilibili, douyin, , prores] = REPLAY_PRESETS;
    expect(appliedTo(bilibili, landscape)).toEqual({
      preset: 'Bilibili 1080p', extension: 'mp4', warnings: [],
      settings: { ...bilibili.settings, timeline: 't1', keyframe_interval: 13 },
    });
    // Above 30 frames a second, the higher rate of bits; a key frame every half second of its frames.
    const fast = appliedTo(bilibili, { ...landscape, rate: { num: 60000, den: 1001 } });
    expect(fast.settings).toMatchObject({ bitrate: { average: 12000000, max: 18000000 }, keyframe_interval: 30 });
    // A vertical preset on a landscape timeline keeps the middle of the picture.
    expect(appliedTo(douyin, landscape).warnings.map(each => each.warning)).toEqual(['crop', 'enlarged']);
    expect(appliedTo(douyin, landscape).warnings[0]).toMatchObject({ timeline: { width: 1920, height: 1080 }, size: { width: 1080, height: 1920 } });
    expect(appliedTo(douyin, { ...landscape, width: 1080, height: 1920 }).warnings).toEqual([]);
    expect(appliedTo(bilibili, { ...landscape, width: 1280, height: 720 }).warnings.map(each => each.warning)).toEqual(['enlarged']);
    expect(appliedTo(prores, landscape)).toEqual({ preset: 'ProRes Master', extension: 'mov', warnings: [], settings: { ...prores.settings, timeline: 't1' } });
  });

  it('keeps jobs, runs them by a timer and tells of them as the engine does', async () => {
    vi.useFakeTimers();
    // A step of the clock, and what the replay tells of it, which it tells a moment later.
    const tick = async (ms: number) => { await vi.advanceTimersByTimeAsync(ms); await settle(); };
    const replay = createMockEngine();
    const told: [string, unknown][] = [];
    replay.onEvent((event) => { if (event.kind === 'notification' && event.method.startsWith('render.')) told.push([event.method, event.params]); });
    const film: Timeline = { ...fixtureTimeline([clip('c1', 0, 60)]), id: 't1', name: 'Cut', grade: emptyGrade() };
    expect(await replay.call('transaction.apply', { ops: [{ op: 'add_timeline', timeline: film }] })).toMatchObject({ ok: true });
    const options = { timeline: 't1', codec: 'h264' as const, quality: 'high' as const, subtitle_tracks: [] };
    // A job of a timeline that is not there, and one that writes the file of another, are refused, and nothing is kept.
    expect(await replay.addToQueue!({ language: 'en', jobs: [{ options: { ...options, timeline: 't9' }, file: 'x', extension: 'mp4' }] })).toMatchObject({ ok: false, error: { data: { reason: 'missing' } } });
    expect(await replay.addToQueue!({ language: 'en', jobs: [{ options, file: 'same', extension: 'mp4' }, { options, file: 'SAME', extension: 'mp4' }] }))
      .toMatchObject({ ok: false, error: { data: { reason: 'duplicate', index: 1 } } });
    expect(await replay.call('render.queue.list')).toMatchObject({ ok: true, result: { jobs: [], running: false } });
    const added = await replay.addToQueue!({ language: 'en', utc_offset: 480, jobs: [
      { options, file: '{timeline}_{resolution}', extension: 'mp4', preset: 'YouTube 1080p' },
      { options: { ...options, range: { from: 0, to: 30 } }, file: 'part', extension: 'mp4', name: 'Opening' },
    ] });
    expect(added).toMatchObject({ ok: true, result: { folder: { folder: 'folder-1', path: 'C:\\Exports' }, jobs: [
      { id: 'job-1', name: 'Cut', preset: 'YouTube 1080p', status: 'queued', utc_offset: 480, output: 'C:\\Exports\\Cut_1920x1080.mp4', settings: { path: 'C:\\Exports\\{timeline}_{resolution}.mp4' } },
      { id: 'job-2', name: 'Opening', status: 'queued', output: 'C:\\Exports\\part.mp4' },
    ] } });
    // A run of every job that waits: one at a time, each telling how far it is, and the run ends with the last.
    expect(await replay.call('render.queue.start', {})).toMatchObject({ ok: true, result: { started: ['job-1', 'job-2'] } });
    await tick(250);
    const listed = async () => ((await replay.call('render.queue.list')) as { result: RenderQueue }).result;
    expect((await listed()).jobs.map(each => each.status)).toEqual(['rendering', 'queued']);
    expect((await listed()).running).toBe(true);
    await tick(250);
    expect(told.filter(([method]) => method === 'render.queue.progress').at(-1)![1]).toMatchObject({ job: 'job-1', render: 'render-1', state: 'running', frame: 24, frames: 60, encoder: 'h264_nvenc' });
    // The job that renders is not taken away; the run is stopped, and the job that rendered says so.
    expect(await replay.call('render.queue.remove', { jobs: ['job-1'] })).toMatchObject({ ok: false, error: { data: { reason: 'rendering' } } });
    await tick(5000);
    const ended = await listed();
    expect(ended.running).toBe(false);
    expect(ended.jobs.map(each => [each.status, each.result?.frames])).toEqual([['done', 60], ['done', 30]]);
    expect(told.at(-1)).toEqual(['render.queue.changed', ended]);
    // Serials only grow.
    const serials = told.filter(([method]) => method === 'render.queue.changed').map(([, queue]) => (queue as RenderQueue).serial);
    expect(serials).toEqual([...serials].sort((one, other) => one - other));
    // Ended jobs are tried again, moved, changed while they wait, and cleared.
    expect(await replay.call('render.queue.retry', { jobs: ['job-2'] })).toMatchObject({ ok: true, result: { jobs: [{ id: 'job-2', status: 'queued' }] } });
    expect(await replay.call('render.queue.reorder', { jobs: ['job-2', 'job-1'] })).toMatchObject({ ok: true });
    expect(await replay.changeQueueJob!({ job: 'job-2', name: 'Titles', change: { options, file: 'titles', extension: 'mp4' } }))
      .toMatchObject({ ok: true, result: { id: 'job-2', name: 'Titles', output: 'C:\\Exports\\titles.mp4', status: 'queued' } });
    expect(await replay.changeQueueJob!({ job: 'job-1', name: 'x' })).toMatchObject({ ok: false, error: { data: { reason: 'not_queued' } } });
    expect(await replay.call('render.queue.clear', { which: 'finished' })).toMatchObject({ ok: true, result: { removed: ['job-1'] } });
    expect((await listed()).jobs.map(each => each.id)).toEqual(['job-2']);
    expect(await replay.call('render.queue.start', { jobs: ['job-2'] })).toMatchObject({ ok: true });
    await tick(500);
    expect(await replay.call('render.queue.stop', {})).toMatchObject({ ok: true, result: { stopped: 'job-2' } });
    expect((await listed())).toMatchObject({ running: false, jobs: [{ id: 'job-2', status: 'cancelled' }] });
    expect(await replay.call('render.queue.start', {})).toMatchObject({ ok: false, error: { data: { reason: 'empty' } } });
  });

  it('works out what a job would write before it is added, and what is in its way', async () => {
    vi.useFakeTimers();
    const tick = async (ms: number) => { await vi.advanceTimersByTimeAsync(ms); await settle(); };
    const replay = createMockEngine();
    const film: Timeline = { ...fixtureTimeline([clip('c1', 0, 30), clip('c2', 30, 30)]), id: 't1', name: 'Cut', grade: emptyGrade() };
    await replay.call('transaction.apply', { ops: [{ op: 'add_timeline', timeline: film }] });
    const options = { timeline: 't1', codec: 'h264' as const, quality: 'high' as const, subtitle_tracks: [] };
    const named = (file: string, more: Record<string, unknown> = {}, asked: { folder?: string | null; editing?: string } = {}) =>
      replay.nameQueueJob!({ folder: 'folder-1', ...asked, job: { options: { ...options, ...more }, file, extension: 'mp4', preset: 'Mine' } });
    // The variables of the queue filled, the names of the files without their folder, and nothing in the way.
    expect(await named('{Timeline}_{codec}_{fps}_{preset}')).toEqual({ ok: true, result: {
      name: 'Cut_h264_25_Mine.mp4', files: ['Cut_h264_25_Mine.mp4'], exists: [], duplicate: null, variables: ['timeline', 'codec', 'fps', 'preset'], placed: true,
    } });
    // The size and the rate of the film where the settings give them, else those of the timeline.
    expect(await named('{resolution}_{fps}', { size: { width: 1280, height: 720 }, rate: { num: 30000, den: 1001 } })).toMatchObject({ result: { name: '1280x720_29.97.mp4' } });
    // What refuses the job refuses the name alike.
    expect(await named('{timeline}_{shot}')).toMatchObject({ ok: false, error: { code: -32602, data: { reason: 'variable', variable: 'shot' } } });
    expect(await named('{clip}_{index}')).toMatchObject({ ok: false, error: { data: { reason: 'variable', variable: 'clip' } } });
    expect(await named('{timeline')).toMatchObject({ ok: false, error: { data: { reason: 'name' } } });
    expect(await named('x', { timeline: 't9' })).toMatchObject({ ok: false, error: { data: { reason: 'missing' } } });
    // Each clip as a file of its own: a film of each clip of the lowest track, named `{stem}_{index}` where nothing else is said.
    const clips = { mode: 'clips' as const };
    expect(await named('rushes', clips)).toEqual({ ok: true, result: {
      name: 'rushes.mp4', files: ['rushes_001.mp4', 'rushes_002.mp4'], exists: [], duplicate: null, variables: [], clips_name: '{stem}_{index}', placed: true,
    } });
    // The pattern written in the name of the file: the queue fills its own variables, and hands on those of each clip.
    expect(await named('{timeline}_{clip}_{index}', clips)).toMatchObject({ ok: true, result: {
      name: 'Cut__.mp4', files: ['Cut_c1_001.mp4', 'Cut_c2_002.mp4'], variables: ['timeline', 'clip', 'index'], clips_name: 'Cut_{clip}_{index}',
    } });
    // Or in the names of the films, of the clips of the range and of the tracks named alone.
    expect(await named('rushes', { ...clips, clips: { name: '{timeline}_{track}_{clip}', tracks: ['v1'] }, range: { from: 30, to: 60 } }))
      .toMatchObject({ ok: true, result: { files: ['Cut_V1_c2.mp4'], variables: ['timeline', 'track', 'clip'], clips_name: 'Cut_{track}_{clip}' } });
    expect(await named('rushes', { ...clips, clips: { tracks: ['v9'] } })).toMatchObject({ ok: true, result: { files: [] } });
    // Not in both, and no counter in a job of clips.
    expect(await named('{clip}', { ...clips, clips: { name: '{index}' } })).toMatchObject({ ok: false, error: { data: { reason: 'variable', variable: 'clip' } } });
    expect(await named('{timeline}_{counter}', clips)).toMatchObject({ ok: false, error: { data: { reason: 'variable', variable: 'counter' } } });
    expect(await named('{timeline}_{counter}')).toMatchObject({ ok: true, result: { name: 'Cut_001.mp4' } });
    // The method of the engine itself answers whole paths, which the shell keeps from the page: no method of the page, so it is asked as the shell would.
    const engine = replay.call as (method: string, params?: Record<string, unknown>) => Promise<unknown>;
    expect(await engine('render.queue.name', { settings: { ...options, path: 'D:\\Out\\{timeline}.mp4' } })).toEqual({ ok: true, result: {
      name: 'Cut.mp4', path: 'D:\\Out\\Cut.mp4', output: 'D:\\Out\\Cut.mp4', files: ['D:\\Out\\Cut.mp4'], variables: ['timeline'], exists: [], duplicate: null,
    } });
    expect(await engine('render.queue.name', { settings: options })).toMatchObject({ ok: false, error: { data: { reason: 'settings' } } });
    // A job that waits and writes the same file is in the way, but not in its own; with no folder chosen, nothing is said of it.
    expect(await replay.addToQueue!({ language: 'en', folder: 'folder-1', jobs: [{ options, file: '{timeline}', extension: 'mp4' }] })).toMatchObject({ ok: true, result: { jobs: [{ id: 'job-1', files: ['C:\\Exports\\Cut.mp4'] }] } });
    expect(await named('CUT')).toMatchObject({ ok: true, result: { name: 'CUT.mp4', duplicate: 'job-1', exists: [], placed: true } });
    expect(await named('CUT', {}, { editing: 'job-1' })).toMatchObject({ ok: true, result: { duplicate: null } });
    expect(await named('CUT', {}, { folder: null })).toMatchObject({ ok: true, result: { name: 'CUT.mp4', duplicate: null, placed: false } });
    expect(await named('CUT', {}, { folder: null, editing: 'job-1' })).toMatchObject({ ok: true, result: { placed: true } });
    // Once it is rendered its file is there: the name says so, and another job is refused unless it may replace it.
    expect(await replay.call('render.queue.start', {})).toMatchObject({ ok: true });
    await tick(5000);
    expect(await named('cut')).toMatchObject({ ok: true, result: { exists: ['cut.mp4'], duplicate: null } });
    expect(await replay.addToQueue!({ language: 'en', folder: 'folder-1', jobs: [{ options, file: 'cut', extension: 'mp4' }] })).toMatchObject({ ok: false, error: { data: { reason: 'exists', index: 0 } } });
    expect(await replay.addToQueue!({ language: 'en', folder: 'folder-1', jobs: [{ options, file: 'cut', extension: 'mp4', replace: true }] })).toMatchObject({ ok: true, result: { jobs: [{ id: 'job-2' }] } });
  });

  it('renders each clip as a file of its own into a folder, and says the films that it wrote', async () => {
    vi.useFakeTimers();
    const tick = async (ms: number) => { await vi.advanceTimersByTimeAsync(ms); await settle(); };
    const replay = createMockEngine();
    const film: Timeline = { ...fixtureTimeline([clip('c1', 0, 30), clip('c2', 30, 30)]), id: 't1', name: 'Cut', grade: emptyGrade() };
    await replay.call('transaction.apply', { ops: [{ op: 'add_timeline', timeline: film }] });
    const options = { timeline: 't1', codec: 'prores' as const, quality: 'high' as const, subtitle_tracks: [], mode: 'clips' as const, clips: { handles: 4 } };
    const films = ['C:\\Exports\\Cut_c1_001.mov', 'C:\\Exports\\Cut_c2_002.mov'];
    const added = await replay.addToQueue!({ language: 'en', jobs: [{ options, file: '{timeline}_{clip}_{index}', extension: 'mov' }] });
    // Its output is the folder of its films, and its files are the films.
    expect(added).toMatchObject({ ok: true, result: { jobs: [{ id: 'job-1', status: 'queued', output: 'C:\\Exports', files: films, settings: { mode: 'clips', path: 'C:\\Exports\\{timeline}_{clip}_{index}.mov' } }] } });
    // Another job of clips that writes one of its films is in its way.
    expect(await replay.addToQueue!({ language: 'en', jobs: [{ options: { ...options, range: { from: 0, to: 30 } }, file: 'cut_{clip}_{index}', extension: 'mov' }] }))
      .toMatchObject({ ok: false, error: { data: { reason: 'duplicate', job: 'job-1' } } });
    expect(await replay.call('render.queue.start', {})).toMatchObject({ ok: true });
    await tick(5000);
    const listed = ((await replay.call('render.queue.list')) as { result: RenderQueue }).result;
    expect(listed.jobs).toMatchObject([{ id: 'job-1', status: 'done', output: 'C:\\Exports', result: { written: films, frames: 60 } }]);
    expect(listed.jobs[0].result).not.toHaveProperty('path');
  });

  it('lists its presets, applies one, and keeps those that are saved while the page lives', async () => {
    const replay = createMockEngine();
    const film: Timeline = { ...fixtureTimeline([clip('c1', 0, 60)]), id: 't1', name: 'Cut', grade: emptyGrade() };
    await replay.call('transaction.apply', { ops: [{ op: 'add_timeline', timeline: film }] });
    expect(await replay.call('render.presets.list')).toEqual({ ok: true, result: { presets: [...REPLAY_PRESETS], unusable: [] } });
    expect(await replay.call('render.presets.apply', { preset: 'builtin:prores_master', timeline: 't1' })).toMatchObject({ ok: true, result: { preset: 'ProRes Master', extension: 'mov' } });
    expect(await replay.call('render.presets.apply', { preset: 'builtin:prores_master', timeline: 't9' })).toMatchObject({ ok: false, error: { data: { reason: 'missing' } } });
    const saved = await replay.call('render.presets.save', { name: 'Mine', extension: 'mp4', settings: { codec: 'hevc', quality: 'high' }, quick_export: true });
    expect(saved).toEqual({ ok: true, result: { id: 'Mine', builtin: false, group: 'user', name: 'Mine', extension: 'mp4', settings: { codec: 'hevc', quality: 'high' }, quick_export: true } });
    expect(await replay.call('render.presets.save', { name: 'Mine', extension: 'mp4', settings: {} })).toMatchObject({ ok: false, error: { data: { reason: 'name_taken' } } });
    expect(await replay.call('render.presets.save', { name: 'x', extension: 'mp4', settings: {}, preset: 'builtin:prores_master' })).toMatchObject({ ok: false, error: { data: { reason: 'builtin' } } });
    expect(await replay.call('render.presets.rename', { preset: 'Mine', name: 'Mine 2' })).toMatchObject({ ok: true, result: { id: 'Mine', name: 'Mine 2' } });
    expect(await replay.call('render.presets.remove', { preset: 'builtin:audio_only' })).toMatchObject({ ok: false, error: { data: { reason: 'builtin' } } });
    expect(await replay.call('render.presets.remove', { preset: 'Mine' })).toEqual({ ok: true, result: { removed: 'Mine' } });
    expect(await replay.call('render.presets.list')).toMatchObject({ result: { presets: REPLAY_PRESETS.map(preset => ({ id: preset.id })) } });
    // The replay writes no file, and shows none.
    expect(await replay.revealQueueJob!('job-1')).toBe(false);
    expect(await replay.importRenderPresets!({ language: 'en' })).toEqual({ ok: true, result: null });
    expect(await replay.chooseDeliverFolder!({ language: 'en' })).toEqual({ ok: true, result: { folder: 'folder-1', path: 'C:\\Exports' } });
  });
});
