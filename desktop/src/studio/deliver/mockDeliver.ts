/**
 * The render queue and the render presets of the replay in a browser, which has no shell and no engine: enough of them for the
 * Deliver page to be used there. Jobs are kept while the page lives, and a run of them goes on by a timer, a job a few seconds
 * long, telling what the engine tells (`render.queue.changed`, `render.queue.progress`); nothing is written. A job is refused
 * as the engine refuses one that names no timeline of the project, or the file of another that waits.
 *
 * The presets are one of each group of the studio's, as the engine's tests keep them
 * (`engine/crates/server/tests/data/render-presets.json`, to which `tests/deliver-mock.test.ts` holds them), without the notes
 * that the engine says of each; and those that the user saves, kept in memory.
 */
import type { EngineBridge } from '../../bridge';
import type { EngineAnswer, Project, Timeline } from '../engine';
import type { QueueJobAsked, RenderJob, RenderPreset, RenderPresetApplied, RenderPresetWarning, RenderQueue } from '../render/queue';
import { jobEnded } from '../render/queue';
import { leafOf } from './form';

/** One preset of each group of the studio's, as the engine lists it, without its note. */
export const REPLAY_PRESETS: readonly RenderPreset[] = [
  {
    id: 'builtin:bilibili_1080p', builtin: true, group: 'bilibili', official: false, name: 'Bilibili 1080p', extension: 'mp4',
    settings: { codec: 'h264', quality: 'high', size: { width: 1920, height: 1080, scaling: 'fit' }, bitrate: { average: 8000000, max: 12000000 },
      audio: { codec: 'aac', bitrate: 320000, rate: 48000 }, profile: 'high' },
    high_rate_bitrate: { average: 12000000, max: 18000000 }, quick_export: true, keyframe_seconds: 0.5,
  },
  {
    id: 'builtin:douyin_vertical', builtin: true, group: 'douyin', official: false, name: 'Douyin / TikTok Vertical', extension: 'mp4',
    settings: { codec: 'h264', quality: 'high', size: { width: 1080, height: 1920, scaling: 'fill' }, bitrate: { average: 8000000, max: 12000000 },
      audio: { codec: 'aac', bitrate: 256000, rate: 48000 }, profile: 'high' },
    high_rate_bitrate: { average: 12000000, max: 18000000 }, quick_export: true, keyframe_seconds: 0.5,
  },
  {
    id: 'builtin:youtube_1080p', builtin: true, group: 'youtube', official: true, name: 'YouTube 1080p', extension: 'mp4',
    settings: { codec: 'h264', quality: 'high', size: { width: 1920, height: 1080, scaling: 'fit' }, bitrate: { average: 8000000, max: 12000000 },
      audio: { codec: 'aac', bitrate: 320000, rate: 48000 }, profile: 'high' },
    high_rate_bitrate: { average: 12000000, max: 18000000 }, quick_export: true, keyframe_seconds: 0.5,
  },
  {
    id: 'builtin:prores_master', builtin: true, group: 'master', official: true, name: 'ProRes Master', extension: 'mov',
    settings: { codec: 'prores', quality: 'high', profile: 'hq', audio: { codec: 'pcm_s24le' } }, quick_export: true,
  },
  {
    id: 'builtin:audio_only', builtin: true, group: 'audio', official: true, name: 'Audio Only', extension: 'wav',
    settings: { video: null, audio: { codec: 'pcm_s24le' } }, quick_export: true,
  },
];

/** The folder that the replay renders into, which is nowhere. */
const FOLDER = { folder: 'folder-1', path: 'C:\\Exports' } as const;
/** How often a job of the replay tells of itself, and how many frames it then has done. */
const STEP_MS = 250;
const STEP_FRAMES = 24;
const ENCODER = 'h264_nvenc';

const refused = (code: number, message: string, data: Record<string, unknown>): EngineAnswer<never> => ({ ok: false, error: { code, message, data } });
const framesOfTimeline = (timeline: Timeline | undefined) => Math.max(0, ...(timeline?.tracks ?? []).map((track) => {
  const last = (track.kind === 'subtitle' ? track.cues : track.clips).at(-1);
  return last ? last.start + last.length : 0;
}));

