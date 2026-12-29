import type { EngineBridge } from '../../bridge';
import type { Messages } from '../../messages/en';
import { callEngine, EngineError, type PhotoPreset } from '../engine';

/**
 * The presets of the Photo page as the Presets panel shows them (PROTOCOL.md, "Presets of the Photo page"): the studio's, in their
 * groups, named in the page's language from their ids, and the user's own; and the thumbnails of the current photo with each on it.
 */

/** The groups of the studio's presets, in the order that the panel shows them. */
export const PRESET_CATEGORIES = ['portrait', 'landscape', 'film', 'japanese', 'bw', 'vintage'] as const;
export type PresetCategory = (typeof PRESET_CATEGORIES)[number];
/** What the panel shows: every preset, the studio's of a group, or the user's. */
export type PresetFilter = 'all' | PresetCategory | 'user';
export const PRESET_FILTERS: readonly PresetFilter[] = ['all', ...PRESET_CATEGORIES, 'user'];
/** What the id of a preset of the studio begins with. */
export const BUILTIN_PREFIX = 'builtin:';
/** The most characters of the name of a preset. */
export const LONGEST_PRESET_NAME = 100;

type Names = Messages['label']['studio']['photoPage']['presets']['names'];

/** The name of a preset in the page's language: of the studio's, by its id (its English name where the page has none); the user's own. */
export function presetName(preset: Pick<PhotoPreset, 'id' | 'name' | 'builtin'>, names: Names): string {
  if (!preset.builtin) return preset.name;
  const key = preset.id.slice(BUILTIN_PREFIX.length) as keyof Names;
  return Object.hasOwn(names, key) ? names[key] : preset.name;
}

/** The name of a preset as a version keeps it (`AppliedPreset`), in the page's language: of the studio's, by its id. */
export function appliedName(id: string, name: string, names: Names): string {
  return presetName({ id, name, builtin: id.startsWith(BUILTIN_PREFIX) }, names);
}

/** The presets that `filter` shows, in their order: the studio's of a group, the user's, or all of them. */
export function presetsShown(presets: readonly PhotoPreset[], filter: PresetFilter): PhotoPreset[] {
  if (filter === 'all') return [...presets];
  if (filter === 'user') return presets.filter(preset => !preset.builtin);
  return presets.filter(preset => preset.builtin && preset.category === filter);
}

/**
 * A name for a copy of a preset that no preset of the user's has: `name copy`, else `name copy (2)`, `name copy (3)`, …, each cut to
 * the most characters that a name has.
 */
export function copyName(name: string, copy: string, presets: readonly PhotoPreset[]): string {
  const taken = new Set(presets.filter(preset => !preset.builtin).map(preset => preset.name));
  const cut = (text: string, tail: string) => `${[...text].slice(0, LONGEST_PRESET_NAME - [...tail].length).join('').trimEnd()}${tail}`;
  const first = cut(name, ` ${copy}`);
  if (!taken.has(first)) return first;
  for (let n = 2; ; n += 1) {
    const next = cut(name, ` ${copy} (${n})`);
    if (!taken.has(next)) return next;
  }
}

/** Whether a name is one that a preset may have: 1 to 100 characters once trimmed, and none a control. */
export function presetNameValid(name: string): boolean {
  const trimmed = name.trim();
  // eslint-disable-next-line no-control-regex
  return trimmed.length > 0 && [...trimmed].length <= LONGEST_PRESET_NAME && !/[\u0000-\u001f\u007f-\u009f]/.test(trimmed);
}

