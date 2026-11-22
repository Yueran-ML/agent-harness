/**
 * What the Camera Raw palette and the Camera Raw panel of the Project Settings make of what a plugin
 * says (PROTOCOL.md, "Camera raw" and "The protocol of plugins"): the controls, made of the settings
 * that the plugin describes, since the engine and the desktop know no setting by its name; where the
 * value of each comes from; and the operations that set it at a place or take it away from one.
 *
 * A clip's settings in force are, setting by setting, the first of its own (`raw` of the clip), its
 * media's (`raw` of media) and the project's for its source (`raw` of the project) that says one; a
 * setting that none says is developed as the file says (its sidecar, else the camera). Each place is
 * set whole by one operation (`set_clip_raw`, `set_media_raw`, `set_raw_default`).
 */
import type { CameraRaw, Clip, Media, Op, PluginSetting, PluginSettingValue, RawGot, RawLevel } from '../engine';

/** Where a value comes from: one of the three places of the project, or the file where none of them says one. */
export type RawFrom = RawLevel | 'file';

/** A control of the palette, made of a setting that the plugin describes. */
export type RawControl =
  | { kind: 'slider'; spec: PluginSetting; min: number; max: number; step: number }
  | { kind: 'check'; spec: PluginSetting }
  | { kind: 'menu'; spec: PluginSetting; options: { value: string; label: string }[] };

/**
 * The controls of the settings `specs`, in their order: a number or an integer is a slider over its
 * range, at its step (an integer's 1, a number's a hundredth of its range where the plugin gives
 * none); a toggle is a check box; a choice is a menu of its options. A setting of another format than
 * `format` (where it names its formats), one of a type that this desktop does not know (of a later
 * protocol), a number without a range and a choice without options make no control.
 */
export function rawControls(specs: readonly PluginSetting[], format: string | null): RawControl[] {
  const controls: RawControl[] = [];
  for (const spec of specs) {
    if (format !== null && spec.formats !== undefined && !spec.formats.includes(format)) continue;
    if (spec.type === 'number' || spec.type === 'integer') {
      const { min, max } = spec;
      if (min === undefined || max === undefined || !(max > min)) continue;
      const given = spec.step !== undefined && spec.step > 0 ? spec.step : undefined;
      const step = given ?? (spec.type === 'integer' ? 1 : (max - min) / 100);
      controls.push({ kind: 'slider', spec, min, max, step });
    } else if (spec.type === 'toggle') {
      controls.push({ kind: 'check', spec });
    } else if (spec.type === 'choice' && spec.options !== undefined && spec.options.length > 0) {
      controls.push({ kind: 'menu', spec, options: spec.options.map(option => ({ value: option.value, label: option.label ?? option.value })) });
    }
  }
  return controls;
}

/** The controls grouped as the plugin groups them, each group in the order that its first setting comes in; '' for those of no group. */
export function rawGroups(controls: readonly RawControl[]): { group: string; controls: RawControl[] }[] {
  const groups: { group: string; controls: RawControl[] }[] = [];
  for (const control of controls) {
    const group = control.spec.group ?? '';
    const found = groups.find(each => each.group === group);
    if (found) found.controls.push(control);
    else groups.push({ group, controls: [control] });
  }
  return groups;
}

/** What the three places of a project set of the developing of a clip: none of a place that sets nothing. */
export interface RawPlaces { clip: CameraRaw | null; media: CameraRaw | null; project: CameraRaw | null }

/** The places of the clip `clip` of `media`, with what the project sets for its source (`project`). */
export function placesOf(clip: Clip | null, media: Media | undefined, project: CameraRaw | null | undefined): RawPlaces {
  return { clip: clip?.raw ?? null, media: media?.raw ?? null, project: project ?? null };
}

const LEVELS: readonly RawLevel[] = ['clip', 'media', 'project'];

/** The settings in force of the places, setting by setting the first that says one. */
export function forceOf(places: RawPlaces): CameraRaw {
  return { ...(places.project ?? {}), ...(places.media ?? {}), ...(places.clip ?? {}) };
}

/** Where the value in force of the setting `id` comes from: the first place that says one, else the file. */
export function fromOf(places: RawPlaces, id: string): RawFrom {
  return LEVELS.find(level => places[level] != null && Object.hasOwn(places[level]!, id)) ?? 'file';
}

