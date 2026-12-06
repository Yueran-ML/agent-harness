/**
 * The beauty of a version of a photo as the Beauty tab works it out (spec of 2026-11-27 §13.6; PROTOCOL.md, "Beauty of photos"),
 * apart from the tab so that each part can be tried by itself: the items of its beauty layer and of its reshape layer (the
 * deformation) with their bounds, what each style gives them and their caps, mirrored from the engine's table of one-click beauty
 * (`model/src/beauty.rs`, `Beauty::styled` and `restyled`) for the strength slider and for what the tab shows; the beauty and
 * reshape layers of a version, and whether a version is deformed; what each slider, switch and choice of the tab sends; and how
 * the thumbnail of a face is cut from the photo's.
 *
 * A slider of 0 to 100 is kept as a share from 0 to 1, and the chin's −100 to 100 from −1 to 1, as the engine keeps them. What the
 * tab sends of a layer's content never names its analysis: the engine keeps the layer's own (`set_layer` of a content of no
 * analysis), which the tab's copy may not have heard of yet.
 */
import type { PhotoBeautyLabel } from '../../../messages/photoBeauty';
import type {
  BeautyItem, Blemishes, FaceBeauty, FaceShape, Op, PhotoLayer, PhotoLayerContent, PhotoLook, ReshapeItem, Style,
} from '../../engine';
import type { AnalysedPerson, OutputRect } from '../../photoEngine';
import { addLayer, removeLayer, setLayer } from '../../photos';

/** The content of a beauty layer, and of a reshape layer, as a layer of a stack holds them. */
export type BeautyContent = Extract<PhotoLayerContent, { kind: 'beauty' }>;
export type ReshapeContent = Extract<PhotoLayerContent, { kind: 'reshape' }>;

/** A beauty or reshape layer of a version, with its content. */
export interface Found<T> { layer: PhotoLayer; content: T }

/** The styles of one-click beauty, as the tab offers them, and their names. */
export const STYLES: readonly Style[] = ['natural', 'refined'];
export const STYLE_NAMES: Readonly<Record<Style, PhotoBeautyLabel>> = { natural: 'Natural', refined: 'Refined' };
/** Which blemishes each style heals (spec §13.6: Natural the red ones, Refined the red and the dark). */
export const STYLE_BLEMISHES: Readonly<Record<Style, Blemishes>> = { natural: 'red', refined: 'red_and_dark' };
/** What a beauty layer heals, as the tab offers it, and the names. */
export const BLEMISHES: readonly Blemishes[] = ['off', 'red', 'red_and_dark'];
export const BLEMISH_NAMES: Readonly<Record<Blemishes, PhotoBeautyLabel>> = { off: 'Off', red: 'Red', red_and_dark: 'Red and dark' };

/** The bounds of the beauty items, as the engine checks them (`model/src/beauty.rs`): the caps of the table of §13.6. */
export const MOST_SMOOTHING = 0.85;
export const LEAST_TEXTURE = 0.8;
export const MOST_BRIGHTEN = 0.6;
export const MOST_EYES = 0.8;
export const MOST_TEETH = 0.8;

/** The numbers of a beauty layer that its sliders set, and those that a face may have of its own. */
export type BeautyValue = 'smoothing' | 'texture' | 'brighten' | 'eyes' | 'teeth';
export type FaceBeautyValue = 'smoothing' | 'brighten' | 'eyes' | 'teeth';
/** The numbers of a reshape layer that its sliders set (the deformation), and those that a face may have of its own. */
export type ReshapeValue = 'eyes' | 'face' | 'chin' | 'body' | 'legs';
export type FaceShapeValue = 'eyes' | 'face_slim' | 'chin';

/** A slider of the tab: the strength of the style, or a number of the beauty or of the reshape layer. */
export type SliderId = 'strength' | `beauty-${BeautyValue}` | `reshape-${ReshapeValue}`;

/**
 * A row of the table of one-click beauty (§13.6): its bounds as the engine keeps them (shares), what each style gives it at a
 * strength of 1, whether the strength scales it (it does not the texture), and its name on the tab.
 */
