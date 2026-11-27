/**
 * What the Effects tab of the Photo page works out (spec of 2026-11-27 §14.1; PROTOCOL.md, "Effects of photos"), apart from how it
 * is drawn: its groups and sliders as Lightroom's Detail and Effects panels show them (Sharpening's Amount 0…150, Radius 0.5…3, the
 * others 0…100, or −100…100 where they go either way, over the engine's 0…1.5, 0.5…3, 0…1 and −1…1), the values that a group starts
 * from when it is first set (Lightroom's), the effects of a version with one slider moved or the style of its vignette chosen, and
 * the sliders' values as their fields write them and their keys step them.
 */
import type { PhotoEffects, PhotoGrain, PhotoLook, PhotoNoise, PhotoSharpen, PhotoVignette, VignetteStyle } from '../../engine';

/** The groups of the tab, in Lightroom's order: those of its Detail panel, then those of its Effects panel. */
export type EffectGroup = 'sharpen' | 'noise' | 'vignette' | 'grain';
/** A slider of the tab, by its group and its field of the engine's effects. */
export type EffectSetting =
  | `sharpen.${keyof PhotoSharpen}`
  | `noise.${keyof PhotoNoise}`
  | `vignette.${Exclude<keyof PhotoVignette, 'style'>}`
  | `grain.${keyof PhotoGrain}`;

/** Where each group starts when the tab first sets it: Lightroom's (`model/src/photo_effects.rs`, `SHARPEN_DEFAULT` and the rest). */
export const SHARPEN_DEFAULT: Readonly<PhotoSharpen> = { amount: 0.4, radius: 1, detail: 0.25, masking: 0 };
export const NOISE_DEFAULT: Readonly<PhotoNoise> = {
  luminance: 0, luminance_detail: 0.5, luminance_contrast: 0, color: 0.25, color_detail: 0.5, color_smoothness: 0.5,
};
export const VIGNETTE_DEFAULT: Readonly<PhotoVignette> = {
  style: 'highlight_priority', amount: 0, midpoint: 0.5, roundness: 0, feather: 0.5, highlights: 0,
};
export const GRAIN_DEFAULT: Readonly<PhotoGrain> = { amount: 0, size: 0.25, roughness: 0.5 };

/** The fields of the vignette that a slider sets: all but its style. */
type VignetteField = Exclude<keyof PhotoVignette, 'style'>;

/**
 * How a slider is shown: its bounds in what it shows (the engine's value times `factor`), how many decimals its field writes, what
 * an arrow key adds (a tenth of it with Shift), and how finely a value is kept (`places` to the unit).
 */
export interface EffectSlider { low: number; high: number; factor: number; digits: number; step: number; places: number }

const share: EffectSlider = { low: 0, high: 100, factor: 100, digits: 0, step: 1, places: 10 };
const either: EffectSlider = { low: -100, high: 100, factor: 100, digits: 0, step: 1, places: 10 };

/** Every slider of the tab with how it is shown. */
export const EFFECT_SLIDERS: Readonly<Record<EffectSetting, EffectSlider>> = {
  'sharpen.amount': { ...share, high: 150 },
  'sharpen.radius': { low: 0.5, high: 3, factor: 1, digits: 1, step: 0.1, places: 10 },
  'sharpen.detail': share,
  'sharpen.masking': share,
  'noise.luminance': share,
  'noise.luminance_detail': share,
  'noise.luminance_contrast': share,
  'noise.color': share,
  'noise.color_detail': share,
  'noise.color_smoothness': share,
  'vignette.amount': either,
  'vignette.midpoint': share,
  'vignette.roundness': either,
  'vignette.feather': share,
  'vignette.highlights': share,
  'grain.amount': share,
  'grain.size': share,
  'grain.roughness': share,
};

/** The groups of the tab with their sliders, in Lightroom's order. */
export const EFFECT_GROUPS: readonly { id: EffectGroup; sliders: readonly EffectSetting[] }[] = [
  { id: 'sharpen', sliders: ['sharpen.amount', 'sharpen.radius', 'sharpen.detail', 'sharpen.masking'] },
  {
    id: 'noise',
    sliders: ['noise.luminance', 'noise.luminance_detail', 'noise.luminance_contrast', 'noise.color', 'noise.color_detail', 'noise.color_smoothness'],
  },
  { id: 'vignette', sliders: ['vignette.amount', 'vignette.midpoint', 'vignette.roundness', 'vignette.feather', 'vignette.highlights'] },
  { id: 'grain', sliders: ['grain.amount', 'grain.size', 'grain.roughness'] },
];

/** The styles of the vignette after the crop, in Lightroom's order. */
export const VIGNETTE_STYLES: readonly VignetteStyle[] = ['highlight_priority', 'color_priority', 'paint_overlay'];

/** The group of slider `setting`. */
export function groupOf(setting: EffectSetting): EffectGroup {
  return setting.slice(0, setting.indexOf('.')) as EffectGroup;
}

/** The field of its group that slider `setting` sets. */
function fieldOf(setting: EffectSetting): string {
  return setting.slice(setting.indexOf('.') + 1);
}

/** The effects of a version as the tab starts from them: its own, or none. */
export function effectsOf(look: PhotoLook | undefined): PhotoEffects {
  return look?.effects ?? {};
}

