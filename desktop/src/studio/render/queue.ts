/**
 * The render queue and the render presets as the engine has them (PROTOCOL.md, "The render queue" and "Render presets"; plan of
 * phase 5, T9 and T10): what it answers and tells of them, and what reads it. The presets of the studio are one table in the
 * engine; the page keeps no copy of it, and is tested against the file that the engine's tests keep of it
 * (`engine/crates/server/tests/data/render-presets.json`). The Deliver page (T11) shows it, and the preset row of Quick Export
 * (T12) is built on it.
 */
import type {
  PhotoExported, RenderAudio, RenderBurnData, RenderBurnIn, RenderClips, RenderCodec, RenderHdr, RenderLight, RenderNormalization,
  RenderOptions, RenderPicture, RenderProfile, RenderProgress, RenderQuality, RenderRateConversion, RenderScaling, RenderSubtitleFormat,
  RenderWatermark,
} from '../engine';

/**
 * A folder that the user chose in the dialog of the system for the videos of the Deliver page: the name that the shell gave it,
 * which the page asks for it by, and its path, which the page shows and cannot give back as a folder.
 */
export interface DeliverFolder { folder: string; path: string }

/**
 * A job of the render queue as the Deliver page asks the shell to add it, or to change one to: `options`, what an export of the
 * window may ask (the shell checks it as it checks `render`); `file`, the name of its file without its folder and its extension,
 * which may hold the variables of the queue (`{timeline}`); its `extension`; whether it may replace a file that is there; and its
 * name and the name of its preset, to read. The folder is the shell's.
 */
export interface QueueJobAsked {
  options: RenderOptions;
  file: string;
  extension: string;
  replace?: boolean;
  name?: string;
  preset?: string;
}

/** What `addToQueue` of the bridge answers: the jobs added, and the folder that they render into, for the page to keep. */
export interface QueueAdded { jobs: RenderJob[]; folder: DeliverFolder }

/**
 * What the Deliver page asks the shell of the name of a job before it is added (`nameQueueJob` of the bridge): the job as
 * `addToQueue` takes one, the folder as the shell named it (null where none is chosen yet), the clock of whoever asks, and the
 * job of the queue that is being changed to it, which is not in its own way.
 */
export interface QueueNameAsked {
  folder: string | null;
  job: QueueJobAsked;
  utc_offset?: number;
  editing?: string;
}

/**
 * What the shell answers of it, of what the engine says (`RenderQueueName`), without the folder: the name of the file with its
 * variables filled, the names of every file that the job would write (of a job of clips, its films), those of them that are
 * there, the job that waits or renders and writes one of them, the variables found, and of a job of clips the pattern of the
 * names of its films. `placed` is whether a folder was known: where it is false, nothing is said of what is in the way.
 */
export interface QueueNamed {
  missing_fonts?: string[];
  estimated_bytes?: number;
  available_bytes?: number;
  name: string | null;
  files: string[];
  exists: string[];
  duplicate: string | null;
  variables: string[];
  clips_name?: string;
  placed: boolean;
}

/** Where a job of the queue stands: `interrupted` is one whose engine ended while it rendered. */
export type RenderJobStatus = 'queued' | 'rendering' | 'done' | 'failed' | 'cancelled' | 'interrupted';
export const RENDER_JOB_STATUSES: readonly RenderJobStatus[] = ['queued', 'rendering', 'done', 'failed', 'cancelled', 'interrupted'];

/** What a job renders: a timeline (its settings are the params of `render.start`) or photos (those of `photo.export`). */
export type RenderJobKind = 'timeline' | 'photos';

/** The codec of the picture of an export, as `render.start` takes it. */
export type RenderJobCodec = RenderCodec;