interface Row { least: number; most: number; natural: number; refined: number; scaled: boolean; label: PhotoBeautyLabel }
/** A row of the beauty layer, and the number of a face's own that it sets where the face has values of its own. */
export interface BeautyRow extends Row { layer: 'beauty'; id: `beauty-${BeautyValue}`; value: BeautyValue; own: FaceBeautyValue | null }
/** A row of the reshape layer: a deformation. */
export interface ReshapeRow extends Row { layer: 'reshape'; id: `reshape-${ReshapeValue}`; value: ReshapeValue; own: FaceShapeValue | null }
export type ItemRow = BeautyRow | ReshapeRow;

/** The items of the beauty layer: smoothing 35 and 60 of 85, texture 100 and 90 (never scaled), brighten 15 and 30 of 60, bright eyes 25 and 45 of 80, white teeth 30 and 50 of 80. */
export const BEAUTY_ROWS: readonly BeautyRow[] = [
  { layer: 'beauty', id: 'beauty-smoothing', value: 'smoothing', own: 'smoothing', least: 0, most: MOST_SMOOTHING, natural: 0.35, refined: 0.6, scaled: true, label: 'Smoothing' },
  { layer: 'beauty', id: 'beauty-texture', value: 'texture', own: null, least: LEAST_TEXTURE, most: 1, natural: 1, refined: 0.9, scaled: false, label: 'Texture' },
  { layer: 'beauty', id: 'beauty-brighten', value: 'brighten', own: 'brighten', least: 0, most: MOST_BRIGHTEN, natural: 0.15, refined: 0.3, scaled: true, label: 'Brighten skin' },
  { layer: 'beauty', id: 'beauty-eyes', value: 'eyes', own: 'eyes', least: 0, most: MOST_EYES, natural: 0.25, refined: 0.45, scaled: true, label: 'Bright eyes' },
  { layer: 'beauty', id: 'beauty-teeth', value: 'teeth', own: 'teeth', least: 0, most: MOST_TEETH, natural: 0.3, refined: 0.5, scaled: true, label: 'White teeth' },
];
/** The items of the reshape layer, each a deformation: the eyes and the face 20 and 40 of 100, the chin, the body and the legs none of a style. */
export const RESHAPE_ROWS: readonly ReshapeRow[] = [
  { layer: 'reshape', id: 'reshape-eyes', value: 'eyes', own: 'eyes', least: 0, most: 1, natural: 0.2, refined: 0.4, scaled: true, label: 'Enlarge eyes' },
  { layer: 'reshape', id: 'reshape-face', value: 'face', own: 'face_slim', least: 0, most: 1, natural: 0.2, refined: 0.4, scaled: true, label: 'Slim face' },
  { layer: 'reshape', id: 'reshape-chin', value: 'chin', own: 'chin', least: -1, most: 1, natural: 0, refined: 0, scaled: true, label: 'Chin' },
  { layer: 'reshape', id: 'reshape-body', value: 'body', own: null, least: 0, most: 1, natural: 0, refined: 0, scaled: true, label: 'Slim body' },
  { layer: 'reshape', id: 'reshape-legs', value: 'legs', own: null, least: 0, most: 1, natural: 0, refined: 0, scaled: true, label: 'Longer legs' },
];
const BEAUTY_VALUES: readonly BeautyValue[] = BEAUTY_ROWS.map(row => row.value);
const RESHAPE_VALUES: readonly ReshapeValue[] = RESHAPE_ROWS.map(row => row.value);
const FACE_BEAUTY_VALUES: readonly FaceBeautyValue[] = ['smoothing', 'brighten', 'eyes', 'teeth'];

/** Whether an item of the tab is a deformation: one of the reshape layer, marked so on the tab. */
export function isDeformation(row: ItemRow): boolean {
  return row.layer === 'reshape';
}

