/**
 * The export of photos (PROTOCOL.md, "Exporting photos"), as the Photo page asks for it and follows it: what its dialog chooses, kept
 * for the next time in this window; the request, which the shell completes with a folder chosen in the dialog of the system before
 * it calls `photo.export`; and the job of the queue of exports that it makes, followed by `render.progress` of `kind` `photos`,
 * cancelled with `render.cancel`, and summed up at its end by why the photos that could not be written were not.
 */
import type { EngineBridge, PhotoExportAsked } from '../../bridge';
import { callEngine, type EngineEvent, type PhotoExported, type PhotoExportParams, type PhotoExportSize, type RenderProgress } from '../engine';

export type PhotoFormat = PhotoExportParams['format'];
export type PhotoSpace = NonNullable<PhotoExportParams['space']>;
export const PHOTO_FORMATS: readonly PhotoFormat[] = ['jpeg', 'png', 'tiff'];
export const PHOTO_SPACES: readonly PhotoSpace[] = ['srgb', 'display_p3', 'adobe_rgb'];
/** The names of the formats and the spaces, the same in every language. */
export const FORMAT_NAMES: Readonly<Record<PhotoFormat, string>> = { jpeg: 'JPEG', png: 'PNG', tiff: 'TIFF' };
export const SPACE_NAMES: Readonly<Record<PhotoSpace, string>> = { srgb: 'sRGB', display_p3: 'Display P3', adobe_rgb: 'Adobe RGB (1998)' };
export type SizeMode = PhotoExportSize['mode'];
export const SIZE_MODES: readonly SizeMode[] = ['original', 'long_edge', 'short_edge', 'fit', 'percent'];
/** What a name pattern may name, in braces. */
export const NAME_TOKENS = ['name', 'photo', 'version', 'index', 'title', 'date'] as const;
export type NameToken = (typeof NAME_TOKENS)[number];
/** The longest suffix, and the most pixels of a side. */
export const LONGEST_SUFFIX = 64;
export const MOST_SIDE = 65535;

/**
 * What the dialog chooses: everything that `photo.export` takes but the photos and the folder. The sizes of each mode are kept
 * apart, so that going from one mode to another and back finds them as they were.
 */
export interface ExportChoices {
  format: PhotoFormat;
  quality: number;
  bits: 8 | 16;
  space: PhotoSpace;
  mode: SizeMode;
  pixels: number;
  width: number;
  height: number;
  percent: number;
  enlarge: boolean;
  strip_gps: boolean;
  name: string;
  suffix: string;
  overwrite: boolean;
  /** Whether each file says in its XMP how its version was retouched (Mark as retouched). */
  retouched_flag: boolean;
}

/** What the dialog chooses at first: JPEG of 90 in sRGB at its own size, named as its file, nothing replaced, not marked as retouched. */
export function defaultChoices(): ExportChoices {
  return {
    format: 'jpeg', quality: 90, bits: 8, space: 'srgb', mode: 'original', pixels: 2048, width: 1920, height: 1080, percent: 50,
    enlarge: false, strip_gps: false, name: '{name}', suffix: '', overwrite: false, retouched_flag: false,
  };
}

/** Where the choices of the dialog are kept, in this window. */
export const CHOICES_KEPT = 'clavilux.photo.export';

/** The choices that the dialog made last, as they were kept, each that is not one put back as at first; or as at first. */
export function keptChoices(): ExportChoices {
  const choices = defaultChoices();
  try {
    const read = JSON.parse(localStorage.getItem(CHOICES_KEPT) ?? 'null') as unknown;
    if (read === null || typeof read !== 'object') return choices;
    const kept = read as Record<string, unknown>;
    const number = (key: 'quality' | 'pixels' | 'width' | 'height' | 'percent') => {
      if (typeof kept[key] === 'number' && Number.isFinite(kept[key])) choices[key] = kept[key] as number;
    };
    (['quality', 'pixels', 'width', 'height', 'percent'] as const).forEach(number);
    if (PHOTO_FORMATS.includes(kept.format as PhotoFormat)) choices.format = kept.format as PhotoFormat;
    if (PHOTO_SPACES.includes(kept.space as PhotoSpace)) choices.space = kept.space as PhotoSpace;
    if (SIZE_MODES.includes(kept.mode as SizeMode)) choices.mode = kept.mode as SizeMode;
    if (kept.bits === 8 || kept.bits === 16) choices.bits = kept.bits;
    for (const key of ['enlarge', 'strip_gps', 'retouched_flag'] as const) if (typeof kept[key] === 'boolean') choices[key] = kept[key] as boolean;
    for (const key of ['name', 'suffix'] as const) if (typeof kept[key] === 'string') choices[key] = kept[key] as string;
    return choices;
  } catch {
    return choices;
  }
}

