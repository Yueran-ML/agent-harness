/**
 * The layers of the current version of a photo as the Layers panel of the Photo page shows and changes them (photo plan P17; spec
 * of 2026-11-27 §3.11, §5.7, §17.5; PROTOCOL.md, "Layers of photos"), worked out apart from the panel so that each rule can be
 * tried by itself: the rows from the top down, where a new layer and a layer dragged go, the names of new layers and of copies,
 * which layers merge down and whether flattening has anything to do, where the grade layer sits, the layers pasted from another
 * photo, the thumbnails that the engine draws, and how a refusal of a change of the layers is said.
 *
 * A stack is held from the bottom (just above the picture) to the top, exactly one of its layers the grade layer, where the grade
 * of the version (the Photo tab and the Color page) is done; a version without layers has none, and draws as one whose stack is the
 * grade layer alone.
 */
import type { Messages } from '../../../messages/en';
import type { PhotoLayersLabel } from '../../../messages/photoLayers';
import { afterWord, beforeWord } from '../../../messages/spacing';
import {
  gradeLayer, type Media, type Op, type Photo, type PhotoLayer, type PhotoLayerContent, type PhotoLayerKind,
} from '../../engine';
import { addLayer } from '../../photos';

/** The most characters of the name of a layer, as the engine keeps it (`grade::LONGEST_LABEL`). */
export const LONGEST_NAME = 100;
/** What a new smoothing layer starts from: strength 0.35, all the fine texture kept, a low pass of 20 picture pixels. */
export const NEW_SMOOTH: Readonly<{ strength: number; texture: number; radius: number }> = { strength: 0.35, texture: 1, radius: 20 };
/** What a drag of a layer carries: the session, the photo and the layer, as JSON. */
export const LAYER_DRAG = 'application/x-clavilux-layer';

/** An adjustment layer: a layer whose content is a grade of its own, done to the layers below it. */
export type AdjustLayer = PhotoLayer & { content: Extract<PhotoLayerContent, { kind: 'adjust' }> };
/** The labels of the layers, as `label.studio.photoLayers` of the catalogues has them. */
export type LayerLabels = Readonly<Record<PhotoLayersLabel, string>>;

const NO_LAYERS: readonly PhotoLayer[] = [];

/** The name of each kind of layer, as the panel says it where a layer has no name of its own. */
export const KIND_NAMES: Readonly<Record<PhotoLayerKind, PhotoLayersLabel>> = {
  grade: 'Grade', pixel: 'Pixel layer', adjust: 'Adjustment layer', smooth: 'Smoothing layer', liquify: 'Liquify layer',
  beauty: 'Beauty layer', reshape: 'Reshape layer',
};

/** The layers of the current version of a photo, from the bottom up; none where it has none, or there is no photo. */
export function layersOf(photo: Photo | null): readonly PhotoLayer[] {
  return (photo === null ? undefined : photo.versions[photo.version]?.layers) ?? NO_LAYERS;
}

/** Whether a layer is the grade layer of its stack. */
export function isGradeLayer(layer: PhotoLayer): boolean {
  return layer.content.kind === 'grade';
}

/** The place of the grade layer among `layers`; -1 for a version without layers. */
export function gradeIndex(layers: readonly PhotoLayer[]): number {
  return layers.findIndex(isGradeLayer);
}

/**
 * A row of the Layers panel: a layer, its place in the stack (from the bottom), whether it lies above the grade layer, and whether
 * it is the grade layer of a version without layers (`virtual`), which no stack holds yet and which therefore cannot be changed.
 */
export interface StackRow { layer: PhotoLayer; index: number; above: boolean; virtual: boolean }

/** The rows of the panel from the top down: every layer of the stack, the grade layer among them; of a version without layers, its grade layer alone. */
export function rowsOf(layers: readonly PhotoLayer[]): StackRow[] {
  if (layers.length === 0) return [{ layer: gradeLayer(), index: 0, above: false, virtual: true }];
  const grade = gradeIndex(layers);
  return layers.map((layer, index) => ({ layer, index, above: grade >= 0 && index > grade, virtual: false })).reverse();
}

/** How many layers lie below the grade layer and how many above it; none of either for a version without layers. */
export function gradePlace(layers: readonly PhotoLayer[]): { below: number; above: number } {
  const grade = gradeIndex(layers);
  return grade < 0 ? { below: 0, above: 0 } : { below: grade, above: layers.length - grade - 1 };
}

/** The adjustment layer `id` of the current version of `photo`; none where it is not there or adjusts nothing. */
export function adjustLayerOf(photo: Photo | null, id: string | null | undefined): AdjustLayer | null {
  if (id === null || id === undefined) return null;
  const found = layersOf(photo).find(layer => layer.id === id);
  return found !== undefined && found.content.kind === 'adjust' ? found as AdjustLayer : null;
}