/** The row of a slider of the tab, or none of the strength. */
export function rowOf(slider: SliderId): ItemRow | undefined {
  return [...BEAUTY_ROWS, ...RESHAPE_ROWS].find(row => row.id === slider);
}

function beautyRow(value: BeautyValue): BeautyRow {
  return BEAUTY_ROWS.find(row => row.value === value)!;
}

function reshapeRow(value: ReshapeValue): ReshapeRow {
  return RESHAPE_ROWS.find(row => row.value === value)!;
}

/** What `style` gives a row at `strength`, as the engine works it out: its value times the strength (the texture as it is), within its cap. */
export function styledValue(row: Row, style: Style, strength: number): number {
  const given = style === 'natural' ? row.natural : row.refined;
  return Math.min(row.scaled ? given * strength : given, row.most);
}

/** The beauty items of `style` at `strength`, as one click sets them (`Beauty::styled`), of no analysis, face of its own or spot. */
export function styledBeauty(style: Style, strength: number): BeautyContent {
  const at = (value: BeautyValue) => styledValue(beautyRow(value), style, strength);
  return {
    kind: 'beauty', style, strength, smoothing: at('smoothing'), texture: at('texture'), brighten: at('brighten'), eyes: at('eyes'),
    teeth: at('teeth'), blemishes: STYLE_BLEMISHES[style],
  };
}

/** The reshaping of `style` at `strength` (`Reshape::styled`): of the face only, the chin, the body and the legs none. */
export function styledReshape(style: Style, strength: number): ReshapeContent {
  const at = (value: ReshapeValue) => styledValue(reshapeRow(value), style, strength);
  return { kind: 'reshape', style, strength, eyes: at('eyes'), face: at('face'), chin: at('chin'), body: at('body'), legs: at('legs') };
}

/**
 * A beauty layer's content with its style and strength changed (`Beauty::restyled`): each item that was not set by hand as `style`
 * gives it at `strength`, those of `edited` kept, and everything else as it was; with no style, every item kept.
 */
export function restyledBeauty(beauty: BeautyContent, style: Style | undefined, strength: number): BeautyContent {
  const { style: _was, ...rest } = beauty;
  const made: BeautyContent = style === undefined ? { ...rest, strength } : { ...rest, style, strength };
  if (style === undefined) return made;
  const fresh = styledBeauty(style, strength);
  const edited = new Set<BeautyItem>(beauty.edited ?? []);
  for (const value of BEAUTY_VALUES) if (!edited.has(value)) made[value] = fresh[value];
  if (!edited.has('blemishes')) made.blemishes = fresh.blemishes;
  return made;
}

/** A reshape layer's content with its style and strength changed (`Reshape::restyled`), the items of `edited` kept. */
export function restyledReshape(reshape: ReshapeContent, style: Style | undefined, strength: number): ReshapeContent {
  const { style: _was, ...rest } = reshape;
  const made: ReshapeContent = style === undefined ? { ...rest, strength } : { ...rest, style, strength };
  if (style === undefined) return made;
  const fresh = styledReshape(style, strength);
  const edited = new Set<ReshapeItem>(reshape.edited ?? []);
  for (const value of RESHAPE_VALUES) if (!edited.has(value)) made[value] = fresh[value];
  return made;
}

/** A beauty layer of nothing yet, as the tab adds one: every item 0, all the fine texture kept, no blemish healed, of no style. */
export function emptyBeauty(): BeautyContent {
  return { kind: 'beauty', smoothing: 0, texture: 1, brighten: 0, eyes: 0, teeth: 0, blemishes: 'off' };
}

/** A reshape layer of nothing yet: nothing reshaped, of no style. */
export function emptyReshape(): ReshapeContent {
  return { kind: 'reshape', eyes: 0, face: 0, chin: 0, body: 0, legs: 0 };
}

/** What a double click on a slider's name puts it back to: none of the item (all the fine texture kept), or the full strength. */
export function sliderDefault(slider: SliderId): number {
  if (slider === 'strength') return 1;
  const row = rowOf(slider);
  if (row === undefined) return 0;
  return row.layer === 'beauty' ? emptyBeauty()[row.value] : emptyReshape()[row.value];
}

