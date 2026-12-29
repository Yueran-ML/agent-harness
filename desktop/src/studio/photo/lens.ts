/**
 * What the Lens section of the Photo tab works out (photo plan P10), apart from how it is drawn: the sliders of the lens
 * corrections and the Transform with their bounds as the section shows them (Lightroom's −100…100 and 0…200 over the engine's
 * −1…1 and 0…2), a lens with one of them moved, the profiles to choose from, and what the section says of the profile in use.
 */
import {
  LENS_SCALE, MOST_LENS_AMOUNT, MOST_LENS_MANUAL, MOST_LENS_ROTATE, newPhotoLens, type PhotoLens, type PhotoLensFact,
  type PhotoLensInfo, type PhotoLensProfile, type PhotoLook, type PhotoTransform, type PhotoUpright,
} from '../engine';

/** A slider of the Lens section: an amount of the profile, a correction of one's own, or a part of the Transform. */
export type LensSetting = ProfileSetting | TransformSetting;
/** The sliders that are fields of the lens itself, and those of its Transform. */
export type ProfileSetting = 'distortion' | 'tca' | 'vignetting' | 'manual_distortion' | 'manual_vignetting';
export type TransformSetting = Exclude<keyof PhotoTransform, 'upright'>;

/**
 * How a slider is shown: its bounds and where it starts, in what it shows (the engine's value times `factor`), how many decimals
 * its field writes, what an arrow key adds (a tenth of it with Shift), and how finely a value is kept (`places` to the unit).
 */
export interface LensSlider { low: number; high: number; neutral: number; factor: number; digits: number; step: number; places: number }

const amount: LensSlider = { low: 0, high: MOST_LENS_AMOUNT * 100, neutral: 100, factor: 100, digits: 0, step: 1, places: 10 };
const manual: LensSlider = { low: -MOST_LENS_MANUAL * 100, high: MOST_LENS_MANUAL * 100, neutral: 0, factor: 100, digits: 0, step: 1, places: 10 };

/** Every slider of the section with how it is shown. */
export const LENS_SLIDERS: Readonly<Record<LensSetting, LensSlider>> = {
  distortion: amount, tca: amount, vignetting: amount,
  manual_distortion: manual, manual_vignetting: manual,
  vertical: manual, horizontal: manual, aspect: manual,
  rotate: { low: -MOST_LENS_ROTATE, high: MOST_LENS_ROTATE, neutral: 0, factor: 1, digits: 1, step: 0.1, places: 100 },
  scale: { low: LENS_SCALE[0] * 100, high: LENS_SCALE[1] * 100, neutral: 100, factor: 100, digits: 0, step: 1, places: 10 },
};

/** The groups of sliders of the section, in Lightroom's order: the amounts of the profile, one's own, and the Transform. */
export type LensGroup = 'profile' | 'manual' | 'transform';
export const LENS_GROUPS: readonly { id: LensGroup; sliders: readonly LensSetting[] }[] = [
  { id: 'profile', sliders: ['distortion', 'tca', 'vignetting'] },
  { id: 'manual', sliders: ['manual_distortion', 'manual_vignetting'] },
  { id: 'transform', sliders: ['vertical', 'horizontal', 'rotate', 'aspect', 'scale'] },
];

const TRANSFORM: readonly LensSetting[] = ['vertical', 'horizontal', 'rotate', 'aspect', 'scale'];
/** Whether slider `name` is of the Transform. */
export function ofTransform(name: LensSetting): name is TransformSetting {
  return TRANSFORM.includes(name);
}

/** The lens of a version as the section starts from it: its own, or the one that a first change makes. */
export function lensOf(look: PhotoLook | undefined): PhotoLens {
  return look?.lens ?? { ...newPhotoLens(), profile: { kind: 'none' } };
}

/** A value kept to the bounds of slider `name` and to its places; never −0, which is not 0 to the engine's bits. */
export function keptShown(name: LensSetting, value: number): number {
  const { low, high, places } = LENS_SLIDERS[name];
  const kept = Math.round(Math.min(high, Math.max(low, value)) * places) / places;
  return kept === 0 ? 0 : kept;
}

/** What slider `name` shows of `lens`. */
export function shownOf(lens: PhotoLens, name: LensSetting): number {
  const value = ofTransform(name) ? lens.transform[name] : lens[name];
  return keptShown(name, value * LENS_SLIDERS[name].factor);
}

