/**
 * The Magic Mask of a corrector as the palette reads and changes it (Reference Manual 20, pp. 3201–3208; PROTOCOL.md, "Magic Mask";
 * video spec §3.9 and §14.1): read whole, every setting at its default where the node leaves it out; its objects, their clicks and their
 * strokes changed within the bounds that the engine checks; and what the palette sends of it, the mask put whole into `set_node`. Pure,
 * so that the palette and its tests work from the same rules.
 *
 * The engine keeps a mask of 1 to 8 objects, each of 1 to 64 clicks, the clicks of all of them on at most 64 source frames; a mask with
 * no object is none (`magic_mask: null`). A setting that is at its default is not written (Smart Refine 0, Invert off, Matte Finesse as
 * a new one, no parts, generation 0): the palette writes none of them where the node had none, and `null` where it had one, which the
 * engine reads as the default.
 */
import type { FinesseShape, MaskClick, MaskFinesse, MaskQuality, MaskStroke, PersonPart } from '../../../videoAiModel';

/** The most objects of a mask, clicks of an object, frames with clicks of a mask, and points of a stroke (`grade/ai.rs`). */
export const MOST_OBJECTS = 8;
export const MOST_CLICKS = 64;
export const MOST_CLICK_FRAMES = 64;
export const MOST_STROKE_POINTS = 4096;
/** Where a click or a point of a stroke may lie, in shares of the upright picture: a little beyond its edges. */
export const SHARES: readonly [low: number, high: number] = [-0.1, 1.1];
/** Smart Refine: -1 contracts, 1 expands, 0 refines nothing. */
export const REFINE: readonly [low: number, high: number] = [-1, 1];

/** Matte Finesse that changes nothing: White Clip 100, every other control 0, and no shape. */
export const DEFAULT_FINESSE: Readonly<MaskFinesse> = {
  shape: 'none', radius: 0, smoothing: 0, blur: 0, clean_black: 0, clean_white: 0, iterations: 0, denoise: 0, in_out_ratio: 0,
  black_clip: 0, white_clip: 100, post_filter: 0, consistency: 0,
};
/** The shapes of Matte Finesse, in the order of its menu. */
export const FINESSE_SHAPES: readonly FinesseShape[] = ['none', 'shrink', 'grow', 'opening', 'closing'];
/** The numbers of Matte Finesse, in the order of the palette (pp. 3207–3208). */
export type FinesseNumber = Exclude<keyof MaskFinesse, 'shape'>;
export const FINESSE_NUMBERS: readonly FinesseNumber[] = [
  'radius', 'smoothing', 'blur', 'clean_black', 'clean_white', 'iterations', 'denoise', 'in_out_ratio', 'black_clip', 'white_clip',
  'post_filter', 'consistency',
];
/** The range of each number of Matte Finesse: Iterations 0 to 10, In/Out Ratio -100 to 100, the others 0 to 100. */
export function finesseRange(name: FinesseNumber): readonly [low: number, high: number] {
  if (name === 'iterations') return [0, 10];
  if (name === 'in_out_ratio') return [-100, 100];
  return [0, 100];
}
/** The parts of a person that the mask may keep, in the order of the palette (pp. 3216–3217). */
export const PERSON_PARTS: readonly PersonPart[] = ['face', 'hair', 'torso', 'clothing_top', 'clothing_bottom', 'arms', 'shoes', 'legs', 'hat'];

/** An object of a mask as the palette reads it: its strokes there, none where it has none. */
export interface Thing { id: string; clicks: MaskClick[]; strokes: MaskStroke[] }

/** A Magic Mask as the palette reads it: every setting there, at its default where the node leaves it out. */
export interface Mask {
  objects: Thing[];
  quality: MaskQuality;
  refine: number;
  invert: boolean;
  finesse: MaskFinesse;
  parts: PersonPart[] | null;
  generation: number;
}

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);
const numberOr = (value: unknown, fallback: number): number => (typeof value === 'number' && Number.isFinite(value) ? value : fallback);

/** A click as the node holds it, or none where it is not one. */
function readClick(value: unknown): MaskClick[] {
  if (!isRecord(value)) return [];
  const { frame, x, y, add } = value;
  if (typeof frame !== 'number' || typeof x !== 'number' || typeof y !== 'number') return [];
  return [{ frame, x, y, add: add !== false }];
}