/** The beauty layer of a version and its content, where it has one (a version has one at most). */
export function beautyOf(look: PhotoLook | undefined): Found<BeautyContent> | null {
  for (const layer of look?.layers ?? []) if (layer.content.kind === 'beauty') return { layer, content: layer.content };
  return null;
}

/** The reshape layer of a version and its content, where it has one. */
export function reshapeOf(look: PhotoLook | undefined): Found<ReshapeContent> | null {
  for (const layer of look?.layers ?? []) if (layer.content.kind === 'reshape') return { layer, content: layer.content };
  return null;
}

/** Whether a version is deformed, as the mark of a photo's card says it: it shows a reshape or a liquify layer (spec §13.6.5). */
export function deformed(look: PhotoLook | undefined): boolean {
  return (look?.layers ?? []).some(layer => layer.visible !== false && (layer.content.kind === 'reshape' || layer.content.kind === 'liquify'));
}

/** Whether a layer is locked, which takes no change of its content. */
function locked(found: Found<unknown> | null): boolean {
  return found?.layer.locked === true;
}

/**
 * The style that a version's beauty was set by last and its strength: of its beauty layer where that has a style, else of its
 * reshape layer; none where neither has one.
 */
export function styleOf(look: PhotoLook | undefined): { style: Style; strength: number } | null {
  const beauty = beautyOf(look)?.content;
  const reshape = reshapeOf(look)?.content;
  const beautyStyle = beauty?.style;
  const reshapeStyle = reshape?.style;
  if (beautyStyle !== undefined) return { style: beautyStyle, strength: beauty?.strength ?? 1 };
  if (reshapeStyle !== undefined) return { style: reshapeStyle, strength: reshape?.strength ?? 1 };
  return null;
}

/** A content as the tab sends it: without its analysis, which the engine keeps of the layer's own (a copy behind it never erases it). */
export function sentBeauty(content: BeautyContent): BeautyContent {
  const { analysis: _analysis, ...rest } = content;
  return rest;
}

export function sentReshape(content: ReshapeContent): ReshapeContent {
  const { analysis: _analysis, ...rest } = content;
  return rest;
}

/** A list of the items set by hand, with `item` in it once. */
function withEdited<T extends string>(edited: readonly T[] | undefined, item: T): T[] {
  const list = edited ?? [];
  return list.includes(item) ? [...list] : [...list, item];
}

/** What a face has of its own on the beauty layer, and on the reshape layer. */
export function faceBeautyOf(content: BeautyContent | undefined, face: string): FaceBeauty | undefined {
  return content?.faces?.find(each => each.face === face);
}

export function faceShapeOf(content: ReshapeContent | undefined, face: string): FaceShape | undefined {
  return content?.faces?.find(each => each.face === face);
}

/** Whether what a face has of its own on the beauty layer holds values, not only whether it is off. */
function holdsBeauty(face: FaceBeauty | undefined): boolean {
  if (face === undefined) return false;
  const own: FaceBeauty = face;
  return FACE_BEAUTY_VALUES.some(value => own[value] !== undefined);
}

/** Whether what a face has of its own on the reshape layer holds values; eyes of 0 alone are its glasses, not values of its own. */
function holdsShape(face: FaceShape | undefined): boolean {
  return face !== undefined && ((face.eyes !== undefined && face.eyes !== 0) || face.face_slim !== undefined || face.chin !== undefined);
}

/** Whether a face has values of its own (this face on its own), on either layer. */
export function ownOf(beauty: BeautyContent | undefined, reshape: ReshapeContent | undefined, face: string): boolean {
  return holdsBeauty(faceBeautyOf(beauty, face)) || holdsShape(faceShapeOf(reshape, face));
}

/** Whether a face is turned off: on the beauty layer where the version has one, else on its reshape layer. */
export function offOf(beauty: BeautyContent | undefined, reshape: ReshapeContent | undefined, face: string): boolean {
  if (beauty !== undefined) return faceBeautyOf(beauty, face)?.off === true;
  return faceShapeOf(reshape, face)?.off === true;
}