/**
 * Whether a visible liquify or reshape layer lies above the layer `id` of the current version of `photo`: what that layer draws is
 * then warped where the controls of its windows would not follow, so the engine neither draws nor edits them on the picture
 * (`window.input` refused with reason `warped`), and they are edited in the Window palette. False where there is no such layer.
 */
export function warpedAbove(photo: Photo | null, id: string | null | undefined): boolean {
  if (id === null || id === undefined) return false;
  const layers = layersOf(photo);
  const at = layers.findIndex(layer => layer.id === id);
  return at >= 0 && layers.slice(at + 1).some(layer => layer.visible !== false
    && (layer.content.kind === 'liquify' || layer.content.kind === 'reshape'));
}

/** The name that a layer is shown by: its own, else that of its kind; the grade layer is Grade. */
export function layerName(layer: PhotoLayer, labels: LayerLabels): string {
  if (isGradeLayer(layer)) return labels.Grade;
  return layer.name !== undefined && layer.name !== '' ? layer.name : labels[KIND_NAMES[layer.content.kind]];
}

/** Whether the engine takes a stack in this order: only pixel layers above the grade layer (`layer_above_grade`). */
export function stackHolds(layers: readonly PhotoLayer[]): boolean {
  const grade = gradeIndex(layers);
  return grade < 0 || layers.slice(grade + 1).every(layer => layer.content.kind === 'pixel');
}

/** `layers` with layer `id` moved to `index` of the layers without it, as `move_layer` moves it. */
function movedTo(layers: readonly PhotoLayer[], id: string, index: number): PhotoLayer[] {
  const moving = layers.find(layer => layer.id === id);
  const rest = layers.filter(layer => layer.id !== id);
  return moving === undefined ? rest : [...rest.slice(0, index), moving, ...rest.slice(index)];
}

/**
 * Where a new layer of `content` goes, as Photoshop puts one: right above the layer chosen, where a layer is chosen that is not the
 * grade layer and the new one may lie there. Else none is given, and the engine puts it where a layer of its kind goes (§3.11: a
 * pixel, adjustment, smoothing or liquify layer right below the grade layer).
 */
export function newLayerIndex(layers: readonly PhotoLayer[], content: PhotoLayerContent, selected: string | null): number | undefined {
  if (selected === null || content.kind === 'beauty' || content.kind === 'reshape') return undefined;
  const at = layers.findIndex(layer => layer.id === selected);
  if (at < 0 || isGradeLayer(layers[at])) return undefined;
  const index = at + 1;
  const made: PhotoLayer = { id: '', content };
  return stackHolds([...layers.slice(0, index), made, ...layers.slice(index)]) ? index : undefined;
}

/**
 * Where layer `id`, dragged onto the row of layer `onto`, goes: right above that layer or right below it, as its place among the
 * layers without it (`move_layer`'s `index`). None where it would stay where it is, or where the stack would not hold.
 */
export function dropIndex(layers: readonly PhotoLayer[], id: string, onto: string, above: boolean): number | null {
  const from = layers.findIndex(layer => layer.id === id);
  if (from < 0 || id === onto) return null;
  const at = layers.filter(layer => layer.id !== id).findIndex(layer => layer.id === onto);
  if (at < 0) return null;
  const index = above ? at + 1 : at;
  return index === from || !stackHolds(movedTo(layers, id, index)) ? null : index;
}

/** Where layer `id` goes one place up the stack (1) or down it (−1); none at an end, or where the stack would not hold. */
export function stepIndex(layers: readonly PhotoLayer[], id: string, by: 1 | -1): number | null {
  const from = layers.findIndex(layer => layer.id === id);
  const index = from + by;
  if (from < 0 || index < 0 || index > layers.length - 1) return null;
  return stackHolds(movedTo(layers, id, index)) ? index : null;
}

/** Whether a layer may be taken away: any but the grade layer, while it is not locked. */
export function canRemove(layer: PhotoLayer): boolean {
  return !isGradeLayer(layer) && layer.locked !== true;
}

/** Whether a layer may be duplicated: any but the grade layer, and the beauty and reshape layers, of which a version has one each. */
export function canDuplicate(layer: PhotoLayer): boolean {
  const kind = layer.content.kind;
  return kind !== 'grade' && kind !== 'beauty' && kind !== 'reshape';
}

/**
 * Whether layer `id` can be merged into the layer below it (the job `merge`): the one below is a pixel layer, neither is the grade
 * layer (so both lie on the same side of it), and neither is locked.
 */
export function canMergeDown(layers: readonly PhotoLayer[], id: string): boolean {
  const at = layers.findIndex(layer => layer.id === id);
  if (at < 1) return false;
  const upper = layers[at];
  const lower = layers[at - 1];
  return upper.visible !== false && lower.visible !== false && !isGradeLayer(upper) && !isGradeLayer(lower) && lower.content.kind === 'pixel' && lower.locked !== true && upper.locked !== true;
}