/** A stroke as the node holds it, or none where it is not one. */
function readStroke(value: unknown): MaskStroke[] {
  if (!isRecord(value) || typeof value.frame !== 'number' || !Array.isArray(value.points)) return [];
  const points = value.points.filter((point): point is [number, number] => Array.isArray(point) && point.length === 2
    && typeof point[0] === 'number' && typeof point[1] === 'number').map(([x, y]): [number, number] => [x, y]);
  return [{ frame: value.frame, add: value.add !== false, size: numberOr(value.size, 0.03), points }];
}

/** An object as the node holds it, or none where it is not one. */
function readObject(value: unknown): Thing[] {
  if (!isRecord(value) || typeof value.id !== 'string' || !Array.isArray(value.clicks)) return [];
  const clicks = value.clicks.flatMap(readClick);
  const strokes = Array.isArray(value.strokes) ? value.strokes.flatMap(readStroke) : [];
  return [{ id: value.id, clicks, strokes }];
}

/** Matte Finesse as the node holds it: each control that it leaves out (or writes `null`) as a new one has it. */
export function readFinesse(value: unknown): MaskFinesse {
  if (!isRecord(value)) return { ...DEFAULT_FINESSE };
  const shape = FINESSE_SHAPES.find(each => each === value.shape) ?? 'none';
  const read: MaskFinesse = { ...DEFAULT_FINESSE, shape };
  for (const name of FINESSE_NUMBERS) read[name] = numberOr(value[name], DEFAULT_FINESSE[name]);
  return read;
}

/** Whether Matte Finesse is as a new one is: then the engine does not write it. */
export function isDefaultFinesse(finesse: MaskFinesse): boolean {
  return finesse.shape === DEFAULT_FINESSE.shape && FINESSE_NUMBERS.every(name => finesse[name] === DEFAULT_FINESSE[name]);
}

/**
 * The Magic Mask of a corrector's params (its `magic_mask`), read whole: none where it has none, where it is `null` (the copy of the
 * project holds what was sent), or where it has no object.
 */
export function readMask(params: unknown): Mask | null {
  const value = isRecord(params) ? params.magic_mask : undefined;
  if (!isRecord(value) || !Array.isArray(value.objects)) return null;
  const objects = value.objects.flatMap(readObject).filter(object => object.clicks.length > 0);
  if (objects.length === 0) return null;
  const parts = Array.isArray(value.parts) ? PERSON_PARTS.filter(part => (value.parts as unknown[]).includes(part)) : null;
  return {
    objects,
    quality: value.quality === 'better' ? 'better' : 'faster',
    refine: numberOr(value.refine, 0),
    invert: value.invert === true,
    finesse: readFinesse(value.finesse),
    parts: parts === null || parts.length === 0 ? null : parts,
    generation: Math.max(0, Math.round(numberOr(value.generation, 0))),
  };
}

/** A new mask of one object: its first click, at the quality chosen. */
export function newMask(id: string, click: MaskClick, quality: MaskQuality): Mask {
  return { objects: [{ id, clicks: [click], strokes: [] }], quality, refine: 0, invert: false, finesse: { ...DEFAULT_FINESSE }, parts: null, generation: 0 };
}

/** An object as the engine writes it: its strokes only where it has some. */
function writtenObject(object: Thing): Record<string, unknown> {
  const clicks = object.clicks.map(({ frame, x, y, add }) => ({ frame, x, y, add }));
  return object.strokes.length === 0 ? { id: object.id, clicks }
    : { id: object.id, clicks, strokes: object.strokes.map(({ frame, add, size, points }) => ({ frame, add, size, points: points.map(([x, y]) => [x, y]) })) };
}

/**
 * What `set_node` is given of the mask, whole, to make `next` of `before` (what the node has now): `null` where `next` is none, the
 * mask with every field it sets otherwise. A setting at its default is left out where `before` had it at its default too (or there was
 * no mask), and is `null` where `before` had another, which the engine reads as the default; so a mask written anew is written as the
 * engine writes it, and one changed takes back what it no longer sets.
 */