/** `lens` with slider `name` at `shown`, whole: what `set_photo_lens` is sent. */
export function withShown(lens: PhotoLens, name: LensSetting, shown: number): PhotoLens {
  const value = keptShown(name, shown) / LENS_SLIDERS[name].factor;
  const next: PhotoLens = { ...lens, transform: { ...lens.transform } };
  if (ofTransform(name)) next.transform[name] = value;
  else next[name] = value;
  return next;
}

/** A value of slider `name` as its field writes it: signed where it goes below 0, to its decimals, or to one more where it has it. */
export function shownText(name: LensSetting, value: number): string {
  const { low, digits } = LENS_SLIDERS[name];
  const scaled = value * 10 ** digits;
  const text = Math.abs(scaled - Math.round(scaled)) < 1e-9 ? value.toFixed(digits) : value.toFixed(digits + 1);
  if (/^-0(\.0+)?$/.test(text)) return text.slice(1);
  return low < 0 && value > 0 ? `+${text}` : text;
}

/** What an arrow or a page key does to slider `name`: the value it goes to, or null where it does nothing. */
export function keyedShown(name: LensSetting, value: number, key: string, shift: boolean): number | null {
  const { low, high, step } = LENS_SLIDERS[name];
  const by = step * (shift ? 0.1 : 1);
  switch (key) {
    case 'ArrowRight': case 'ArrowUp': return keptShown(name, value + by);
    case 'ArrowLeft': case 'ArrowDown': return keptShown(name, value - by);
    case 'PageUp': return keptShown(name, value + by * 10);
    case 'PageDown': return keptShown(name, value - by * 10);
    case 'Home': return low;
    case 'End': return high;
    default: return null;
  }
}

/** A text read from the field of slider `name`, or null where it is no number. */
export function readShown(name: LensSetting, text: string): number | null {
  const trimmed = text.trim().replace(',', '.').replace(/^\+/, '');
  const read = Number(trimmed);
  return trimmed === '' || !Number.isFinite(read) ? null : keptShown(name, read);
}

/** The value of the choice of profile: `auto`, `none`, or `named:` with the maker and the model apart by a unit separator. */
export function profileKey(profile: PhotoLensProfile): string {
  return profile.kind === 'named' ? `named:${profile.maker}\u001f${profile.model}` : profile.kind;
}

/** The profile that a value of the choice names. */
export function profileOfKey(key: string): PhotoLensProfile {
  if (key === 'auto' || key === 'none') return { kind: key };
  const [maker, ...model] = key.slice('named:'.length).split('\u001f');
  return { kind: 'named', maker, model: model.join('\u001f') };
}

/** How a lens of the database is named: its model, which names its maker as Lensfun writes most, or its maker and its model. */
export function profileName(maker: string, model: string): string {
  return maker === '' || model.toLowerCase().startsWith(maker.toLowerCase()) ? model : `${maker} ${model}`;
}

/** The lenses that the choice of profile lists: the database's, and the one named where the database does not list it. */
export function profileChoices(info: PhotoLensInfo | null, profile: PhotoLensProfile): { maker: string; model: string }[] {
  const listed = (info?.profiles ?? []).map(({ maker, model }) => ({ maker, model }));
  if (profile.kind === 'named' && !listed.some(each => each.maker === profile.maker && each.model === profile.model)) {
    return [{ maker: profile.maker, model: profile.model }, ...listed];
  }
  return listed;
}

/** What the section says of the profile in use. */
export type LensStatus =
  | { kind: 'found'; maker: string; model: string }
  | { kind: 'embedded' } | { kind: 'no-database' } | { kind: 'not-found' } | { kind: 'failed' } | { kind: 'none' };

/**
 * What is said of the profile of a lens, by what `photo.lens` told (`null` while it is not known, `'failed'` where it could not be
 * asked): of Automatic, the profile found, else the corrections of a DNG, else that no database is installed, else that none was
 * found; of a lens named, that no database is installed where none is; nothing of None.
 */