/** The place below `from`, which a reset there shows: the media below the clip, the project below the media, the file below the project. */
export function below(places: RawPlaces, from: RawLevel, id: string): RawFrom {
  const rest = LEVELS.slice(LEVELS.indexOf(from) + 1);
  return rest.find(level => places[level] != null && Object.hasOwn(places[level]!, id)) ?? 'file';
}

/** What the plugin says of the file, where the plugin can be used. */
export type RawSaid = NonNullable<RawGot['said']>;

/**
 * The value of the setting `spec` as the clip is developed: where a place sets it, that; else the
 * file's (its sidecar's, then the camera's); else the default that the plugin gives it.
 */
export function valueOf(places: RawPlaces, said: RawSaid | null, spec: PluginSetting): PluginSettingValue | undefined {
  const from = fromOf(places, spec.id);
  if (from !== 'file') return places[from]![spec.id];
  return said?.sidecar?.[spec.id] ?? said?.camera?.[spec.id] ?? spec.default;
}

/** The value of `spec` as a number, for a slider: what is kept, clamped to the range, or its middle where there is none of its kind. */
export function numberOf(value: PluginSettingValue | undefined, min: number, max: number): number {
  const number = typeof value === 'number' ? value : typeof value === 'string' ? Number(value) : Number.NaN;
  if (!Number.isFinite(number)) return (min + max) / 2;
  return Math.min(max, Math.max(min, number));
}

/**
 * Whether the setting `spec` can be set now: a setting that names others in `when` can be set only
 * while each of those is, in force, one of the values given for it (the custom gamma of Blackmagic
 * RAW, only with the gammas that take one).
 */
export function settableNow(spec: PluginSetting, places: RawPlaces, said: RawSaid | null): boolean {
  if (spec.when === undefined) return true;
  const specs = said?.specs ?? [];
  return Object.entries(spec.when).every(([id, values]) => {
    const other = specs.find(each => each.id === id) ?? { id, type: 'choice' };
    const value = valueOf(places, said, other);
    return value !== undefined && values.includes(value);
  });
}

/** The settings `raw` with `id` set to `value`, or taken away where `value` is undefined: null where nothing is left. */
export function withValue(raw: CameraRaw | null | undefined, id: string, value: PluginSettingValue | undefined): CameraRaw | null {
  const next: CameraRaw = Object.fromEntries(Object.entries(raw ?? {}).filter(([key]) => key !== id));
  if (value !== undefined) next[id] = value;
  return Object.keys(next).length === 0 ? null : next;
}

/** What the palette sets: the clip of a timeline, its media, and the source that reads that media. */
export interface RawSubject { timeline: string; clip: string; media: string; source: string }

/** The operation that sets the place `level` of `subject` to `raw`, whole. */
export function placeOp(subject: RawSubject, level: RawLevel, raw: CameraRaw | null): Op {
  if (level === 'clip') return { op: 'set_clip_raw', timeline: subject.timeline, clip: subject.clip, raw };
  if (level === 'media') return { op: 'set_media_raw', id: subject.media, raw };
  return { op: 'set_raw_default', source: subject.source, raw };
}

/** The operation that sets the setting `id` to `value` at the place `level`, keeping what else the place sets. */
export function setOp(subject: RawSubject, places: RawPlaces, level: RawLevel, id: string, value: PluginSettingValue): Op {
  return placeOp(subject, level, withValue(places[level], id, value));
}

/** The operation that takes the setting `id` away from the place `from`, so that the place below it shows; none where it comes from the file. */
export function resetOp(subject: RawSubject, places: RawPlaces, from: RawFrom, id: string): Op | null {
  return from === 'file' ? null : placeOp(subject, from, withValue(places[from], id, undefined));
}

/**
 * Use Settings (Reference Manual 20, p. 3054): the settings in force of the current clip, given
 * whole as their own to each other clip chosen, of a timeline, whose media the same source reads.
 */
export function settingsForClips(timeline: string, force: CameraRaw, others: readonly Clip[]): Op[] {
  const raw = Object.keys(force).length === 0 ? null : { ...force };
  return others.map((clip): Op => ({ op: 'set_clip_raw', timeline, clip: clip.id, raw }));
}

/** The media of a clip that is cut from media, or null. */
export function mediaOfClip(clip: Clip | null): string | null {
  return clip !== null && clip.source.kind === 'media' ? clip.source.media : null;
}