export function maskPatch(next: Mask | null, before: Mask | null): Record<string, unknown> | null {
  if (next === null || next.objects.length === 0) return null;
  const patch: Record<string, unknown> = { objects: next.objects.map(writtenObject), quality: next.quality };
  const put = (name: string, value: unknown, isDefault: boolean, wasDefault: boolean) => {
    if (!isDefault) patch[name] = value;
    else if (!wasDefault) patch[name] = null;
  };
  put('refine', next.refine, next.refine === 0, before === null || before.refine === 0);
  put('invert', true, !next.invert, before === null || !before.invert);
  put('finesse', { ...next.finesse }, isDefaultFinesse(next.finesse), before === null || isDefaultFinesse(before.finesse));
  put('parts', next.parts === null ? null : [...next.parts], next.parts === null, before === null || before.parts === null);
  put('generation', next.generation, next.generation === 0, before === null || before.generation === 0);
  return patch;
}

/** The id of a new object: `o` and the first number from 1 that no object of the mask has. */
export function newObjectId(mask: Mask | null): string {
  const taken = new Set(mask?.objects.map(object => object.id) ?? []);
  let n = 1;
  while (taken.has(`o${n}`)) n += 1;
  return `o${n}`;
}

/** The source frames that the clicks of a mask are on, each once, in order: the reference frames of its tracking. */
export function clickFrames(mask: Mask | null): number[] {
  const frames = new Set<number>();
  for (const object of mask?.objects ?? []) for (const click of object.clicks) frames.add(click.frame);
  return [...frames].sort((a, b) => a - b);
}

/** Why a change of the clicks was not made: the mask would have too many objects, the object too many clicks, or too many frames. */
export type Refusal = 'objects' | 'clicks' | 'frames' | 'no_object';
/** A change of the mask: the mask it makes (none where it took the last object away), or why it was not made. */
export type Changed = { mask: Mask | null; object: string | null } | { refused: Refusal };

/** Whether a place is within the shares that the engine takes. */
export const inShares = (x: number, y: number): boolean => x >= SHARES[0] && x <= SHARES[1] && y >= SHARES[0] && y <= SHARES[1];

/**
 * A click added to the object `object` (to a new one where it is null or not in the mask), on a new mask of `quality` where there is
 * none: refused where the mask has 8 objects already, the object 64 clicks, or the clicks would be on more than 64 frames.
 */
export function withClick(mask: Mask | null, object: string | null, click: MaskClick, quality: MaskQuality): Changed {
  const known = mask?.objects.find(each => each.id === object) ?? null;
  if (mask !== null && clickFrames(mask).length >= MOST_CLICK_FRAMES && !clickFrames(mask).includes(click.frame)) return { refused: 'frames' };
  if (known === null) {
    if (mask === null) {
      const id = newObjectId(null);
      return { mask: newMask(id, click, quality), object: id };
    }
    if (mask.objects.length >= MOST_OBJECTS) return { refused: 'objects' };
    const id = newObjectId(mask);
    return { mask: { ...mask, objects: [...mask.objects, { id, clicks: [click], strokes: [] }] }, object: id };
  }
  if (known.clicks.length >= MOST_CLICKS) return { refused: 'clicks' };
  const objects = mask!.objects.map(each => (each.id === known.id ? { ...each, clicks: [...each.clicks, click] } : each));
  return { mask: { ...mask!, objects }, object: known.id };
}

/** The mask with a click of an object moved to another place of its frame. */
export function withClickMoved(mask: Mask, object: string, index: number, x: number, y: number): Mask {
  return {
    ...mask,
    objects: mask.objects.map(each => (each.id !== object ? each
      : { ...each, clicks: each.clicks.map((click, at) => (at === index ? { ...click, x, y } : click)) })),
  };
}

/** The mask with a click of an object taken away: an object left with no click goes, and a mask left with no object is none. */
export function withoutClick(mask: Mask, object: string, index: number): Mask | null {
  const objects = mask.objects
    .map(each => (each.id !== object ? each : { ...each, clicks: each.clicks.filter((_, at) => at !== index) }))
    .filter(each => each.clicks.length > 0);
  return objects.length === 0 ? null : { ...mask, objects };
}

/** The mask with an object taken away: none where it was the last. */
export function withoutObject(mask: Mask, object: string): Mask | null {
  const objects = mask.objects.filter(each => each.id !== object);
  return objects.length === 0 ? null : { ...mask, objects };
}