/** Whether `effects` set group `group`: a group that they do not set shows the values that it starts from, and does nothing. */
export function groupIsSet(effects: PhotoEffects, group: EffectGroup): boolean {
  return effects[group] !== undefined;
}

/** The engine's value of slider `setting` of `effects`: of its group, or where its group starts where they do not set it. */
export function valueOf(effects: PhotoEffects, setting: EffectSetting): number {
  const field = fieldOf(setting);
  switch (groupOf(setting)) {
    case 'sharpen': return (effects.sharpen ?? SHARPEN_DEFAULT)[field as keyof PhotoSharpen];
    case 'noise': return (effects.noise ?? NOISE_DEFAULT)[field as keyof PhotoNoise];
    case 'vignette': return (effects.vignette ?? VIGNETTE_DEFAULT)[field as VignetteField];
    case 'grain': return (effects.grain ?? GRAIN_DEFAULT)[field as keyof PhotoGrain];
  }
}

/** A value of slider `setting` kept to its bounds and to its places; never −0, which is not 0 to the engine's bits. */
export function keptShown(setting: EffectSetting, value: number): number {
  const { low, high, places } = EFFECT_SLIDERS[setting];
  const kept = Math.round(Math.min(high, Math.max(low, value)) * places) / places;
  return kept === 0 ? 0 : kept;
}

/** What slider `setting` shows of `effects`. */
export function shownOf(effects: PhotoEffects, setting: EffectSetting): number {
  return keptShown(setting, valueOf(effects, setting) * EFFECT_SLIDERS[setting].factor);
}

/** Where slider `setting` starts, as it shows it: what a double click puts it back to. */
export function neutralOf(setting: EffectSetting): number {
  return shownOf({}, setting);
}

/**
 * `effects` with slider `setting` at `shown`, whole: its group set from where it starts where the effects do not set it, the other
 * groups as they are. What `set_photo_effects` is sent.
 */
export function withShown(effects: PhotoEffects, setting: EffectSetting, shown: number): PhotoEffects {
  const value = keptShown(setting, shown) / EFFECT_SLIDERS[setting].factor;
  const field = fieldOf(setting);
  switch (groupOf(setting)) {
    case 'sharpen': {
      const sharpen: PhotoSharpen = { ...(effects.sharpen ?? SHARPEN_DEFAULT) };
      sharpen[field as keyof PhotoSharpen] = value;
      return { ...effects, sharpen };
    }
    case 'noise': {
      const noise: PhotoNoise = { ...(effects.noise ?? NOISE_DEFAULT) };
      noise[field as keyof PhotoNoise] = value;
      return { ...effects, noise };
    }
    case 'vignette': {
      const vignette: PhotoVignette = { ...(effects.vignette ?? VIGNETTE_DEFAULT) };
      vignette[field as VignetteField] = value;
      return { ...effects, vignette };
    }
    case 'grain': {
      const grain: PhotoGrain = { ...(effects.grain ?? GRAIN_DEFAULT) };
      grain[field as keyof PhotoGrain] = value;
      return { ...effects, grain };
    }
  }
}

/** The style of the vignette of `effects`: its own, or the one that it starts from. */
export function styleOf(effects: PhotoEffects): VignetteStyle {
  return (effects.vignette ?? VIGNETTE_DEFAULT).style;
}

/** `effects` with the style of the vignette `style`, whole: the vignette set from where it starts where they do not set it. */
export function withStyle(effects: PhotoEffects, style: VignetteStyle): PhotoEffects {
  return { ...effects, vignette: { ...(effects.vignette ?? VIGNETTE_DEFAULT), style } };
}

/** A value of slider `setting` as its field writes it: signed where it goes below 0, to its decimals, or to one more where it has it. */
export function shownText(setting: EffectSetting, value: number): string {
  const { low, digits } = EFFECT_SLIDERS[setting];
  const scaled = value * 10 ** digits;
  const text = Math.abs(scaled - Math.round(scaled)) < 1e-9 ? value.toFixed(digits) : value.toFixed(digits + 1);
  if (/^-0(\.0+)?$/.test(text)) return text.slice(1);
  return low < 0 && value > 0 ? `+${text}` : text;
}

/** What an arrow or a page key does to slider `setting`: the value it goes to, or null where it does nothing. */
export function keyedShown(setting: EffectSetting, value: number, key: string, shift: boolean): number | null {
  const { low, high, step } = EFFECT_SLIDERS[setting];
  const by = step * (shift ? 0.1 : 1);
  switch (key) {
    case 'ArrowRight': case 'ArrowUp': return keptShown(setting, value + by);
    case 'ArrowLeft': case 'ArrowDown': return keptShown(setting, value - by);
    case 'PageUp': return keptShown(setting, value + by * 10);
    case 'PageDown': return keptShown(setting, value - by * 10);
    case 'Home': return low;
    case 'End': return high;
    default: return null;
  }
}

/** A text read from the field of slider `setting`, or null where it is no number. */
export function readShown(setting: EffectSetting, text: string): number | null {
  const trimmed = text.trim().replace(',', '.').replace(/^\+/, '');
  const read = Number(trimmed);
  return trimmed === '' || !Number.isFinite(read) ? null : keptShown(setting, read);
}

/** The name of slider `setting` in the `data-test` of the page: its group and its field apart by a dash. */
export function testName(setting: EffectSetting): string {
  return setting.replace('.', '-');
}