export function lensStatus(info: PhotoLensInfo | null | 'failed', profile: PhotoLensProfile): LensStatus {
  if (info === 'failed') return { kind: 'failed' };
  if (info === null || profile.kind === 'none') return { kind: 'none' };
  if (profile.kind === 'named') return !info.database ? { kind: 'no-database' } : info.selected_available === false ? { kind: 'not-found' } : { kind: 'none' };
  if (info.found !== null) return { kind: 'found', maker: info.found.maker, model: info.found.model };
  if (info.embedded !== null && (info.embedded.distortion || info.embedded.tca || info.embedded.vignetting)) return { kind: 'embedded' };
  return info.database ? { kind: 'not-found' } : { kind: 'no-database' };
}

/** Whether an answer of `photo.lens` is one: a client of another engine, or a replay, may answer otherwise. */
export function isLensInfo(answer: unknown): answer is PhotoLensInfo {
  if (answer === null || typeof answer !== 'object') return false;
  const told = answer as Partial<PhotoLensInfo>;
  return typeof told.database === 'boolean' && Array.isArray(told.missing) && Array.isArray(told.profiles)
    && told.found !== undefined && told.embedded !== undefined;
}

/** What the file says that finds the profile, in the order the section lists it. */
export const LENS_FACTS: readonly PhotoLensFact[] = ['camera', 'lens', 'focal_length', 'aperture', 'distance'];

/** A fact of the file as the section writes it, or null where the file does not say it. */
export function factText(info: PhotoLensInfo, fact: PhotoLensFact): string | null {
  if (info.missing.includes(fact)) return null;
  const decimals = (value: number, places: number) => String(Number(value.toFixed(places)));
  switch (fact) {
    case 'camera': return info.camera === null ? null : profileName(info.camera.maker, info.camera.model);
    case 'lens': return info.lens;
    case 'focal_length': return info.focal_length === null ? null : `${decimals(info.focal_length, 1)} mm`;
    case 'aperture': return info.aperture === null ? null : `f/${decimals(info.aperture, 1)}`;
    case 'distance': return info.distance === null ? null : `${decimals(info.distance, 2)} m`;
  }
}

// Constrain Crop and Upright (spec of 2026-11-27 §14.4; PROTOCOL.md, "Lens corrections"), and what a change of the lens moves.

/** The modes of Upright that the section offers, in Lightroom's order; Off is beside them. */
export const UPRIGHT_MODES: readonly PhotoUpright[] = ['auto', 'level', 'vertical', 'full'];

/** The Transform at rest: what Upright's Off sets, with no mode. */
export function restingTransform(): PhotoTransform {
  return { vertical: 0, horizontal: 0, rotate: 0, scale: 1, aspect: 0 };
}

/** Whether a Transform leaves the picture as it is: its five values, whichever mode of Upright set them, as the engine tells it. */
export function transformAtRest(transform: PhotoTransform): boolean {
  return transform.vertical === 0 && transform.horizontal === 0 && transform.rotate === 0 && transform.scale === 1 && transform.aspect === 0;
}

/** `lens` with its Transform at rest and no mode of Upright (Upright's Off); null where it is so already. */
export function withoutUpright(lens: PhotoLens): PhotoLens | null {
  return transformAtRest(lens.transform) && lens.transform.upright === undefined ? null : { ...lens, transform: restingTransform() };
}

/** `lens` constraining its crop or not, written as the engine writes it: no `constrain` where it does not. */
export function withConstrain(lens: PhotoLens, on: boolean): PhotoLens {
  const { constrain: _was, ...rest } = lens;
  return on ? { ...rest, constrain: true } : rest;
}

/**
 * Whether the current version of a photo holds a bitmap that lies on its picture (spec §2, §14.4.3): a pixel layer, a liquify
 * layer, a mask of any layer, or a selection. These stay where they are while a change of the lens corrections moves the picture
 * under them.
 */
export function holdsBitmaps(look: PhotoLook | undefined): boolean {
  if (look === undefined) return false;
  if (look.selection !== undefined) return true;
  return (look.layers ?? []).some(layer => layer.mask !== undefined || layer.content.kind === 'pixel' || layer.content.kind === 'liquify');
}

/**
 * Whether a turn or a flip of the frame of the current version of a photo moves its picture under its bitmaps: where it holds one,
 * and its Transform, which is made in the orientation shown, is not at rest.
 */
export function turnsMoveBitmaps(look: PhotoLook | undefined): boolean {
  return holdsBitmaps(look) && look?.lens !== undefined && !transformAtRest(look.lens.transform);
}