/** Whether flattening has anything to do (the job `flatten`): a layer below the grade layer that is shown. */
export function canFlatten(layers: readonly PhotoLayer[]): boolean {
  const grade = gradeIndex(layers);
  return grade > 0 && layers.slice(0, grade).some(layer => layer.visible !== false);
}

/** A name as the engine keeps it: without blanks at its ends, at most `LONGEST_NAME` characters. */
export function keptName(name: string): string {
  return [...name.trim()].slice(0, LONGEST_NAME).join('').trim();
}

/** The characters of Chinese and Japanese, beside which a word in Latin letters or a number stands with a blank. */
const CJK = /[々぀-ヿ一-鿿]/;

/**
 * A line of the words with what is put into it: each `{key}` of `template` in place of its value, with a blank between it and a
 * character of Chinese or Japanese beside it where it begins or ends in a Latin letter or a digit (`messages/spacing.ts`).
 */
export function filled(template: string, values: Readonly<Record<string, string | number>>): string {
  return template.replace(/\{(\w+)\}/g, (whole: string, key: string, at: number) => {
    const value = values[key];
    if (value === undefined) return whole;
    let text = String(value);
    const before = template[at - 1];
    const after = template[at + whole.length];
    if (before !== undefined && CJK.test(before)) text = afterWord(text);
    if (after !== undefined && CJK.test(after)) text = beforeWord(text);
    return text;
  });
}

/** The first of `base 1`, `base 2`… that no layer is called (`taken`), as Photoshop names new layers. */
export function numberedName(base: string, taken: ReadonlySet<string>): string {
  for (let number = 1; number <= taken.size + 1; number += 1) {
    const name = keptName(`${base} ${number}`);
    if (!taken.has(name)) return name;
  }
  return keptName(`${base} ${taken.size + 1}`);
}

/** The name of a copy of a layer called `name`: `template` (`{name} copy`) filled, and numbered where a layer is called so already. */
export function copyName(name: string, template: string, taken: ReadonlySet<string>): string {
  const first = keptName(filled(template, { name }));
  if (!taken.has(first)) return first;
  for (let number = 2; number <= taken.size + 2; number += 1) {
    const next = keptName(`${first} ${number}`);
    if (!taken.has(next)) return next;
  }
  return first;
}

/** The names that the layers of a stack are called, the names of their kinds counted where they have none of their own. */
export function namesOf(layers: readonly PhotoLayer[], labels: LayerLabels): Set<string> {
  return new Set(layers.map(layer => layerName(layer, labels)));
}

/** A layer as Duplicate adds it: the same in all, but for its id, which the engine gives, and its name. */
export function duplicateOf(layer: PhotoLayer, name: string): PhotoLayer {
  return { ...layer, id: '', name };
}

/** The layer that a drag names, where it is of this session and of photo `photo`; none else. */
export function draggedLayer(data: Pick<DataTransfer, 'getData'>, session: number, photo: string | null): string | null {
  try {
    const value = JSON.parse(data.getData(LAYER_DRAG)) as { session?: unknown; photo?: unknown; layer?: unknown } | null;
    return value !== null && value.session === session && value.photo === photo && typeof value.layer === 'string' ? value.layer : null;
  } catch {
    return null;
  }
}

/**
 * The size of the picture of a still, as its pixels are stored (before its EXIF orientation): the size of every mask, selection and
 * field of a version that starts from it (spec §2). None where its facts are not known.
 */
export function pictureSize(media: Media | undefined): { width: number; height: number } | null {
  const video = media?.facts.video;
  return video ? { width: video.width, height: video.height } : null;
}

/** A layer copied, and whether it lay above the grade layer of the version it was copied from. */
export interface CopiedLayer { layer: PhotoLayer; above: boolean }

/**
 * What a beauty or a reshape layer brings into another photo (§5.7): its settings, without the analysis, the faces, the spots, the
 * band and the person of the picture it was copied from (the engine analyses the new one); any other content as it is.
 */
export function pastedContent(content: PhotoLayerContent): PhotoLayerContent {
  if (content.kind === 'beauty') {
    const { analysis: _analysis, faces: _faces, spots: _spots, rejected: _rejected, ...settings } = content;
    return settings;
  }
  if (content.kind === 'reshape') {
    const { analysis: _analysis, faces: _faces, band: _band, person: _person, ...settings } = content;
    return settings;
  }
  return content;
}