/** What the preset of the replay makes of a timeline, as `render.presets.apply` answers: its settings by the frame rate, and what the page is to warn of. */
export function appliedTo(preset: RenderPreset, timeline: Timeline): RenderPresetApplied {
  const fps = timeline.rate.num / Math.max(1, timeline.rate.den);
  const { high_rate_bitrate: high, keyframe_seconds: seconds } = preset;
  const settings = {
    ...preset.settings, timeline: timeline.id,
    ...(high !== undefined && fps > 30 ? { bitrate: high } : {}),
    ...(seconds !== undefined ? { keyframe_interval: Math.max(1, Math.min(6000, Math.round(seconds * fps))) } : {}),
  };
  const size = preset.settings.size;
  const warnings: RenderPresetWarning[] = [];
  const of = { timeline: { width: timeline.width, height: timeline.height }, size: size ? { width: size.width, height: size.height } : { width: timeline.width, height: timeline.height } };
  if (size && size.scaling === 'fill' && size.width * timeline.height !== size.height * timeline.width) {
    warnings.push({ warning: 'crop', message: 'the preset fills a picture of another shape than the timeline has', ...of });
  }
  if (size && (size.width > timeline.width || size.height > timeline.height)) warnings.push({ warning: 'enlarged', message: 'the picture of the timeline is made larger than it is', ...of });
  return { preset: preset.name, extension: preset.extension, settings, warnings };
}

/**
 * The queue and the presets of the replay: `call` answers the methods of the engine that are of them (undefined for any
 * other), and `bridge` is what the shell does for the Deliver page. `notify` tells the page as the engine would; `project`
 * gives the project of the replay as it is.
 */