/** Whether a face wears glasses: its own eyes of the reshape layer are 0, so that they are not made larger (spec §13.4.1). */
export function glassesOf(reshape: ReshapeContent | undefined, face: string): boolean {
  return faceShapeOf(reshape, face)?.eyes === 0;
}

/** What a face has of its own on a beauty layer as the engine writes it: none where it is left with nothing. */
function writtenBeautyFace(face: FaceBeauty): FaceBeauty | null {
  const kept: FaceBeauty = { face: face.face };
  if (face.off === true) kept.off = true;
  for (const value of FACE_BEAUTY_VALUES) if (face[value] !== undefined) kept[value] = face[value];
  return Object.keys(kept).length === 1 ? null : kept;
}

/** What a face has of its own on a reshape layer as the engine writes it: none where it is left with nothing. */
function writtenShapeFace(face: FaceShape): FaceShape | null {
  const kept: FaceShape = { face: face.face };
  if (face.off === true) kept.off = true;
  if (face.eyes !== undefined) kept.eyes = face.eyes;
  if (face.face_slim !== undefined) kept.face_slim = face.face_slim;
  if (face.chin !== undefined) kept.chin = face.chin;
  return Object.keys(kept).length === 1 ? null : kept;
}

/** `list` with the entry of `face` put in place of the one it had (`made`: none takes it away), or added at the end. */
function replacedFace<T extends { face: string }>(list: readonly T[], face: string, made: T | null): T[] {
  const at = list.findIndex(each => each.face === face);
  if (at < 0) return made === null ? [...list] : [...list, made];
  return made === null ? list.filter((_, place) => place !== at) : list.map((each, place) => (place === at ? made : each));
}

/** A beauty layer's content with what face `face` has of its own changed by `change` (made where it has nothing yet). */
function withBeautyFace(content: BeautyContent, face: string, change: (old: FaceBeauty) => FaceBeauty): BeautyContent {
  const list = content.faces ?? [];
  return { ...content, faces: replacedFace(list, face, writtenBeautyFace(change(faceBeautyOf(content, face) ?? { face }))) };
}

/** A reshape layer's content with what face `face` has of its own changed by `change`. */
function withShapeFace(content: ReshapeContent, face: string, change: (old: FaceShape) => FaceShape): ReshapeContent {
  const list = content.faces ?? [];
  return { ...content, faces: replacedFace(list, face, writtenShapeFace(change(faceShapeOf(content, face) ?? { face }))) };
}

/**
 * A beauty layer's content with the slider of `row` at `value`: the value of face `face` where that face has values of its own and
 * the row is one that a face has; else the layer's, the item then set by hand (`edited`), so that a change of the style or of the
 * strength keeps it.
 */
export function beautyWith(content: BeautyContent, row: BeautyRow, value: number, face: string | null): BeautyContent {
  const own = row.own;
  if (face !== null && own !== null && holdsBeauty(faceBeautyOf(content, face))) {
    return withBeautyFace(content, face, (old) => {
      const made = { ...old };
      made[own] = value;
      return made;
    });
  }
  const made: BeautyContent = { ...content, edited: withEdited(content.edited, row.value) };
  made[row.value] = value;
  return made;
}

/** The person whose body and legs are reshaped, of the people of an analysis: the one named, else the largest. */
export function personOf(people: readonly AnalysedPerson[], person: string | undefined): AnalysedPerson | undefined {
  return people.find(each => each.id === person) ?? people[0];
}

/**
 * A reshape layer's content with the person whose body and legs it reshapes and the band of that person's legs, from the people of
 * `photo.analysis` (the person named, else the largest), as whoever sets the legs or the person writes them (spec §3.4); no band where
 * that person's legs are not found; as it is where the analysis has no one.
 */