/** Keep the choices of the dialog for the next time; nothing where the window keeps nothing. */
export function keepChoices(choices: ExportChoices): void {
  try {
    localStorage.setItem(CHOICES_KEPT, JSON.stringify({ ...choices, overwrite: false }));
  } catch {
    // The next export begins as at first.
  }
}

/** Whether a name pattern names only its six parts, each in braces, with no brace that begins or ends nothing. */
export function patternValid(pattern: string): boolean {
  let rest = pattern;
  for (const token of NAME_TOKENS) rest = rest.split(`{${token}}`).join('');
  return !rest.includes('{') && !rest.includes('}');
}

/** Whether a suffix can be part of a file name: at most 64 characters, none of `<>:"/\|?*` or a control. */
export function suffixValid(suffix: string): boolean {
  // eslint-disable-next-line no-control-regex
  return [...suffix].length <= LONGEST_SUFFIX && !/[<>:"/\\|?*\u0000-\u001f\u007f]/.test(suffix);
}

/** What is wrong with the choices, as the dialog says it beside the field; null where nothing is. */
export type ChoicesProblem = 'quality' | 'size' | 'name' | null;
export function choicesProblem(choices: ExportChoices): ChoicesProblem {
  if (choices.format === 'jpeg' && !(Number.isInteger(choices.quality) && choices.quality >= 1 && choices.quality <= 100)) return 'quality';
  const side = (value: number) => Number.isInteger(value) && value >= 1 && value <= MOST_SIDE;
  if ((choices.mode === 'long_edge' || choices.mode === 'short_edge') && !side(choices.pixels)) return 'size';
  if (choices.mode === 'fit' && !(side(choices.width) && side(choices.height))) return 'size';
  if (choices.mode === 'percent' && !(Number.isFinite(choices.percent) && choices.percent > 0 && choices.percent <= 1000)) return 'size';
  if (!patternValid(choices.name) || !suffixValid(choices.suffix)) return 'name';
  return null;
}

/** The size of the export that the choices make. */
export function sizeOf(choices: ExportChoices): PhotoExportSize {
  switch (choices.mode) {
    case 'long_edge': case 'short_edge': return { mode: choices.mode, pixels: choices.pixels };
    case 'fit': return { mode: 'fit', width: choices.width, height: choices.height };
    case 'percent': return { mode: 'percent', percent: choices.percent };
    default: return { mode: 'original' };
  }
}

/**
 * What the shell is asked for the photos `photos`: what `photo.export` takes of the choices, the quality of a JPEG only, 16 bits of a
 * PNG or a TIFF only, and `retouched_flag` only where Mark as retouched is ticked.
 */
export function exportAsked(photos: readonly string[], choices: ExportChoices, language: string): PhotoExportAsked {
  return {
    language, photos: [...photos], format: choices.format,
    ...(choices.format === 'jpeg' ? { quality: choices.quality } : {}),
    bits: choices.format === 'jpeg' ? 8 : choices.bits, space: choices.space, size: sizeOf(choices), enlarge: choices.enlarge,
    strip_gps: choices.strip_gps, name: choices.name, suffix: choices.suffix, overwrite: choices.overwrite,
    ...(choices.retouched_flag ? { retouched_flag: true } : {}),
  };
}

/** Why a photo could not be written, as the summary groups them. */
export type FailureReason = 'read' | 'draw' | 'too_large' | 'write' | 'exists' | 'missing' | 'other';
export const FAILURE_REASONS: readonly FailureReason[] = ['read', 'draw', 'too_large', 'write', 'exists', 'missing', 'other'];

/** Why a photo could not be written, from the error that the engine wrote of it. */
export function failureReason(error: { code: number; data?: Record<string, unknown> }): FailureReason {
  const reason = error.data?.reason;
  if (reason === 'draw' || reason === 'too_large' || reason === 'write' || reason === 'exists' || reason === 'missing') return reason;
  if (error.code === -32002) return 'read';
  return 'other';
}

/** The photos that could not be written, by why, in the order of the reasons; each the photos in the order of the export. */
export function failuresByReason(files: readonly PhotoExported[]): { reason: FailureReason; photos: string[] }[] {
  const groups = new Map<FailureReason, string[]>();
  for (const file of files) {
    if (!('error' in file)) continue;
    const reason = failureReason(file.error);
    groups.set(reason, [...(groups.get(reason) ?? []), file.photo]);
  }
  return FAILURE_REASONS.filter(reason => groups.has(reason)).map(reason => ({ reason, photos: groups.get(reason)! }));
}

/** An export of photos of the page, from the moment it was started. */
export interface PhotoExportJob {
  job: string;
  session: number;
  state: RenderProgress['state'] | 'cancelling' | 'stopped';
  /** The photos done (written or not), and of how many. */
  done: number;
  total: number;
  /** The folder, as the system names it, once the engine has said it. */
  folder: string | null;
  failed: number;
  /** The photo being written and how much of it, while it runs. */
  photo: string | null;
  part: number;
  /** What each photo came to, at its end. */
  files: PhotoExported[];
  message: string | null;
}

/** What came of asking for an export of photos. */
export type PhotoExportStart =
  | { kind: 'started' }
  /** No folder was chosen: nothing was asked of the engine. */
  | { kind: 'cancelled' }
  | { kind: 'refused'; reason: string | null; message: string };

/** How many tellings of jobs that the page does not know yet are kept: they may come before the answer that names their job. */
const EARLY_MOST = 16;

/**
 * The export of photos of the page, kept for as long as the page lives (as the export of a timeline is, `Renders`), so that it is
 * found as it is when the Photo page is shown again.
 */
export class PhotoExports {
  private job: PhotoExportJob | null = null;
  private session: number | null = null;
  private asking = false;
  private early = new Map<string, RenderProgress>();
  private readonly listeners = new Set<() => void>();
  private snapshot: { job: PhotoExportJob | null; asking: boolean } = { job: null, asking: false };

  constructor(private readonly bridge: Pick<EngineBridge, 'call' | 'onEvent' | 'exportPhotos' | 'reveal'>) {
    bridge.onEvent(event => this.heard(event));
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  readonly getSnapshot = () => this.snapshot;

  /** Whether an export of the page runs: another is not asked for until it ends. */
  running(): boolean {
    const state = this.job?.state;
    return this.asking || state === 'running' || state === 'cancelling';
  }

  /** Ask for an export: the shell asks for the folder, and the engine starts it. */
  async start(asked: PhotoExportAsked, session: number): Promise<PhotoExportStart> {
    if (this.running() || !this.bridge.exportPhotos) return { kind: 'refused', reason: 'busy', message: '' };
    this.asking = true;
    this.changed();
    try {
      const answer = await this.bridge.exportPhotos(asked);
      if (!answer.ok) {
        const data = answer.error.data as { reason?: unknown } | null;
        return { kind: 'refused', reason: typeof data?.reason === 'string' ? data.reason : null, message: answer.error.message };
      }
      if (answer.result === null) return { kind: 'cancelled' };
      const told = this.early.get(answer.result.job);
      this.early.clear();
      this.job = {
        job: answer.result.job, session, state: 'running', done: 0, total: asked.photos.length, folder: null, failed: 0, photo: null, part: 0,
        files: [], message: null,
      };
      if (told) this.take(told);
      return { kind: 'started' };
    } catch (failure) {
      return { kind: 'refused', reason: null, message: failure instanceof Error ? failure.message : String(failure) };
    } finally {
      this.asking = false;
      this.changed();
    }
  }

  /** Cancel the export: it ends as the engine tells, the files written whole kept. */
  async cancel(): Promise<void> {
    const job = this.job;
    if (!job || job.state !== 'running') return;
    this.job = { ...job, state: 'cancelling', message: null };
    this.changed();
    try {
      await callEngine(this.bridge, 'render.cancel', { job: job.job }, { expectedSession: job.session });
    } catch (error) {
      // It ended meanwhile, or its engine did: what it was told last stands.
      if (this.job?.job === job.job && this.job.state === 'cancelling') this.job = { ...this.job, state: 'running', message: error instanceof Error ? error.message : String(error) };
      this.changed();
    }
  }

  /** Show the folder that the export wrote into. */
  reveal(): Promise<boolean> {
    return this.job ? this.bridge.reveal(this.job.job) : Promise.resolve(false);
  }

  /** Put away what is said of an export that has ended. */
  dismiss(): void {
    if (this.job && !this.running()) {
      this.job = null;
      this.changed();
    }
  }

  private heard(event: EngineEvent): void {
    if (event.kind === 'opened') {
      if (this.session !== event.session) this.early.clear();
      this.session = event.session;
      if (this.job && this.job.session !== event.session) this.stopped();
      return;
    }
    if (event.kind === 'exited') {
      if (this.job?.session === event.session) this.stopped();
      return;
    }
    if (event.kind !== 'notification' || event.method !== 'render.progress') return;
    const told = event.params as RenderProgress | null;
    if (told === null || typeof told !== 'object' || typeof told.job !== 'string' || told.kind !== 'photos') return;
    if (this.job && this.job.session === event.session && this.job.job === told.job) {
      this.take(told);
      this.changed();
    } else if (this.asking && (this.session === null || event.session === this.session)) {
      this.early.set(told.job, told);
      if (this.early.size > EARLY_MOST) this.early.delete(this.early.keys().next().value!);
    }
  }

  /** Take what the engine told of the export. A job that has ended stays as it ended. */
  private take(told: RenderProgress): void {
    const job = this.job;
    if (!job || job.state === 'done' || job.state === 'failed' || job.state === 'cancelled' || job.state === 'stopped') return;
    const number = (value: unknown, kept: number) => (typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : kept);
    const state = told.state === 'running' && job.state === 'cancelling' ? 'cancelling' : told.state;
    const running = state === 'running' || state === 'cancelling';
    this.job = {
      ...job,
      state: ['running', 'done', 'failed', 'cancelled', 'cancelling'].includes(state) ? state : job.state,
      done: number(told.frame, job.done),
      total: number(told.frames, job.total),
      folder: typeof told.path === 'string' ? told.path : job.folder,
      failed: number(told.failed, job.failed),
      photo: running && typeof told.photo === 'string' ? told.photo : null,
      part: running ? Math.min(1, number(told.part, 0)) : 0,
      files: Array.isArray(told.files) ? told.files : job.files,
      message: typeof told.message === 'string' ? told.message : job.message,
    };
  }

  private stopped(): void {
    if (this.job && (this.job.state === 'running' || this.job.state === 'cancelling')) {
      this.job = { ...this.job, state: 'stopped' };
      this.changed();
    }
  }

  private changed(): void {
    this.snapshot = { job: this.job, asking: this.asking };
    for (const listener of [...this.listeners]) listener();
  }
}

const made = new WeakMap<object, PhotoExports>();

/** The exports of photos of the page, for the engine of the studio that the bridge reaches. */
export function photoExportsOf(bridge: Pick<EngineBridge, 'call' | 'onEvent' | 'exportPhotos' | 'reveal'>): PhotoExports {
  let exports = made.get(bridge);
  if (!exports) {
    exports = new PhotoExports(bridge);
    made.set(bridge, exports);
  }
  return exports;
}