/** The settings of a job of a timeline: the params of `render.start` without `revision`. The name of the file of `path` may hold variables (`{timeline}`). */
export interface RenderJobSettings extends RenderPicture {
  timeline: string;
  path: string;
  codec?: RenderJobCodec;
  quality?: RenderQuality;
  /** `null`: the sound alone. */
  video?: null;
  audio?: RenderAudio;
  range?: { from: number; to: number };
  subtitle_tracks?: string[];
  subtitle_formats?: RenderSubtitleFormat[];
  burn_in?: RenderBurnIn;
  hdr?: RenderHdr;
  /**
   * `clips`: each clip as a file of its own, in the folder of `path`. The names of the videos are the pattern `clips.name`, in which
   * the variables of the queue may be written beside `{stem}`, `{index}`, `{clip}`, `{reel}` and `{track}`; or the name of the file
   * of `path`, where it holds `{clip}`, `{reel}`, `{index}` or `{track}` and no `clips.name` is given.
   */
  mode?: 'single' | 'clips';
  clips?: RenderClips;
  replace?: boolean;
}

/** What a job that is done came to: what the last `render.progress` of its export told, and the bytes of its file. */
export interface RenderJobResult {
  missing_fonts?: string[];
  flow_error?: string;
  reason?: string;
  missing_luts?: import('../engine').MissingLut[];
  path?: string;
  bytes?: number;
  frame: number;
  frames: number;
  fps: number;
  encoder?: string;
  /** Whether Windows wrote the video, or ProRes in its place, where the graphics card has no encoder for it. */
  fallback?: boolean;
  message?: string;
  normalization?: RenderNormalization;
  /** Of a film of PQ: the light of its content. */
  light?: RenderLight;
  /** Of a job of clips: the videos that it wrote; alone, where the job failed or was stopped after it had finished some. */
  written?: string[];
  clips?: { index: number; count: number; clip: string; frame: number; frames: number };
  /** Of photos. */
  kind?: 'photos';
  failed?: number;
  files?: PhotoExported[];
}

/** A job of the render queue. */
export interface RenderJob {
  /** `job-<n>`, never given twice in a project. */
  id: string;
  name: string;
  kind: RenderJobKind;
  /** Of photos, the params of `photo.export`. */
  settings: RenderJobSettings | Record<string, unknown>;
  /** The name of the preset that it was made from, to read. */
  preset?: string;
  /** The minutes that the clock of whoever added it is ahead of UTC: `{date}` and `{time}` of its name are of that clock. */
  utc_offset: number;
  status: RenderJobStatus;
  /** The file that it writes (of photos and of a job of clips, the folder): as its name is made now, as it was made when it started, then the file written. */
  output?: string;
  /** Every file that it writes, as `render.files` says them: the video, or the video of each clip, and what is written beside it. */
  files?: string[];
  progress?: { frame: number; frames: number; fps: number };
  /** RFC 3339, UTC. */
  added: string;
  started?: string;
  ended?: string;
  /** The revision of the project that it rendered: the snapshot is taken when the job starts. */
  revision?: number;
  /** While it renders, the job of its export. */
  render?: string;
  result?: RenderJobResult;
  /** Why it failed, or was stopped. */
  error?: string;
}

/** The queue as `render.queue.list` answers it and `render.queue.changed` tells it. */
export interface RenderQueue {
  jobs: RenderJob[];
  /** Whether a run goes on: `render.start` is refused as `busy` meanwhile. */
  running: boolean;
  run?: string[];
  /** Grows with each change: of two, the one of the greater serial is the later. */
  serial: number;
  /** The file that a `renders.json` that was no table was set aside as. */
  set_aside?: string;
  read_error?: string;
}

/** `render.queue.progress`: what the export of a job tells, with `job` the job of the queue and `render` its export. */
export interface RenderQueueProgress extends RenderProgress {
  render: string;
}

/**
 * `render.queue.name`: what a job of a timeline with some settings would write, were it added now, for a page to show as the name
 * is typed; and what is in its way, which refuses nothing here (`render.queue.add` would refuse it as `exists` or `duplicate`).
 * Its settings name a path, so the shell asks it (`engine-queue-name`), and answers the page a `QueueNamed`.
 */