type Said = Messages['hint']['studio']['photoPage']['presets'];
/** What a refusal of the library says, in the page's words; its own message otherwise. */
export function presetProblem(said: Said, failure: unknown): string {
  if (!(failure instanceof EngineError)) return failure instanceof Error ? failure.message : String(failure);
  const data = (failure.data ?? {}) as { reason?: string; what?: string };
  if (data.reason === 'name_taken') return said.nameTaken;
  if (data.reason === 'out_of_range' && data.what === 'name') return said.nameInvalid;
  if (data.reason === 'out_of_range' && data.what === 'look') return said.nothingToKeep;
  if (data.reason === 'out_of_range' && data.what === 'look_nodes') return said.tooManyNodes;
  if (data.reason === 'out_of_range' && data.what === 'look_incomplete') return said.incompleteGrade;
  if (data.reason === 'builtin') return said.builtin;
  if (data.reason === 'photo_presets') return said.library;
  if (data.reason === 'out_of_range' && data.what === 'preset_changed') return said.changed;
  return failure.message;
}

/** A thumbnail asked for, and what its asking waits for. */
interface Asked { photo: string; key: string; preset: string; resolve: (src: string) => void; reject: (failure: unknown) => void }

/**
 * The thumbnails of a photo with presets on it, as the engine draws them (`photo.preset_thumbnails`, at an amount of 100): what
 * each card of the panel shows. They are asked for together a moment after the last asking (`SETTLE_MS`), so that a slider dragged
 * on the photo asks once it rests; each photo and look asked for at once is one call of up to 64 presets. Each is kept by the look of
 * the photo (`lookKey`) and the preset, for a session, at most `MOST_KEPT`; one asked for again with the same key is not asked again.
 */
export class PresetPreviews {
  static readonly MOST_KEPT = 1024;
  static readonly MOST_ASKED = 64;
  static readonly SETTLE_MS = 150;
  private readonly kept = new Map<string, Promise<string>>();
  private waiting: Asked[] = [];
  private timer: ReturnType<typeof setTimeout> | null = null;
  constructor(private readonly bridge: Pick<EngineBridge, 'call'>, private readonly size: { width: number; height: number }) {}

  /** The thumbnail of photo `photo`, whose look is `key`, with the preset `preset` on it. */
  picture(photo: string, key: string, preset: string): Promise<string> {
    const at = `${key}\u0000${preset}`;
    const kept = this.kept.get(at);
    if (kept) return kept;
    const drawn = new Promise<string>((resolve, reject) => {
      this.waiting.push({ photo, key, preset, resolve, reject });
      this.schedule();
    });
    this.kept.set(at, drawn);
    // One that could not be drawn is asked for again the next time.
    void drawn.catch(() => { if (this.kept.get(at) === drawn) this.kept.delete(at); });
    if (this.kept.size > PresetPreviews.MOST_KEPT) this.kept.delete(this.kept.keys().next().value!);
    return drawn;
  }

  /** Forget every thumbnail, as the presets of the library change. */
  clear(): void {
    this.kept.clear();
  }

  private schedule(): void {
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      this.timer = null;
      const all = this.waiting;
      this.waiting = [];
      const groups = new Map<string, Asked[]>();
      for (const each of all) {
        const group = `${each.photo}\u0000${each.key}`;
        groups.set(group, [...(groups.get(group) ?? []), each]);
      }
      for (const group of groups.values()) {
        for (let at = 0; at < group.length; at += PresetPreviews.MOST_ASKED) this.ask(group.slice(at, at + PresetPreviews.MOST_ASKED));
      }
    }, PresetPreviews.SETTLE_MS);
  }

  private ask(batch: readonly Asked[]): void {
    const presets = [...new Set(batch.map(each => each.preset))];
    callEngine(this.bridge, 'photo.preset_thumbnails', {
      photo: batch[0].photo, presets, width: this.size.width, height: this.size.height,
    }).then((answer) => {
      const drawn = new Map((Array.isArray(answer?.thumbnails) ? answer.thumbnails : []).map(each => [each.preset, each]));
      for (const each of batch) {
        const thumbnail = drawn.get(each.preset);
        if (thumbnail !== undefined && 'png' in thumbnail) each.resolve(`data:image/png;base64,${thumbnail.png}`);
        else each.reject(new Error(thumbnail !== undefined && 'error' in thumbnail ? thumbnail.error.message : `no thumbnail of ${each.preset}`));
      }
    }, (failure: unknown) => { for (const each of batch) each.reject(failure); });
  }
}