export function withPerson(content: ReshapeContent, person: string | undefined, people: readonly AnalysedPerson[]): ReshapeContent {
  const found = personOf(people, person);
  if (found === undefined) return content;
  const { band: _band, ...rest } = content;
  return found.band === undefined ? { ...rest, person: found.id } : { ...rest, person: found.id, band: [found.band[0], found.band[1]] };
}

/**
 * A reshape layer's content with the slider of `row` at `value`: of face `face` where that face has values of its own and the row
 * is one that a face has (the face's eyes, slimming and chin), else of the layer, set by hand; the legs with the person and the band
 * of `people` written along.
 */
export function reshapeWith(
  content: ReshapeContent, row: ReshapeRow, value: number, face: string | null, people: readonly AnalysedPerson[],
): ReshapeContent {
  const own = row.own;
  if (face !== null && own !== null && holdsShape(faceShapeOf(content, face))) {
    return withShapeFace(content, face, (old) => {
      const made = { ...old };
      made[own] = value;
      return made;
    });
  }
  const made: ReshapeContent = { ...content, edited: withEdited(content.edited, row.value) };
  made[row.value] = value;
  return row.value === 'legs' ? withPerson(made, made.person, people) : made;
}

/** What a slider of the tab reads: the share that it is at, of face `face` where it shows that face's own values. */
export function sliderValue(look: PhotoLook | undefined, slider: SliderId, face: string | null): number {
  if (slider === 'strength') return styleOf(look)?.strength ?? 1;
  const row = rowOf(slider);
  if (row === undefined) return 0;
  if (row.layer === 'beauty') {
    const content = beautyOf(look)?.content;
    if (content === undefined) return emptyBeauty()[row.value];
    const own = face === null || row.own === null ? undefined : faceBeautyOf(content, face);
    const mine = own !== undefined && holdsBeauty(own) && row.own !== null ? own[row.own] : undefined;
    return mine ?? content[row.value];
  }
  const content = reshapeOf(look)?.content;
  if (content === undefined) return 0;
  const own = face === null || row.own === null ? undefined : faceShapeOf(content, face);
  const mine = own !== undefined && holdsShape(own) && row.own !== null ? own[row.own] : undefined;
  return mine ?? content[row.value];
}

/** The names of the layers that the tab makes, in the page's language. */
export interface LayerNames { beauty: string; reshape: string }

/** What a slider of the tab is moved with: the face shown on its own, the people of the analysis, and the names of new layers. */
export interface SliderContext { face: string | null; people: readonly AnalysedPerson[]; names: LayerNames }

/**
 * What a slider sends at `value` (a share): the operations of one transaction of its gesture, `set_layer` of the layer that it sets
 * (of both layers of a style for the strength); or, where the version has no such layer yet, the `add_layer` that makes it with that
 * value, sent once as the slider is let go (`added`). None where it can set nothing: no layer of a style for the strength, or the
 * layer locked.
 */
export function sliderSent(photo: string, look: PhotoLook | undefined, slider: SliderId, value: number, given: SliderContext): { ops: Op[]; added: boolean } | null {
  if (slider === 'strength') {
    const ops = strengthOps(photo, look, value);
    return ops.length === 0 ? null : { ops, added: false };
  }
  const row = rowOf(slider);
  if (row === undefined) return null;
  if (row.layer === 'beauty') {
    const found = beautyOf(look);
    if (found === null) {
      return { ops: [addLayer(photo, { id: '', name: given.names.beauty, content: beautyWith(emptyBeauty(), row, value, null) })], added: true };
    }
    if (locked(found)) return null;
    return { ops: [setLayer(photo, found.layer.id, { content: sentBeauty(beautyWith(found.content, row, value, given.face)) })], added: false };
  }
  const found = reshapeOf(look);
  if (found === null) {
    const content = reshapeWith(emptyReshape(), row, value, null, given.people);
    return { ops: [addLayer(photo, { id: '', name: given.names.reshape, content })], added: true };
  }
  if (locked(found)) return null;
  const content = sentReshape(reshapeWith(found.content, row, value, given.face, given.people));
  return { ops: [setLayer(photo, found.layer.id, { content })], added: false };
}