export interface RenderQueueName {
  /** The name of the file that `path` names, its variables filled; null where the path names none. */
  name: string | null;
  path: string;
  /** What the job is shown to write: that file; of a job of clips, the folder of its films. */
  output: string;
  files: string[];
  /** The variables found in the name, by their names, each once, in the order they are written. */
  variables: string[];
  /** The files of it that are there. */
  exists: string[];
  /** The job that waits or renders and writes one of its files. */
  duplicate: string | null;
  /** Of a job of clips: the pattern of the names of its films as it is handed on to the export. */
  clips_name?: string;
}

/** A job as `render.queue.add` takes it. */
export interface NewRenderJob {
  settings: RenderJobSettings | Record<string, unknown>;
  kind?: RenderJobKind;
  name?: string;
  preset?: string;
}

/** Whose a preset is: a platform or a kind of the studio's, or the user's. */
export type RenderPresetGroup = 'bilibili' | 'douyin' | 'youtube' | 'master' | 'audio' | 'user';
export const RENDER_PRESET_GROUPS: readonly RenderPresetGroup[] = ['bilibili', 'douyin', 'youtube', 'master', 'audio', 'user'];

/** The settings of a preset: params of `render.start`, those that are of no one export. */
export interface RenderPresetSettings extends Omit<RenderPicture, 'start_timecode'> {
  codec?: RenderJobCodec;
  quality?: RenderQuality;
  video?: null;
  audio?: Omit<RenderAudio, 'bus'>;
  subtitle_formats?: RenderSubtitleFormat[];
  /** What is burned in: a line of data, and a watermark of text. The picture of a watermark is a file of one computer, and of no preset. */
  burn_in?: { watermark?: Extract<RenderWatermark, { text: string }>; data?: RenderBurnData };
  hdr?: RenderHdr;
  mode?: 'single' | 'clips';
  /** Without its tracks, which are of one timeline. */
  clips?: Omit<RenderClips, 'tracks'>;
}
/** What a preset's settings may hold. */
const PRESET_SETTINGS: readonly (keyof RenderPresetSettings)[] = [
  'codec', 'quality', 'video', 'audio', 'profile', 'alpha', 'size', 'bitrate', 'keyframe_interval', 'b_frames', 'encoder',
  'rate', 'rate_conversion', 'subtitle_formats', 'burn_in', 'hdr', 'mode', 'clips',
];
const CODECS: readonly RenderJobCodec[] = ['h264', 'hevc', 'prores', 'av1', 'dnxhr'];
const QUALITIES: readonly RenderQuality[] = ['high', 'medium', 'small'];
const PROFILES: readonly RenderProfile[] = [
  'proxy', 'lt', '422', 'hq', '4444', '4444xq', 'baseline', 'main', 'high', 'main10', 'dnxhr_lb', 'dnxhr_sq', 'dnxhr_hq', 'dnxhr_hqx', 'dnxhr_444',
];
const SCALINGS: readonly RenderScaling[] = ['fit', 'fill', 'stretch'];
const RATE_CONVERSIONS: readonly RenderRateConversion[] = ['nearest', 'blend', 'flow'];
const SUBTITLE_FORMATS: readonly RenderSubtitleFormat[] = ['srt', 'vtt', 'embedded', 'burned'];

/** A render preset, as `render.presets.list` gives it. */
export interface RenderPreset {
  /** Of the studio's, `builtin:<key>`; of the user's, the name of its file. */
  id: string;
  builtin: boolean;
  group: RenderPresetGroup;
  /** Of the studio's: whether its numbers are those that its platform publishes. */
  official?: boolean;
  name: string;
  /** What it is for, and where its numbers are from. */
  note?: string;
  /** The extension of the file that it writes. */
  extension: string;
  settings: RenderPresetSettings;
  /** The `bitrate` of a timeline of more than 30 frames a second. */
  high_rate_bitrate?: { average: number; max?: number };
  /** The seconds from a key frame to the next, made frames of the timeline. */
  keyframe_seconds?: number;
  /** Whether Quick Export offers it. */
  quick_export: boolean;
}