export function mockDeliver(notify: (method: string, params: unknown) => void, project: () => { project: Project; revision: number }) {
  let queue: RenderQueue = { jobs: [], running: false, serial: 0 };
  let next = 1;
  let user: RenderPreset[] = [];
  let run: string[] = [];
  let timer: ReturnType<typeof setInterval> | null = null;
  const ok = <T,>(result: T): EngineAnswer<T> => ({ ok: true, result });
  const stamp = () => new Date().toISOString().replace(/\.\d+Z$/, 'Z');
  const changed = (jobs: RenderJob[], running = queue.running) => {
    queue = { jobs, running, serial: queue.serial + 1 };
    notify('render.queue.changed', queue);
  };
  const timelineOf = (id: unknown) => project().project.timelines.find(each => each.id === id);
  const presets = () => [...REPLAY_PRESETS, ...[...user].sort((one, other) => one.name.localeCompare(other.name))];
  const presetOf = (id: unknown) => presets().find(each => each.id === id);
  const idsOf = (params: Record<string, unknown>) => (Array.isArray(params.jobs) ? params.jobs.map(String) : []);
  /** The name of a file with its variables filled, as the engine fills them when a job starts: those that the replay knows. */
  const filled = (path: string, job: Pick<RenderJob, 'preset'>, timeline: Timeline | undefined, codec: string) => {
    const size = `${timeline?.width ?? 1920}x${timeline?.height ?? 1080}`;
    const known: Record<string, string> = {
      timeline: timeline?.name ?? '', project: 'Replay', preset: job.preset ?? '', codec, resolution: size, width: size.split('x')[0], height: size.split('x')[1],
      fps: String(Number(((timeline?.rate.num ?? 25) / (timeline?.rate.den ?? 1)).toFixed(3))), date: stamp().slice(0, 10), time: stamp().slice(11, 19).replace(/:/g, ''), counter: '001',
    };
    const leaf = leafOf(path);
    return `${path.slice(0, path.length - leaf.length)}${leaf.replace(/\{([^{}]*)\}/g, (whole, name: string) => known[name.trim().toLowerCase()] ?? whole)}`;
  };
  /** A job as the queue keeps it, made of what the page asks; or why it is refused. */
  const made = (asked: QueueJobAsked, id: string, offset: number): RenderJob | EngineAnswer<never> => {
    const timeline = timelineOf(asked.options.timeline);
    if (!timeline) return refused(-32602, `there is no timeline ${asked.options.timeline}`, { reason: 'missing', timeline: asked.options.timeline });
    const settings = { ...asked.options, path: `${FOLDER.path}\\${asked.file}.${asked.extension}`, ...(asked.replace ? { replace: true } : {}) };
    const job = { preset: asked.preset };
    return {
      id, name: asked.name ?? timeline.name, kind: 'timeline', settings, ...(asked.preset === undefined ? {} : { preset: asked.preset }), utc_offset: offset,
      status: 'queued', output: filled(settings.path, job, timeline, asked.options.codec ?? asked.options.audio?.codec ?? 'audio'), added: stamp(),
    };
  };
  const duplicate = (job: RenderJob, others: readonly RenderJob[]) => others.find(other => other.id !== job.id && !jobEnded(other) && other.output?.toLowerCase() === job.output?.toLowerCase());
  const halt = () => { if (timer !== null) clearInterval(timer); timer = null; run = []; };
  /** A step of the run: the next job that waits starts, the one that renders goes on, and the run ends once none of it waits. */
  const step = () => {
    const rendering = queue.jobs.find(each => each.status === 'rendering');
    if (!rendering) {
      const id = run.find(each => queue.jobs.some(job => job.id === each && job.status === 'queued'));
      if (id === undefined) { halt(); changed(queue.jobs, false); return; }
      changed(queue.jobs.map((each) => {
        if (each.id !== id) return each;
        const settings = each.settings as QueueJobAsked['options'] & { path: string };
        const frames = settings.range ? settings.range.to - settings.range.from : framesOfTimeline(timelineOf(settings.timeline)) || 250;
        return { ...each, status: 'rendering' as const, started: stamp(), render: `render-${id.slice('job-'.length)}`, revision: project().revision, progress: { frame: 0, frames, fps: 0 } };
      }));
      return;
    }
    const frames = rendering.progress?.frames ?? 250;
    const frame = Math.min(frames, (rendering.progress?.frame ?? 0) + STEP_FRAMES);
    const fps = STEP_FRAMES * 1000 / STEP_MS;
    const told = { job: rendering.id, render: rendering.render ?? '', frame, frames, fps, path: rendering.output, encoder: ENCODER };
    if (frame < frames) {
      // How far a job is is in the table too, but the table is not told for each step of it.
      queue = { ...queue, jobs: queue.jobs.map(each => (each.id === rendering.id ? { ...each, progress: { frame, frames, fps } } : each)) };
      notify('render.queue.progress', { ...told, state: 'running' });
      return;
    }
    notify('render.queue.progress', { ...told, state: 'done' });
    changed(queue.jobs.map(each => (each.id === rendering.id ? {
      ...each, status: 'done' as const, ended: stamp(), progress: { frame, frames, fps },
      result: { path: rendering.output, bytes: frames * 40_000, frame, frames, fps, encoder: ENCODER },
    } : each)));
  };

  const call = (method: string, params: Record<string, unknown>): EngineAnswer | undefined => {
    switch (method) {
      case 'render.queue.list':
        return ok(queue);
      case 'render.queue.start': {
        const named = Array.isArray(params.jobs) ? idsOf(params) : null;
        const waiting = queue.jobs.filter(job => job.status === 'queued' && (named === null || named.includes(job.id))).map(job => job.id);
        if (named !== null && named.some(id => !waiting.includes(id))) return refused(-32001, 'a job that is named does not wait', { reason: 'not_queued' });
        if (waiting.length === 0) return refused(-32001, 'no job waits', { reason: 'empty' });
        run = [...new Set([...run, ...waiting])];
        changed(queue.jobs, true);
        if (timer === null) timer = setInterval(step, STEP_MS);
        return ok({ started: waiting, serial: queue.serial });
      }
      case 'render.queue.stop': {
        const rendering = queue.jobs.find(job => job.status === 'rendering');
        halt();
        changed(queue.jobs.map(job => (job === rendering ? { ...job, status: 'cancelled' as const, ended: stamp(), error: 'the job was stopped' } : job)), false);
        return ok({ stopped: rendering?.id ?? null });
      }
      case 'render.queue.remove': {
        const ids = idsOf(params);
        if (queue.jobs.some(job => ids.includes(job.id) && job.status === 'rendering')) return refused(-32001, 'the job is rendering', { reason: 'rendering' });
        changed(queue.jobs.filter(job => !ids.includes(job.id)));
        return ok({ removed: ids });
      }
      case 'render.queue.reorder': {
        const ids = idsOf(params);
        if (ids.length !== queue.jobs.length || queue.jobs.some(job => !ids.includes(job.id))) return refused(-32602, 'the order names every job once', { reason: 'order' });
        changed(ids.map(id => queue.jobs.find(job => job.id === id)!));
        return ok({});
      }
      case 'render.queue.clear': {
        const gone = queue.jobs.filter(job => (params.which === 'all' ? job.status !== 'rendering' : jobEnded(job))).map(job => job.id);
        changed(queue.jobs.filter(job => !gone.includes(job.id)));
        return ok({ removed: gone });
      }
      case 'render.queue.retry': {
        const ids = idsOf(params);
        if (queue.jobs.some(job => ids.includes(job.id) && !jobEnded(job))) return refused(-32001, 'the job has not ended', { reason: 'not_ended' });
        const again = (job: RenderJob): RenderJob => {
          const { progress: _progress, started: _started, ended: _ended, render: _render, result: _result, error: _error, revision: _revision, ...kept } = job;
          return { ...kept, status: 'queued' };
        };
        changed(queue.jobs.map(job => (ids.includes(job.id) ? again(job) : job)));
        return ok({ jobs: queue.jobs.filter(job => ids.includes(job.id)) });
      }
      case 'render.presets.list':
        return ok({ presets: presets(), unusable: [] });
      case 'render.presets.get': {
        const preset = presetOf(params.preset);
        return preset ? ok(preset) : refused(-32602, 'there is no such preset', { reason: 'missing' });
      }
      case 'render.presets.apply': {
        const preset = presetOf(params.preset);
        const timeline = timelineOf(params.timeline);
        if (!preset || !timeline) return refused(-32602, 'there is no such preset, or no such timeline', { reason: 'missing' });
        return ok(appliedTo(preset, timeline));
      }
      case 'render.presets.save': {
        const name = String(params.name ?? '').trim();
        const replaced = typeof params.preset === 'string' ? user.find(each => each.id === params.preset) : undefined;
        if (typeof params.preset === 'string' && !replaced) return refused(presetOf(params.preset) ? -32001 : -32602, 'that is no preset of the user', { reason: presetOf(params.preset) ? 'builtin' : 'missing' });
        if (name === '' || presets().some(each => each.name === name && each !== replaced)) return refused(-32001, 'a preset has that name already', { reason: 'name_taken' });
        const saved: RenderPreset = {
          id: replaced?.id ?? name, builtin: false, group: 'user', name, extension: String(params.extension ?? 'mp4'),
          settings: (params.settings ?? {}) as RenderPreset['settings'], quick_export: params.quick_export === true,
          ...(typeof params.note === 'string' ? { note: params.note } : {}),
        };
        user = [...user.filter(each => each.id !== saved.id), saved];
        notify('render.presets.changed', {});
        return ok(saved);
      }
      case 'render.presets.rename': {
        const preset = user.find(each => each.id === params.preset);
        const name = String(params.name ?? '').trim();
        if (!preset) return refused(-32001, 'that is no preset of the user', { reason: presetOf(params.preset) ? 'builtin' : 'missing' });
        if (name === '' || presets().some(each => each.name === name && each !== preset)) return refused(-32001, 'a preset has that name already', { reason: 'name_taken' });
        const renamed = { ...preset, name };
        user = user.map(each => (each === preset ? renamed : each));
        notify('render.presets.changed', {});
        return ok(renamed);
      }
      case 'render.presets.remove': {
        if (!user.some(each => each.id === params.preset)) return refused(-32001, 'that is no preset of the user', { reason: presetOf(params.preset) ? 'builtin' : 'missing' });
        user = user.filter(each => each.id !== params.preset);
        notify('render.presets.changed', {});
        return ok({ removed: params.preset });
      }
      default:
        return undefined;
    }
  };

  const bridge: Required<Pick<EngineBridge, 'chooseDeliverFolder' | 'addToQueue' | 'changeQueueJob' | 'revealQueueJob' | 'importRenderPresets' | 'exportRenderPresets' | 'chooseWatermark'>> = {
    async chooseDeliverFolder() { return ok({ ...FOLDER }); },
    async addToQueue(asked) {
      const jobs: RenderJob[] = [];
      for (const each of asked.jobs) {
        const job = made(each, `job-${next + jobs.length}`, asked.utc_offset ?? 0);
        if ('ok' in job) return job;
        const other = duplicate(job, [...queue.jobs, ...jobs]);
        if (other) return refused(-32001, 'another job writes that file', { reason: 'duplicate', path: job.output, job: other.id, index: jobs.length });
        jobs.push(job);
      }
      next += jobs.length;
      changed([...queue.jobs, ...jobs]);
      return ok({ jobs, folder: { ...FOLDER } });
    },
    async changeQueueJob(asked) {
      const job = queue.jobs.find(each => each.id === asked.job);
      if (!job) return refused(-32602, 'there is no such job', { reason: 'missing', job: asked.job });
      if (job.status !== 'queued') return refused(-32001, 'the job does not wait', { reason: 'not_queued' });
      let to: RenderJob = { ...job, ...(asked.name === undefined ? {} : { name: asked.name }), ...(asked.preset === undefined ? {} : { preset: asked.preset }) };
      if (asked.change !== undefined) {
        const again = made({ ...asked.change, name: asked.name ?? job.name, preset: asked.preset ?? asked.change.preset ?? job.preset }, job.id, job.utc_offset);
        if ('ok' in again) return again;
        to = { ...again, added: job.added };
        const other = duplicate(to, queue.jobs);
        if (other) return refused(-32001, 'another job writes that file', { reason: 'duplicate', path: to.output, job: other.id });
      }
      const changedJob = to;
      changed(queue.jobs.map(each => (each.id === job.id ? changedJob : each)));
      return ok(changedJob);
    },
    // The replay writes no file: there is none to show, none to read presets from and none to write them into.
    async revealQueueJob() { return false; },
    async importRenderPresets() { return ok(null); },
    async exportRenderPresets() { return ok(null); },
    async chooseWatermark() { return ok({ image: 'watermark-1', name: 'logo.png' }); },
  };
  return { call, bridge, stop: halt };
}