/**
 * The operations that paste layers copied into the current version of `photo`, whose layers are `target` (§5.7): one `add_layer`
 * each, in one transaction, their ids for the engine to give, from the bottom up as they were copied. A layer that lay above the
 * grade layer (a pixel layer) goes on top; the others where the engine puts a layer of their kind. Into a picture of another size
 * (`samePicture` false) a mask is left off and a liquify layer out, as their bitmaps are of the size of the picture they were made
 * on (a pixel layer is placed by its transform and kept); a beauty or reshape layer goes without what was of the other picture, and
 * not where the version has one of its kind already. How many were left out, or kept without their mask, is told.
 */
export function pasteOps(photo: string, target: readonly PhotoLayer[], copied: readonly CopiedLayer[], samePicture: boolean): { ops: Op[]; left: number } {
  const ops: Op[] = [];
  let left = 0;
  // The layers of the stack as each is added: a version without layers takes the grade layer with its first.
  let count = target.length === 0 ? 1 : target.length;
  const unique = new Set<PhotoLayerKind>(target.map(layer => layer.content.kind).filter(kind => kind === 'beauty' || kind === 'reshape'));
  for (const { layer, above } of copied) {
    const kind = layer.content.kind;
    if (kind === 'grade') continue;
    if (kind === 'liquify' && !samePicture) {
      left += 1;
      continue;
    }
    if (kind === 'beauty' || kind === 'reshape') {
      if (unique.has(kind)) {
        left += 1;
        continue;
      }
      unique.add(kind);
    }
    const { mask, ...rest } = layer;
    if (mask !== undefined && !samePicture) left += 1;
    const pasted: PhotoLayer = { ...rest, id: '', content: pastedContent(layer.content), ...(mask !== undefined && samePicture ? { mask } : {}) };
    ops.push(addLayer(photo, pasted, above ? count : undefined));
    count += 1;
  }
  return { ops, left };
}

/**
 * A thumbnail of a layer as the engine draws it (`photo.layer_thumbnails`): a PNG of it, and of its mask where it has one, in base64.
 * A layer of no pixels of its own (an adjustment, smoothing, liquify, beauty or reshape layer) has its mask's alone, and its row the
 * icon of its kind.
 */
export interface LayerPicture { png?: string; mask?: string }

/** The thumbnails that `photo.layer_thumbnails` answered, by the layer they are of; none of what is not one, or draws nothing. */
export function thumbnailsOf(answer: unknown): Map<string, LayerPicture> {
  const pictures = new Map<string, LayerPicture>();
  const layers = answer !== null && typeof answer === 'object' ? (answer as { layers?: unknown }).layers : undefined;
  if (!Array.isArray(layers)) return pictures;
  for (const each of layers as unknown[]) {
    if (each === null || typeof each !== 'object') continue;
    const { layer, png, mask } = each as { layer?: unknown; png?: unknown; mask?: unknown };
    // The engine answers an empty `png` for a layer of no pixels of its own, with its mask where it has one.
    const drawn = typeof png === 'string' && png !== '' ? png : undefined;
    const masked = typeof mask === 'string' && mask !== '' ? mask : undefined;
    if (typeof layer !== 'string' || (drawn === undefined && masked === undefined)) continue;
    pictures.set(layer, { ...(drawn === undefined ? {} : { png: drawn }), ...(masked === undefined ? {} : { mask: masked }) });
  }
  return pictures;
}

/** A PNG in base64 as an image's address. */
export function pictureUrl(png: string): string {
  return `data:image/png;base64,${png}`;
}

/**
 * How the page says a refusal of a change of the layers (the overrides of `refusalOf`: by the reason and what it is of, or by the
 * reason alone): the stack's bounds and order, the grade layer, a locked layer, a version's still, a layer gone, and the pixels of
 * the store that a change names (§5.5).
 */
export function layerRefusals(words: Messages): Partial<Record<string, string>> {
  const said = words.hint.studio.photoLayers;
  const jobs = words.hint.studio.photoJobs;
  return {
    'out_of_range:layers': said['A version holds at most 100 layers besides the grade layer.'],
    'out_of_range:layer_above_grade': said['Only pixel layers can lie above the grade layer.'],
    'out_of_range:layer_unique': said['A version has at most one beauty layer and one reshape layer.'],
    'out_of_range:layer_kind': said['The grade layer is only shown or hidden.'],
    'out_of_range:layer_grade': said['This layer has no grade of its own.'],
    'out_of_range:layer_locked': jobs['The layer is locked.'],
    'out_of_range:layer_media': jobs['A version with layers or a selection keeps the picture that it starts from.'],
    'missing:layer': said['The layer is not there any more.'],
    'missing_pixels': jobs['Some image data is missing. Undo the last change and retry.'],
    'pixels_format': jobs["The layer has an incompatible pixel format. Undo the last change and retry."],
    'pixels_size': jobs['A mask, a selection or a field is not of the size of the photo.'],
  };
}