/** A file of the library of presets that is no preset, and why. */
export interface UnusableRenderPreset { id: string; file: string; message: string }

/** What the page is to say of a preset applied to a timeline: its picture is cut to its middle, or made larger. */
export interface RenderPresetWarning {
  warning: 'crop' | 'bars' | 'enlarged';
  message: string;
  timeline: { width: number; height: number };
  size: { width: number; height: number };
}

/** `render.presets.apply`: the settings of an export of a timeline by a preset, lacking only its `path` (of `extension`) and what else is of the one export. */
export interface RenderPresetApplied {
  preset: string;
  extension: string;
  settings: RenderPresetSettings & { timeline: string };
  warnings: RenderPresetWarning[];
}

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);
const isWhole = (value: unknown): value is number => typeof value === 'number' && Number.isInteger(value) && value >= 0;
const isRate = (value: unknown): boolean => isObject(value) && isWhole(value.average) && value.average > 0
  && (value.max === undefined || (isWhole(value.max) && value.max >= value.average));

/** Whether `value` is the settings of a preset: nothing but what a preset may hold, each as `render.start` takes it. */
export function isRenderPresetSettings(value: unknown): value is RenderPresetSettings {
  if (!isObject(value)) return false;
  if (Object.keys(value).some(key => !(PRESET_SETTINGS as readonly string[]).includes(key))) return false;
  const alone = 'video' in value;
  if (alone ? value.video !== null || 'codec' in value || 'quality' in value : !('codec' in value && 'quality' in value)) return false;
  if (!alone && (!(CODECS as readonly unknown[]).includes(value.codec) || !(QUALITIES as readonly unknown[]).includes(value.quality))) return false;
  if (value.profile !== undefined && !(PROFILES as readonly unknown[]).includes(value.profile)) return false;
  if (value.alpha !== undefined && typeof value.alpha !== 'boolean') return false;
  const size = value.size;
  if (size !== undefined) {
    const even = (side: unknown) => isWhole(side) && side >= 2 && side <= 16384 && side % 2 === 0;
    if (!isObject(size) || !even(size.width) || !even(size.height)) return false;
    if (size.scaling !== undefined && !(SCALINGS as readonly unknown[]).includes(size.scaling)) return false;
  }
  if (value.bitrate !== undefined && !isRate(value.bitrate)) return false;
  if (value.keyframe_interval !== undefined && !isWhole(value.keyframe_interval)) return false;
  if (value.b_frames !== undefined && !isWhole(value.b_frames)) return false;
  if (value.encoder !== undefined && typeof value.encoder !== 'string') return false;
  const rate = value.rate;
  if (rate !== undefined && !(isObject(rate) && isWhole(rate.num) && isWhole(rate.den) && rate.num > 0 && rate.den > 0)) return false;
  if (value.rate_conversion !== undefined && (rate === undefined || !(RATE_CONVERSIONS as readonly unknown[]).includes(value.rate_conversion))) return false;
  const formats = value.subtitle_formats;
  if (formats !== undefined && !(Array.isArray(formats) && formats.length > 0 && formats.every(format => (SUBTITLE_FORMATS as readonly unknown[]).includes(format)))) return false;
  if (value.mode !== undefined && value.mode !== 'single' && value.mode !== 'clips') return false;
  // What is of one timeline, or of one computer, is of no preset: the tracks of clips, the picture of a watermark.
  if (value.clips !== undefined && !(isObject(value.clips) && !('tracks' in value.clips))) return false;
  const burn = value.burn_in;
  if (burn !== undefined && !(isObject(burn) && (burn.watermark === undefined || (isObject(burn.watermark) && !('image' in burn.watermark))))) return false;
  if (value.hdr !== undefined && !isObject(value.hdr)) return false;
  return value.audio === undefined || (isObject(value.audio) && !('bus' in value.audio));
}