/** What puts back what a slider changes, as a gesture that is cancelled does: `set_layer` of each layer that it sets, as it is. */
export function restoreOps(photo: string, look: PhotoLook | undefined, slider: SliderId): Op[] {
  const of = slider === 'strength' ? null : rowOf(slider)?.layer ?? null;
  const beauty = beautyOf(look);
  const reshape = reshapeOf(look);
  const ops: Op[] = [];
  if (beauty !== null && !locked(beauty) && of !== 'reshape') ops.push(setLayer(photo, beauty.layer.id, { content: sentBeauty(beauty.content) }));
  if (reshape !== null && !locked(reshape) && of !== 'beauty') ops.push(setLayer(photo, reshape.layer.id, { content: sentReshape(reshape.content) }));
  return ops;
}

/**
 * What the strength slider sends at `strength`: `set_layer` of each layer of a style that is not locked, restyled at that strength
 * by its own style, the items set by hand kept (spec §13.6 item 1).
 */
export function strengthOps(photo: string, look: PhotoLook | undefined, strength: number): Op[] {
  const ops: Op[] = [];
  const beauty = beautyOf(look);
  if (beauty !== null && beauty.content.style !== undefined && !locked(beauty)) {
    ops.push(setLayer(photo, beauty.layer.id, { content: sentBeauty(restyledBeauty(beauty.content, beauty.content.style, strength)) }));
  }
  const reshape = reshapeOf(look);
  if (reshape !== null && reshape.content.style !== undefined && !locked(reshape)) {
    ops.push(setLayer(photo, reshape.layer.id, { content: sentReshape(restyledReshape(reshape.content, reshape.content.style, strength)) }));
  }
  return ops;
}

/** The beauty layer set by `change` (`set_layer`), or one added of `change` done to a layer of nothing; none where it is locked. */
function beautyOps(photo: string, look: PhotoLook | undefined, name: string, change: (content: BeautyContent) => BeautyContent): Op[] {
  const found = beautyOf(look);
  if (found === null) return [addLayer(photo, { id: '', name, content: change(emptyBeauty()) })];
  return locked(found) ? [] : [setLayer(photo, found.layer.id, { content: sentBeauty(change(found.content)) })];
}

/** The reshape layer set by `change`; none where the version has none, or it is locked. */
function reshapeOps(photo: string, look: PhotoLook | undefined, change: (content: ReshapeContent) => ReshapeContent): Op[] {
  const found = reshapeOf(look);
  return found === null || locked(found) ? [] : [setLayer(photo, found.layer.id, { content: sentReshape(change(found.content)) })];
}

/** Which blemishes the beauty layer heals (set by hand), the layer made where there is none. */
export function blemishesOps(photo: string, look: PhotoLook | undefined, blemishes: Blemishes, name: string): Op[] {
  return beautyOps(photo, look, name, content => ({ ...content, blemishes, edited: withEdited(content.edited, 'blemishes') }));
}

/** Whether the beauty layer heals moles too. */
export function molesOps(photo: string, look: PhotoLook | undefined, moles: boolean, name: string): Op[] {
  return beautyOps(photo, look, name, content => ({ ...content, moles }));
}

/** The background protection of the reshape layer's body, 1 or 2. */
export function protectOps(photo: string, look: PhotoLook | undefined, protect: 1 | 2): Op[] {
  return reshapeOps(photo, look, content => ({ ...content, protect }));
}

/** Whether the reshape layer reshapes every face, not only the subjects. */
export function allFacesOps(photo: string, look: PhotoLook | undefined, all: boolean): Op[] {
  return reshapeOps(photo, look, content => ({ ...content, all_faces: all }));
}

/** The person whose body and legs the reshape layer reshapes, with the band of that person's legs written along. */
export function personOps(photo: string, look: PhotoLook | undefined, person: string, people: readonly AnalysedPerson[]): Op[] {
  return reshapeOps(photo, look, content => withPerson(content, person, people));
}

