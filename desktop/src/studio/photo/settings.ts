/**
 * Copy, Paste and Sync Settings of the Photo page, and Reset Settings (PROTOCOL.md, "Copying the settings of photos"), as
 * Lightroom's Copy Settings dialog and Resolve's Paste Attributes choose them: the parts of the settings of a photo that are
 * copied, what is copied of each, and the settings that a photo nobody touched has. The edit `paste_photo_settings` pastes them.
 */
import {
  frameCanvas, PHOTO_BASIC, photoBasicOf, presetIsLive, withoutPhotoNode, emptyGrade, wholeFrame,
  type AppliedPreset, type BeautyCopy, type Photo, type PhotoBasic, type PhotoBasicSetting, type PhotoLook, type PastedSettings,
  type ReshapeCopy,
} from '../engine';

/**
 * The parts of the settings of a photo besides its sliders, in the order that the dialog shows them: its lens corrections, its
 * effects, its beauty and its reshaping (its deformation) after how its camera raw is developed (spec of 2026-11-27 §3.8, §14.2).
 */
export const SETTING_PARTS = [
  'frame', 'grade', 'preset', 'raw', 'lens', 'effects', 'beauty', 'reshape', 'rating', 'flag', 'label', 'keywords', 'title', 'caption',
] as const;
export type SettingPart = (typeof SETTING_PARTS)[number];
/** What is written of a photo, of the parts: the metadata of the dialog. */
export const WRITTEN_PARTS: readonly SettingPart[] = ['rating', 'flag', 'label', 'keywords', 'title', 'caption'];
/** The parts chosen: the sliders of the Photo tab, each by its name, and each other part. */
export type SettingsParts = { sliders: PhotoBasicSetting[] } & Record<SettingPart, boolean>;

/** The sliders of the Photo tab in their groups, as Lightroom's Basic panel has them: White Balance, Tone and Presence. */
export const SLIDER_GROUPS: readonly { id: 'balance' | 'tone' | 'presence'; sliders: readonly PhotoBasicSetting[] }[] = [
  { id: 'balance', sliders: ['temperature', 'tint'] },
  { id: 'tone', sliders: ['exposure', 'contrast', 'highlights', 'shadows', 'whites', 'blacks'] },
  { id: 'presence', sliders: ['texture', 'clarity', 'dehaze', 'vibrance', 'saturation'] },
];
export const ALL_SLIDERS: readonly PhotoBasicSetting[] = PHOTO_BASIC.map(slider => slider.name);

/**
 * What the dialogs choose at first, as Lightroom's Copy Settings does: the settings of the look (every slider, the nodes, the last
 * preset, the developing of its camera raw, its lens corrections and its effects), not the crop or what is written of the photo; nor
 * its beauty and its reshaping, which come only where they are ticked (the deformation of a body above all).
 */
export function defaultParts(): SettingsParts {
  return {
    sliders: [...ALL_SLIDERS], frame: false, grade: true, preset: true, raw: true, lens: true, effects: true, beauty: false, reshape: false,
    rating: false, flag: false, label: false, keywords: false, title: false, caption: false,
  };
}

/** Every part, or none (Check All and Check None). */
export function everyPart(on: boolean): SettingsParts {
  return { sliders: on ? [...ALL_SLIDERS] : [], ...Object.fromEntries(SETTING_PARTS.map(part => [part, on])) as Record<SettingPart, boolean> };
}

/** Whether any part is chosen. */
export function anyPart(parts: SettingsParts): boolean {
  return parts.sliders.length > 0 || SETTING_PARTS.some(part => parts[part]);
}

/** The current version of a photo, where it has one. */
function lookOf(photo: Photo): PhotoLook | undefined {
  return photo.versions[photo.version];
}

/**
 * Whether the last preset of the current version of a photo can be copied with the parts chosen: it is as it left it, and the
 * nodes after the node of the Photo tab (where it put some) and the sliders that it sets are chosen too, so that it is as it left
 * it where it is pasted, and its amount can be moved there.
 */