/** Whether `value` is a render preset as the engine lists it. */
export function isRenderPreset(value: unknown): value is RenderPreset {
  if (!isObject(value)) return false;
  return typeof value.id === 'string' && value.id !== ''
    && typeof value.builtin === 'boolean'
    && value.builtin === value.id.startsWith('builtin:')
    && (RENDER_PRESET_GROUPS as readonly unknown[]).includes(value.group)
    && (value.group === 'user') !== value.builtin
    && (value.official === undefined || typeof value.official === 'boolean')
    && typeof value.name === 'string' && value.name !== ''
    && (value.note === undefined || typeof value.note === 'string')
    && typeof value.extension === 'string' && /^[a-z0-9]{1,8}$/.test(value.extension)
    && isRenderPresetSettings(value.settings)
    && (value.high_rate_bitrate === undefined || (isRate(value.high_rate_bitrate) && value.settings.bitrate !== undefined))
    && (value.keyframe_seconds === undefined
      || (typeof value.keyframe_seconds === 'number' && value.keyframe_seconds >= 0.1 && value.keyframe_seconds <= 60
        && value.settings.keyframe_interval === undefined))
    && typeof value.quick_export === 'boolean';
}

/** Whether `value` is a job of the queue as the engine lists it. */
export function isRenderJob(value: unknown): value is RenderJob {
  if (!isObject(value)) return false;
  const text = (key: string) => value[key] === undefined || typeof value[key] === 'string';
  return typeof value.id === 'string' && typeof value.name === 'string'
    && (value.kind === 'timeline' || value.kind === 'photos')
    && isObject(value.settings)
    && (RENDER_JOB_STATUSES as readonly unknown[]).includes(value.status)
    && typeof value.utc_offset === 'number' && typeof value.added === 'string'
    && ['preset', 'output', 'started', 'ended', 'render', 'error'].every(text)
    && (value.revision === undefined || isWhole(value.revision))
    && (value.files === undefined || (Array.isArray(value.files) && value.files.every(file => typeof file === 'string')))
    && (value.progress === undefined || isObject(value.progress))
    && (value.result === undefined || isObject(value.result));
}

/** Of the queue that is kept and one that is told, the later: changes are told by several threads of the engine, in any order. */
export function latestQueue(kept: RenderQueue | null, told: RenderQueue): RenderQueue {
  return kept !== null && kept.serial > told.serial ? kept : told;
}

/** Whether a job has ended, one way or another: it may be tried again (`render.queue.retry`) and cleared. */
export function jobEnded(job: Pick<RenderJob, 'status'>): boolean {
  return job.status !== 'queued' && job.status !== 'rendering';
}

/** The presets that Quick Export offers, in the order they are listed. */
export function quickExportPresets(presets: readonly RenderPreset[]): RenderPreset[] {
  return presets.filter(preset => preset.quick_export);
}

/** The minutes that the clock here is ahead of UTC, as `render.queue.add` takes it (`utc_offset`). */
export function utcOffset(now: Date = new Date()): number {
  return -now.getTimezoneOffset();
}

/**
 * The job that a preset applied to a timeline makes: its settings, with the file `path` (whose name may hold variables, and whose
 * extension is the preset's) and what else is of the one export.
 */
export function jobOf(
  applied: RenderPresetApplied, path: string,
  more: Pick<RenderJobSettings, 'range' | 'subtitle_tracks' | 'replace' | 'start_timecode'> & { name?: string } = {},
): NewRenderJob {
  const { name, ...ofTheExport } = more;
  const settings: RenderJobSettings = { ...applied.settings, path, ...ofTheExport };
  return { settings, preset: applied.preset, ...(name === undefined ? {} : { name }) };
}