/** Face `face` turned off, or on again, on each layer of the two that the version has. */
export function faceOffOps(photo: string, look: PhotoLook | undefined, face: string, off: boolean): Op[] {
  const beauty = beautyOf(look);
  const ops = beauty === null ? [] : beautyOps(photo, look, '', content => withBeautyFace(content, face, old => ({ ...old, off })));
  return [...ops, ...reshapeOps(photo, look, content => withShapeFace(content, face, old => ({ ...old, off })))];
}

/**
 * Face `face` given values of its own (this face on its own), from those of the layers as they are, so that nothing changes until
 * they are moved; or none of its own again, whether it is off and its glasses kept.
 */
export function faceOwnOps(photo: string, look: PhotoLook | undefined, face: string, own: boolean): Op[] {
  const beauty = beautyOf(look);
  const ops = beauty === null ? [] : beautyOps(photo, look, '', content => withBeautyFace(content, face, old => (own
    ? { ...old, smoothing: content.smoothing, brighten: content.brighten, eyes: content.eyes, teeth: content.teeth }
    : { face: old.face, off: old.off })));
  return [...ops, ...reshapeOps(photo, look, content => withShapeFace(content, face, old => (own
    ? { ...old, eyes: old.eyes === 0 ? 0 : content.eyes, face_slim: content.face, chin: content.chin }
    : { face: old.face, off: old.off, eyes: old.eyes === 0 ? 0 : undefined })))];
}

/** Face `face` said to wear glasses (its eyes not made larger), or not: its own eyes back to the layer's where it is on its own. */
export function faceGlassesOps(photo: string, look: PhotoLook | undefined, face: string, glasses: boolean): Op[] {
  return reshapeOps(photo, look, content => withShapeFace(content, face, old => (glasses
    ? { ...old, eyes: 0 }
    : { ...old, eyes: holdsShape({ ...old, eyes: undefined }) ? content.eyes : undefined })));
}

/** What Reset takes away: the beauty layer and the reshape layer of the version, those that are not locked. */
export function resetOps(photo: string, look: PhotoLook | undefined): Op[] {
  return [beautyOf(look), reshapeOf(look)].flatMap(found => (found === null || locked(found) ? [] : [removeLayer(photo, found.layer.id)]));
}

/** The number by which a face is named, `f1` the widest: that of its id, else its place in the list from 1. */
export function faceNumber(face: string, at: number): number {
  const number = /^f(\d+)$/.exec(face)?.[1];
  return number === undefined ? at + 1 : Number(number);
}

/** What the thumbnails of the faces are cut from: the photo's thumbnail (`picture`), of a photo `output` pixels large as it is framed. */
export interface FaceSource { output: { width: number; height: number }; picture: { src: string; width: number; height: number } }

/** How much larger than a face its thumbnail shows, each way. */
export const FACE_MARGIN = 1.3;

/**
 * How the thumbnail of a face is cut from the photo's, in a square box `box` pixels wide: the photo's thumbnail made `width` ×
 * `height` and placed at `x`, `y` in the box (which shows only what is within it), so that the face (its rectangle `rect` in output
 * pixels, with a margin) fills the box at its middle. None where the sizes say nothing.
 */
export function faceCrop(rect: OutputRect, source: FaceSource, box: number): { width: number; height: number; x: number; y: number } | null {
  const { output, picture } = source;
  const [x, y, width, height] = rect;
  if (!(output.width > 0 && output.height > 0 && picture.width > 0 && picture.height > 0 && width > 0 && height > 0 && box > 0)) return null;
  const across = picture.width / output.width;
  const down = picture.height / output.height;
  const side = Math.max(width * across, height * down) * FACE_MARGIN;
  const scale = box / side;
  const middle = [(x + width / 2) * across, (y + height / 2) * down];
  return { width: picture.width * scale, height: picture.height * scale, x: (side / 2 - middle[0]) * scale, y: (side / 2 - middle[1]) * scale };
}