export function presetComes(photo: Photo | null, parts: SettingsParts): boolean {
  const look = photo === null ? undefined : lookOf(photo);
  const applied = look?.preset;
  if (look === undefined || applied === undefined || !presetIsLive(look.grade, applied)) return false;
  return presetCovered(applied, parts);
}

/** Whether the parts chosen hold the sliders that a preset sets and, where it puts nodes, the nodes. */
export function presetCovered(applied: AppliedPreset, parts: SettingsParts): boolean {
  const sliders = Object.keys(applied.look.basic ?? {}) as PhotoBasicSetting[];
  return sliders.every(slider => parts.sliders.includes(slider)) && ((applied.look.grade?.nodes.length ?? 0) === 0 || parts.grade);
}

/**
 * What copied settings carry of the beauty layer of `look` (PROTOCOL.md, "Copying the settings of photos"): its settings, without its
 * analysis, its faces and its spots, which are of its own picture; null where it has no beauty layer.
 */
export function beautyCopyOf(look: PhotoLook): BeautyCopy | null {
  const content = (look.layers ?? []).find(layer => layer.content.kind === 'beauty')?.content;
  if (content?.kind !== 'beauty') return null;
  const { kind: _kind, analysis: _analysis, faces: _faces, spots: _spots, rejected: _rejected, ...copy } = content;
  return structuredClone(copy);
}

/** What copied settings carry of the reshape layer of `look`: its settings, without its analysis, its faces, its band and its person. */
export function reshapeCopyOf(look: PhotoLook): ReshapeCopy | null {
  const content = (look.layers ?? []).find(layer => layer.content.kind === 'reshape')?.content;
  if (content?.kind !== 'reshape') return null;
  const { kind: _kind, analysis: _analysis, faces: _faces, band: _band, person: _person, ...copy } = content;
  return structuredClone(copy);
}

/**
 * The settings of the parts chosen of the current version of `photo`, whose picture is `upright` (its size upright, as its media
 * is shown, where it is known): what Copy Settings keeps. The last preset comes only where it can (`presetComes`).
 */
export function settingsOf(photo: Photo, upright: { width: number; height: number } | null, parts: SettingsParts): PastedSettings {
  const look = lookOf(photo);
  const settings: PastedSettings = {};
  if (look === undefined) return settings;
  if (parts.frame && (look.frame.crop === null || upright !== null)) {
    const { crop, angle, turns, flip_horizontal: flipH, flip_vertical: flipV } = look.frame;
    settings.frame = { crop, angle, turns, flip_horizontal: flipH, flip_vertical: flipV };
    if (crop !== null && upright !== null) settings.frame.canvas = frameCanvas(look.frame, upright.width, upright.height);
  }
  if (parts.sliders.length > 0) {
    const basic = photoBasicOf(look.grade);
    settings.basic = Object.fromEntries(ALL_SLIDERS.filter(slider => parts.sliders.includes(slider)).map(slider => [slider, basic[slider]]));
  }
  if (parts.grade) settings.grade = withoutPhotoNode(look.grade);
  if (parts.preset && presetComes(photo, parts) && look.preset !== undefined) settings.preset = look.preset;
  // How its camera raw is developed, whole: none where the version sets nothing, as its file says.
  if (parts.raw) settings.raw = look.raw === undefined || Object.keys(look.raw).length === 0 ? null : { ...look.raw };
  // Its lens corrections and its effects, whole, and the settings of its beauty and reshape layers: none where it has none.
  if (parts.lens) settings.lens = look.lens === undefined ? null : structuredClone(look.lens);
  if (parts.effects) settings.effects = look.effects === undefined ? null : structuredClone(look.effects);
  if (parts.beauty) settings.beauty = beautyCopyOf(look);
  if (parts.reshape) settings.reshape = reshapeCopyOf(look);
  if (parts.rating) settings.rating = photo.rating;
  if (parts.flag) settings.flag = photo.flag;
  if (parts.label) settings.label = photo.label;
  if (parts.keywords) settings.keywords = [...(photo.keywords ?? [])];
  if (parts.title) settings.title = photo.title ?? '';
  if (parts.caption) settings.caption = photo.caption ?? '';
  return settings;
}