/** A stroke of paint added to an object of the mask (the first where `object` is none of them): refused where there is no object. */
export function withStroke(mask: Mask | null, object: string | null, stroke: MaskStroke): Changed {
  if (mask === null) return { refused: 'no_object' };
  const id = mask.objects.some(each => each.id === object) ? object! : mask.objects[0].id;
  const objects = mask.objects.map(each => (each.id === id ? { ...each, strokes: [...each.strokes, stroke] } : each));
  return { mask: { ...mask, objects }, object: id };
}

/** The mask with the clicks, or the strokes, of one source frame taken away: objects left with no click go. */
export function withoutFrame(mask: Mask, frame: number, what: 'clicks' | 'strokes'): Mask | null {
  if (what === 'strokes') {
    return { ...mask, objects: mask.objects.map(each => ({ ...each, strokes: each.strokes.filter(stroke => stroke.frame !== frame) })) };
  }
  const objects = mask.objects.map(each => ({ ...each, clicks: each.clicks.filter(click => click.frame !== frame) })).filter(each => each.clicks.length > 0);
  return objects.length === 0 ? null : { ...mask, objects };
}

/**
 * What the series of the mask's tracking is made by (video spec §6.3: the objects' clicks, the quality, the generation): two masks of
 * one key share their tracks, and a change of it is a change of what was tracked (the frame under the pointer is asked again).
 */
export function seriesKey(mask: Mask | null): string {
  if (mask === null) return '';
  return JSON.stringify([mask.objects.map(object => [object.id, object.clicks.map(({ frame, x, y, add }) => [frame, x, y, add])]), mask.quality, mask.generation]);
}

/** The clicks of a mask on a source frame, each with its object and its place among the object's clicks. */
export interface PlacedClick { object: string; index: number; click: MaskClick }
export function clicksOn(mask: Mask | null, frame: number): PlacedClick[] {
  return (mask?.objects ?? []).flatMap(object => object.clicks.flatMap((click, index) => (click.frame === frame ? [{ object: object.id, index, click }] : [])));
}

/** The strokes of a mask on a source frame. */
export function strokesOn(mask: Mask | null, frame: number): MaskStroke[] {
  return (mask?.objects ?? []).flatMap(object => object.strokes.filter(stroke => stroke.frame === frame));
}

/**
 * The click on `frame` nearest a place, of those within `reach` of it, where `distance` says how far a click is from it (in pixels of
 * the screen): none where none is so near. Those of `prefer` (the object chosen) go first where two are as near.
 */
export function nearestClick(mask: Mask | null, frame: number, distance: (click: MaskClick) => number, reach: number, prefer: string | null): PlacedClick | null {
  let best: { at: PlacedClick; far: number } | null = null;
  for (const at of clicksOn(mask, frame)) {
    const far = distance(at.click) - (at.object === prefer ? 1e-6 : 0);
    if (far <= reach && (best === null || far < best.far)) best = { at, far };
  }
  return best?.at ?? null;
}

/**
 * The points of a stroke as the pointer draws them: a point is taken where it lies at least `step` (shares of the height) from the last
 * taken, and the last one always; at most `MOST_STROKE_POINTS`, beyond which the points are dropped evenly. Each kept within the
 * shares that the engine takes.
 */
export function strokePoints(drawn: readonly (readonly [number, number])[], step: number): [number, number][] {
  const within = (value: number) => Math.min(SHARES[1], Math.max(SHARES[0], value));
  const kept: [number, number][] = [];
  for (const [x, y] of drawn) {
    const last = kept[kept.length - 1];
    if (last === undefined || Math.hypot(x - last[0], y - last[1]) >= step) kept.push([within(x), within(y)]);
  }
  const end = drawn[drawn.length - 1];
  const last = kept[kept.length - 1];
  if (end !== undefined && last !== undefined && (last[0] !== within(end[0]) || last[1] !== within(end[1]))) kept.push([within(end[0]), within(end[1])]);
  if (kept.length <= MOST_STROKE_POINTS) return kept;
  const every = kept.length / MOST_STROKE_POINTS;
  return Array.from({ length: MOST_STROKE_POINTS }, (_, at) => kept[Math.min(kept.length - 1, Math.floor(at * every))]);
}

/** The quality of a mask with Smart Refine as the engine takes it: none of Faster. */
export function withQuality(mask: Mask, quality: MaskQuality): Mask {
  return { ...mask, quality, refine: quality === 'better' ? mask.refine : 0 };
}