/**
 * The settings of the parts chosen of a photo that nobody touched: what Reset Settings pastes. The whole picture, every slider
 * chosen at 0, no node after the node of the Photo tab, the last preset taken away (its parts put back where it is as it left
 * them), its camera raw developed as its file says, no lens corrections, effects, beauty or reshaping, no rating, flag or label, and
 * no keywords, title or caption.
 */
export function resetSettings(parts: SettingsParts): PastedSettings {
  const settings: PastedSettings = {};
  if (parts.frame) settings.frame = wholeFrame();
  if (parts.sliders.length > 0) {
    settings.basic = Object.fromEntries(ALL_SLIDERS.filter(slider => parts.sliders.includes(slider)).map(slider => [slider, 0])) as Partial<PhotoBasic>;
  }
  if (parts.grade) settings.grade = emptyGrade();
  if (parts.preset) settings.preset = null;
  if (parts.raw) settings.raw = null;
  if (parts.lens) settings.lens = null;
  if (parts.effects) settings.effects = null;
  if (parts.beauty) settings.beauty = null;
  if (parts.reshape) settings.reshape = null;
  if (parts.rating) settings.rating = 0;
  if (parts.flag) settings.flag = 'none';
  if (parts.label) settings.label = null;
  if (parts.keywords) settings.keywords = [];
  if (parts.title) settings.title = '';
  if (parts.caption) settings.caption = '';
  return settings;
}

/** Whether settings give any part (the lens corrections, the effects, the beauty and the reshaping among them): none is pasted otherwise. */
export function settingsGiven(settings: PastedSettings): boolean {
  return Object.keys(settings).length > 0;
}

/** Where the parts that each dialog chose last are kept, in this window: Lightroom's dialogs keep them. */
export const PARTS_KEPT = { copy: 'columbina.photo.copyParts', sync: 'columbina.photo.syncParts', reset: 'columbina.photo.resetParts' } as const;
export type PartsDialog = keyof typeof PARTS_KEPT;

/** The parts that a dialog chose last, as they were kept; what it chooses at first where none were, or they cannot be read. */
export function keptParts(dialog: PartsDialog): SettingsParts {
  try {
    const read = JSON.parse(localStorage.getItem(PARTS_KEPT[dialog]) ?? 'null') as unknown;
    if (read === null || typeof read !== 'object') return defaultParts();
    const kept = read as Partial<Record<string, unknown>>;
    const parts = defaultParts();
    if (Array.isArray(kept.sliders)) parts.sliders = ALL_SLIDERS.filter(slider => (kept.sliders as unknown[]).includes(slider));
    for (const part of SETTING_PARTS) if (typeof kept[part] === 'boolean') parts[part] = kept[part] as boolean;
    return parts;
  } catch {
    return defaultParts();
  }
}

/** Keep the parts that a dialog chose, for the next time; nothing where the window keeps nothing. */
export function keepParts(dialog: PartsDialog, parts: SettingsParts): void {
  try {
    localStorage.setItem(PARTS_KEPT[dialog], JSON.stringify(parts));
  } catch {
    // A window that keeps nothing chooses as at first the next time.
  }
}

/** What Copy Settings kept: the photo it was copied from, the parts chosen and the settings, and the session of the engine. */
export interface CopiedSettings { from: string; parts: SettingsParts; settings: PastedSettings; session: number }

/** The settings copied last, for each engine the page reaches: kept while the page is left, as Lightroom keeps them. */
const clipboards = new WeakMap<object, CopiedSettings>();

/** The settings copied last of the engine of `bridge`, where they are of `session`. */
export function copiedOf(bridge: object, session: number): CopiedSettings | null {
  const copied = clipboards.get(bridge);
  return copied !== undefined && copied.session === session ? copied : null;
}

/** Keep the settings copied. */
export function keepCopied(bridge: object, copied: CopiedSettings): void {
  clipboards.set(bridge, copied);
}
