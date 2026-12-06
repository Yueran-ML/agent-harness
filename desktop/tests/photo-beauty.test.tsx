// @vitest-environment jsdom
/**
 * The beauty of a photo on the Photo page (spec of 2026-11-27 §13.6, BE3 and BE4): the Beauty tab, which asks for one-click beauty,
 * restyles both layers by the strength in one gesture keeping what was set by hand, sets each item of the beauty layer and each
 * deformation of the reshape layer in a gesture marking it set by hand (the legs with the band of the person's legs, a face's own
 * values where it is on its own), adds the layer that an item needs where there is none, lists the faces of the analysis with
 * thumbnails cut from the photo's, turns them off, on their own or into glasses, binds the faces tool for Show mesh and the brush
 * in black on a layer's mask for Erase, detects the faces again and resets; the rules it works from (`photo/beauty/beauty.ts`);
 * the mark of a deformed photo on its card; and Mark as retouched of the export dialog, sent as `retouched_flag`.
 *
 * Every number that the tests hold is worked out from the table of §13.6 (halves of values of the table are exact in binary), none
 * is a guessed bound; the thumbnails of faces are held to their place with `toBeCloseTo`.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import type { PhotoExportAsked } from '../src/bridge';
import { en } from '../src/messages/en';
import { newPhoto, type Op, type Photo, type PhotoLayer, type PhotoLook } from '../src/studio/engine';
import type { PhotoAnalysis, PhotoToolState } from '../src/studio/photoEngine';
import {
  deformed, faceCrop, faceNumber, restyledBeauty, restyledReshape, sliderSent, styledBeauty, styledReshape, styledValue, BEAUTY_ROWS,
  type BeautyContent, type ReshapeContent,
} from '../src/studio/photo/beauty/beauty';
import { BeautyTab, FACE_SOURCE_HEIGHT, type BeautyTabProps } from '../src/studio/photo/beauty/BeautyTab';
import { ExportDialog } from '../src/studio/photo/ExportDialog';
import { defaultChoices, exportAsked, keepChoices, keptChoices, PhotoExports } from '../src/studio/photo/exports';
import type { PhotoJobs } from '../src/studio/photo/jobs/useJobs';
import { PhotoCard } from '../src/studio/photo/PhotoCard';
import type { PhotoThumbnails } from '../src/studio/photo/PhotoPicture';
import type { PhotoTool } from '../src/studio/photo/tools/usePhotoTool';
import { likeABrowser } from './mounted';

const all = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const found = all(name);
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const face = (id: string) => document.querySelector<HTMLElement>(`[data-test="beauty-face"][data-face="${id}"]`)!;
const inFace = (id: string, name: string) => face(id).querySelector<HTMLElement>(`[data-test="${name}"]`)!;
const settle = () => act(async () => { for (let i = 0; i < 40; i++) await Promise.resolve(); });
beforeEach(() => {
  likeABrowser();
  localStorage.clear();
  vi.stubGlobal('PointerEvent', MouseEvent);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); localStorage.clear(); });

/** A hash of the pixel store: 64 of one hexadecimal digit. */
const HASH = (digit: string) => digit.repeat(64);
const GRADE: PhotoLayer = { id: 'grade', content: { kind: 'grade' } };
/** The beauty layer of Natural at full strength, its smoothing set by hand to 50. */
const BEAUTY_CONTENT: BeautyContent = {
  kind: 'beauty', analysis: HASH('a'), style: 'natural', strength: 1, smoothing: 0.5, texture: 1, brighten: 0.15, eyes: 0.25, teeth: 0.3,
  blemishes: 'red', edited: ['smoothing'],
};
const BEAUTY: PhotoLayer = { id: 'y2', name: 'Beauty', content: BEAUTY_CONTENT };
/** The reshape layer of Natural at full strength: the eyes and the face 20. */
const RESHAPE_CONTENT: ReshapeContent = {
  kind: 'reshape', analysis: HASH('a'), style: 'natural', strength: 1, eyes: 0.2, face: 0.2, chin: 0, body: 0, legs: 0,
};
const RESHAPE: PhotoLayer = { id: 'y3', content: RESHAPE_CONTENT };
const LIQUIFY: PhotoLayer = { id: 'y4', content: { kind: 'liquify', field: HASH('c') } };
/** What the tab sends of the layers as they are: their contents without the analysis. */
const { analysis: _beautyAnalysis, ...BEAUTY_SENT } = BEAUTY_CONTENT;
const { analysis: _reshapeAnalysis, ...RESHAPE_SENT } = RESHAPE_CONTENT;

/** Photo `p1` whose current version has `layers`. */
function photoWith(layers: PhotoLayer[]): Photo {
  const made = { ...newPhoto('m1'), id: 'p1' };
  return { ...made, versions: [{ ...made.versions[0], ...(layers.length === 0 ? {} : { layers }) }] };
}
/** A version of `layers`. */
const lookOf = (layers: PhotoLayer[]): PhotoLook => photoWith(layers).versions[0];

/** The analysis of `p1`: two faces, the widest first, and two people, each with the band of its legs, in output pixels of a photo of 600 × 400. */
const ANALYSIS: PhotoAnalysis = {
  photo: 'p1', analysed: true,
  faces: [
    { id: 'f1', rect: [100, 50, 120, 150], width: 120, score: 0.98, subject: true, yaw: 0, pitch: 0, roll: 0 },
    { id: 'f2', rect: [400, 80, 60, 75], width: 60, score: 0.9, subject: true, yaw: 5, pitch: 0, roll: 0 },
  ],
  people: [{ id: 'b1', rect: [80, 30, 200, 360], score: 0.9, band: [210, 380] }, { id: 'b2', rect: [380, 60, 100, 300], score: 0.8, band: [200, 340] }],
  reshape: { bent: 0, legs_faces: 0 },
};

/**
 * The Beauty tab of `photo`, on an engine that answers `photo.analysis` with `analysis` (refused where it is none), shows the photo
 * framed at 600 × 400, draws its thumbnail 384 × 256 and applies every transaction; the tab's operations go to `onApply`, its jobs
 * to the page's `start`, its tool to the page's `pick`, and the layer that it chooses to `onLayer` (none where `onLayer` is false).
 */
function mountTab(photo: Photo | null, given: { analysis?: PhotoAnalysis | null; onLayer?: boolean } = {}) {
  const analysis = given.analysis === undefined ? ANALYSIS : given.analysis;
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>) => {
    if (method === 'photo.analysis') {
      return analysis === null ? { ok: false, error: { code: -32601, message: 'not built yet', data: { reason: 'not_yet' } } } : { ok: true, result: analysis };
    }
    if (method === 'viewer.photo') return { ok: true, result: { monitor: 'timeline', photo: 'p1', version: 0, width: 600, height: 400, scale: 1 } };
    if (method === 'photo.thumbnail') return { ok: true, result: { thumbnails: [{ photo: 'p1', version: 0, width: 384, height: 256, png: 'AAAA' }] } };
    if (method === 'transaction.apply') return { ok: true, result: { revision: 5, done: [], names: {}, next_id: 30, clamped: [] } };
    return { ok: true, result: {} };
  });
  const bridge = { call, onEvent: () => () => {} } as unknown as BeautyTabProps['bridge'];
  const onApply = vi.fn(async (_ops: Op[]) => true);
  const onProblem = vi.fn();
  const onLayer = vi.fn();
  const pick = vi.fn();
  const start = vi.fn(async () => 'pj7');
  const jobs = { jobs: [], start, adopt: vi.fn(), cancel: vi.fn(), dismiss: vi.fn() } as unknown as PhotoJobs;
  const toolOf = (more: Partial<PhotoTool>) => ({ pick, available: true, chosen: null, state: null, ...more }) as unknown as PhotoTool;
  const tree = (shown: Photo | null, more: { tool?: Partial<PhotoTool>; layer?: string | null }) => <Words.Provider value={en}>
    <BeautyTab bridge={bridge} session={1} revision={4} photo={shown} look={shown === null ? null : JSON.stringify(shown.versions)}
      onApply={onApply} onProblem={onProblem} tool={toolOf(more.tool ?? {})} jobs={jobs} layer={more.layer ?? null}
      {...(given.onLayer === false ? {} : { onLayer })} />
  </Words.Provider>;
  const view = render(tree(photo, {}));
  const calledWith = (method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params);
  return {
    ...view, call, calledWith, onApply, onProblem, onLayer, pick, start,
    /** The tab shown again, of another photo, tool or layer chosen. */
    show: (shown: Photo | null, more: { tool?: Partial<PhotoTool>; layer?: string | null } = {}) => act(() => { view.rerender(tree(shown, more)); }),
  };
}

/** Drag the slider `name` through `values` (of 0 to 100), one press to one let go. */
async function drag(name: string, ...values: number[]) {
  const slider = one(`beauty-slider-${name}`) as HTMLInputElement;
  fireEvent.pointerDown(slider);
  for (const value of values) {
    fireEvent.change(slider, { target: { value: String(value) } });
    await settle();
  }
  fireEvent.pointerUp(slider);
  await settle();
}

type Sent = { ops: Op[]; gesture: { id: string; end?: boolean }; revision: number };

describe('the rules of the Beauty tab', () => {
  it('give each item of a style the value of the table at a strength, the texture unscaled, within the caps', () => {
    expect(styledBeauty('natural', 1)).toEqual({
      kind: 'beauty', style: 'natural', strength: 1, smoothing: 0.35, texture: 1, brighten: 0.15, eyes: 0.25, teeth: 0.3, blemishes: 'red',
    });
    expect(styledBeauty('refined', 0.5)).toEqual({
      kind: 'beauty', style: 'refined', strength: 0.5, smoothing: 0.3, texture: 0.9, brighten: 0.15, eyes: 0.225, teeth: 0.25,
      blemishes: 'red_and_dark',
    });
    expect(styledReshape('refined', 0.5)).toEqual({ kind: 'reshape', style: 'refined', strength: 0.5, eyes: 0.2, face: 0.2, chin: 0, body: 0, legs: 0 });
    // A strength above what a style gives is held to the cap: smoothing never beyond 85.
    expect(styledValue(BEAUTY_ROWS[0], 'refined', 2)).toBe(0.85);
  });

  it('keep the items set by hand when the strength or the style changes, and every item where there is no style', () => {
    expect(restyledBeauty(BEAUTY_CONTENT, 'natural', 0.5)).toEqual({
      ...BEAUTY_CONTENT, strength: 0.5, smoothing: 0.5, brighten: 0.075, eyes: 0.125, teeth: 0.15,
    });
    expect(restyledBeauty(BEAUTY_CONTENT, 'refined', 1)).toEqual({
      ...BEAUTY_CONTENT, style: 'refined', smoothing: 0.5, texture: 0.9, brighten: 0.3, eyes: 0.45, teeth: 0.5, blemishes: 'red_and_dark',
    });
    const { style: _style, ...unstyled } = BEAUTY_CONTENT;
    expect(restyledBeauty(unstyled, undefined, 0.5)).toEqual({ ...unstyled, strength: 0.5 });
    expect(restyledReshape({ ...RESHAPE_CONTENT, face: 0.7, edited: ['face'] }, 'natural', 0.5)).toEqual({
      ...RESHAPE_CONTENT, strength: 0.5, eyes: 0.1, face: 0.7, edited: ['face'],
    });
  });

  it('say a version is deformed where it shows a reshape or a liquify layer', () => {
    expect(deformed(lookOf([]))).toBe(false);
    expect(deformed(lookOf([BEAUTY, GRADE]))).toBe(false);
    expect(deformed(lookOf([BEAUTY, RESHAPE, GRADE]))).toBe(true);
    expect(deformed(lookOf([BEAUTY, { ...RESHAPE, visible: false }, GRADE]))).toBe(false);
    expect(deformed(lookOf([LIQUIFY, GRADE]))).toBe(true);
    expect(deformed(undefined)).toBe(false);
  });

  it('add the layer that an item needs where the version has none, and set nothing of a locked layer', () => {
    const names = { beauty: 'Beauty', reshape: 'Reshape' };
    expect(sliderSent('p1', lookOf([]), 'reshape-legs', 0.5, { face: null, people: ANALYSIS.people, names })).toEqual({
      added: true,
      ops: [{ op: 'add_layer', photo: 'p1', layer: { id: '', name: 'Reshape', content: {
        kind: 'reshape', eyes: 0, face: 0, chin: 0, body: 0, legs: 0.5, edited: ['legs'], person: 'b1', band: [210, 380],
      } } }],
    });
    expect(sliderSent('p1', lookOf([{ ...BEAUTY, locked: true }, GRADE]), 'beauty-teeth', 0.5, { face: null, people: [], names })).toBeNull();
    // The strength sets only layers of a style.
    expect(sliderSent('p1', lookOf([{ id: 'y5', content: { kind: 'beauty', smoothing: 0.2, texture: 1, brighten: 0, eyes: 0, teeth: 0, blemishes: 'off' } }, GRADE]),
      'strength', 0.5, { face: null, people: [], names })).toBeNull();
  });

  it('cut the thumbnail of a face from the photo\'s, the face at the middle of its box', () => {
    // The thumbnail is 0.64 of the photo; the face, 120 × 150 at (100, 50), is 96 high in it, its box 1.3 times that.
    const crop = faceCrop([100, 50, 120, 150], { output: { width: 600, height: 400 }, picture: { src: 'x', width: 384, height: 256 } }, 40)!;
    const scale = 40 / (150 * 0.64 * 1.3);
    expect(crop.width).toBeCloseTo(384 * scale, 6);
    expect(crop.height).toBeCloseTo(256 * scale, 6);
    expect(crop.x).toBeCloseTo((150 * 0.64 * 1.3 / 2 - 160 * 0.64) * scale, 6);
    expect(crop.y).toBeCloseTo((150 * 0.64 * 1.3 / 2 - 125 * 0.64) * scale, 6);
    expect(faceCrop([0, 0, 0, 10], { output: { width: 600, height: 400 }, picture: { src: 'x', width: 384, height: 256 } }, 40)).toBeNull();
    expect(faceNumber('f3', 0)).toBe(3);
    expect(faceNumber('face', 4)).toBe(5);
  });
});

describe('the Beauty tab', () => {
  it('asks for one-click beauty of the style chosen with its face reshaped, at the strength of the style there is', async () => {
    const tab = mountTab(photoWith([]));
    await settle();
    fireEvent.click(one('beauty-style-natural'));
    expect(tab.start).toHaveBeenLastCalledWith('p1', { kind: 'beauty', style: 'natural', deform: true }, { name: 'Beauty' });
    tab.show(photoWith([{ ...BEAUTY, content: { ...BEAUTY_CONTENT, strength: 0.6 } }, GRADE]));
    expect(one('beauty-style-natural').getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(one('beauty-style-refined'));
    expect(tab.start).toHaveBeenLastCalledWith('p1', { kind: 'beauty', style: 'refined', deform: true, strength: 0.6 }, { name: 'Beauty' });
  });

  it('restyles both layers by the strength in one gesture of set_layer, keeping what was set by hand and naming no analysis', async () => {
    const tab = mountTab(photoWith([BEAUTY, RESHAPE, GRADE]));
    await settle();
    expect(one('beauty-value-strength').textContent).toBe('100');
    await drag('strength', 80, 50);
    const sent = tab.calledWith('transaction.apply') as Sent[];
    expect(sent.length).toBeGreaterThanOrEqual(2);
    expect(new Set(sent.map(each => each.gesture.id)).size).toBe(1);
    expect(sent.at(-1)).toEqual({ revision: 4, gesture: { id: sent[0].gesture.id, end: true }, ops: [
      { op: 'set_layer', photo: 'p1', layer: 'y2', content: { ...BEAUTY_SENT, strength: 0.5, smoothing: 0.5, brighten: 0.075, eyes: 0.125, teeth: 0.15 } },
      { op: 'set_layer', photo: 'p1', layer: 'y3', content: { ...RESHAPE_SENT, strength: 0.5, eyes: 0.1, face: 0.1 } },
    ] });
    expect(one('beauty-value-strength').textContent).toBe('50');
    expect(tab.onApply).not.toHaveBeenCalled();
  });

  it('sets a deformation on the reshape layer in a gesture and marks it set by hand, the deformations marked as such', async () => {
    const tab = mountTab(photoWith([BEAUTY, RESHAPE, GRADE]));
    await settle();
    expect(all('beauty-deformation-mark')).toHaveLength(5);
    expect(one('beauty-reshape-face').querySelector('[data-test="beauty-deformation-mark"]')!.textContent).toBe('Deformation');
    expect(one('beauty-beauty-smoothing').querySelector('[data-test="beauty-deformation-mark"]')).toBeNull();
    await drag('reshape-face', 30);
    const sent = tab.calledWith('transaction.apply') as Sent[];
    expect(sent.at(-1)!.ops).toEqual([{ op: 'set_layer', photo: 'p1', layer: 'y3', content: { ...RESHAPE_SENT, face: 0.3, edited: ['face'] } }]);
    expect(sent.at(-1)!.gesture.end).toBe(true);
  });

  it('puts a slider back to its default by a double click on its name, one step, and leaves one that is at it already', async () => {
    const tab = mountTab(photoWith([BEAUTY, RESHAPE, GRADE]));
    await settle();
    const name = (slider: string) => one(`beauty-${slider}`).querySelector('label')!;
    fireEvent.doubleClick(name('reshape-face'));
    expect(tab.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y3', content: { ...RESHAPE_SENT, face: 0, edited: ['face'] } }]);
    // The texture is all kept and the strength full: both are at their defaults.
    fireEvent.doubleClick(name('beauty-texture'));
    fireEvent.doubleClick(name('strength'));
    expect(tab.onApply).toHaveBeenCalledTimes(1);
    fireEvent.doubleClick(name('beauty-smoothing'));
    expect(tab.onApply).toHaveBeenCalledTimes(2);
    expect(tab.onApply.mock.calls[1][0]).toMatchObject([{ op: 'set_layer', photo: 'p1', layer: 'y2', content: { smoothing: 0 } }]);
    expect(tab.calledWith('transaction.apply')).toEqual([]);
  });

  it('holds the items of the faces still where no face is found, and not the body', async () => {
    mountTab(photoWith([BEAUTY, RESHAPE, GRADE]), { analysis: { ...ANALYSIS, faces: [] } });
    await settle();
    for (const slider of ['beauty-smoothing', 'beauty-texture', 'beauty-brighten', 'beauty-eyes', 'beauty-teeth', 'reshape-eyes', 'reshape-face', 'reshape-chin']) {
      expect((one(`beauty-slider-${slider}`) as HTMLInputElement).disabled, slider).toBe(true);
    }
    expect((one('beauty-slider-reshape-body') as HTMLInputElement).disabled).toBe(false);
    // A name double-clicked of one held still puts nothing back.
    fireEvent.doubleClick(one('beauty-reshape-face').querySelector('label')!);
    expect(one('beauty-value-reshape-face').textContent).toBe('20');
  });

  it('writes the band and the person of the largest person with the legs, and the band of the person chosen with that person', async () => {
    const tab = mountTab(photoWith([BEAUTY, RESHAPE, GRADE]));
    await settle();
    await drag('reshape-legs', 40);
    const sent = tab.calledWith('transaction.apply') as Sent[];
    expect(sent.at(-1)!.ops).toEqual([{ op: 'set_layer', photo: 'p1', layer: 'y3', content: {
      ...RESHAPE_SENT, legs: 0.4, edited: ['legs'], person: 'b1', band: [210, 380],
    } }]);
    fireEvent.change(one('beauty-person'), { target: { value: 'b2' } });
    expect(tab.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y3', content: { ...RESHAPE_SENT, person: 'b2', band: [200, 340] } }]);
    // The protection of the background and every face are the reshape layer's too.
    fireEvent.change(one('beauty-protect'), { target: { value: '1' } });
    expect(tab.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y3', content: { ...RESHAPE_SENT, protect: 1 } }]);
    fireEvent.click(one('beauty-all-faces'));
    expect(tab.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y3', content: { ...RESHAPE_SENT, all_faces: true } }]);
  });

  it('says what the engine found of the body and the legs beside their sliders, and leaves the legs where no person\'s are found', async () => {
    mountTab(photoWith([BEAUTY, RESHAPE, GRADE]), { analysis: { ...ANALYSIS, reshape: { bent: 3, legs_faces: 1 } } });
    await settle();
    expect(one('beauty-hint-reshape-body').textContent).toBe(en.hint.studio.photoBeauty['The background bends near the body.']);
    expect(one('beauty-hint-reshape-legs').textContent).toBe(en.hint.studio.photoBeauty['Another person is stretched with the legs.']);
    cleanup();
    mountTab(photoWith([BEAUTY, RESHAPE, GRADE]), { analysis: { ...ANALYSIS, people: [{ id: 'b1', rect: [0, 0, 10, 10], score: 0.9 }] } });
    await settle();
    expect((one('beauty-slider-reshape-legs') as HTMLInputElement).disabled).toBe(true);
    expect(one('beauty-hint-reshape-legs').textContent).toBe(en.hint.studio.photoBeauty['The legs of a person are not found in this photo.']);
  });

  it('adds the beauty layer with an item dragged where the version has none, once, as the slider is let go', async () => {
    const tab = mountTab(photoWith([]));
    await settle();
    await drag('beauty-smoothing', 20, 40);
    expect(tab.calledWith('transaction.apply')).toEqual([]);
    expect(tab.onApply).toHaveBeenCalledTimes(1);
    expect(tab.onApply).toHaveBeenLastCalledWith([{ op: 'add_layer', photo: 'p1', layer: { id: '', name: 'Beauty', content: {
      kind: 'beauty', smoothing: 0.4, texture: 1, brighten: 0, eyes: 0, teeth: 0, blemishes: 'off', edited: ['smoothing'],
    } } }]);
    // A press let go without a move adds nothing.
    fireEvent.pointerDown(one('beauty-slider-beauty-teeth'));
    fireEvent.pointerUp(one('beauty-slider-beauty-teeth'));
    await settle();
    expect(tab.onApply).toHaveBeenCalledTimes(1);
  });

  it('heals the blemishes chosen and the moles, and finds the blemishes with the job of the beauty layer', async () => {
    const tab = mountTab(photoWith([BEAUTY, RESHAPE, GRADE]));
    await settle();
    fireEvent.change(one('beauty-blemishes'), { target: { value: 'red_and_dark' } });
    expect(tab.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y2', content: {
      ...BEAUTY_SENT, blemishes: 'red_and_dark', edited: ['smoothing', 'blemishes'],
    } }]);
    fireEvent.click(one('beauty-moles'));
    expect(tab.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y2', content: { ...BEAUTY_SENT, moles: true } }]);
    fireEvent.click(one('beauty-find-blemishes'));
    expect(tab.start).toHaveBeenLastCalledWith('p1', { kind: 'blemishes' }, { name: 'Beauty' });
  });

  it('lists the faces of the analysis with thumbnails cut from the photo\'s, and turns a face off, on its own or into glasses', async () => {
    const tab = mountTab(photoWith([BEAUTY, RESHAPE, GRADE]));
    await settle();
    await settle();
    expect(all('beauty-face').map(each => each.dataset.face)).toEqual(['f1', 'f2']);
    expect(all('beauty-face-name').map(each => each.textContent)).toEqual(['Face 1', 'Face 2']);
    expect(tab.calledWith('photo.thumbnail')).toEqual([{ photos: ['p1'], height: FACE_SOURCE_HEIGHT }]);
    expect(tab.calledWith('viewer.photo')).toEqual([{}]);
    expect(all('beauty-face-thumb').map(each => each.querySelector('img')?.getAttribute('src'))).toEqual([
      'data:image/png;base64,AAAA', 'data:image/png;base64,AAAA',
    ]);
    // Face 1 fills its box of 40: the thumbnail is 0.64 of the photo, the face 96 high in it with a margin of 1.3.
    expect(inFace('f1', 'beauty-face-thumb').querySelector('img')!.style.width).toBe(`${(384 * 40 / (96 * 1.3)).toFixed(2)}px`);
    fireEvent.click(inFace('f2', 'beauty-face-on'));
    expect(tab.onApply).toHaveBeenLastCalledWith([
      { op: 'set_layer', photo: 'p1', layer: 'y2', content: { ...BEAUTY_SENT, faces: [{ face: 'f2', off: true }] } },
      { op: 'set_layer', photo: 'p1', layer: 'y3', content: { ...RESHAPE_SENT, faces: [{ face: 'f2', off: true }] } },
    ]);
    fireEvent.click(inFace('f1', 'beauty-face-own'));
    expect(tab.onApply).toHaveBeenLastCalledWith([
      { op: 'set_layer', photo: 'p1', layer: 'y2', content: { ...BEAUTY_SENT, faces: [{ face: 'f1', smoothing: 0.5, brighten: 0.15, eyes: 0.25, teeth: 0.3 }] } },
      { op: 'set_layer', photo: 'p1', layer: 'y3', content: { ...RESHAPE_SENT, faces: [{ face: 'f1', eyes: 0.2, face_slim: 0.2, chin: 0 }] } },
    ]);
    fireEvent.click(inFace('f1', 'beauty-face-glasses'));
    expect(tab.onApply).toHaveBeenLastCalledWith([
      { op: 'set_layer', photo: 'p1', layer: 'y3', content: { ...RESHAPE_SENT, faces: [{ face: 'f1', eyes: 0 }] } },
    ]);
  });

  it('sets the own values of the face chosen where it is on its own, and the layer\'s where it is not', async () => {
    const own: PhotoLayer = { ...BEAUTY, content: { ...BEAUTY_CONTENT, faces: [{ face: 'f2', smoothing: 0.2, brighten: 0.1, eyes: 0.1, teeth: 0.1 }] } };
    const tab = mountTab(photoWith([own, RESHAPE, GRADE]));
    await settle();
    fireEvent.click(inFace('f2', 'beauty-face-pick'));
    expect(face('f2').dataset.chosen).toBe('true');
    expect(one('beauty-own').textContent).toBe('Face 2 · On its own');
    expect(one('beauty-value-beauty-smoothing').textContent).toBe('20');
    await drag('beauty-smoothing', 70);
    const { analysis: _analysis, ...ownSent } = own.content as BeautyContent;
    expect((tab.calledWith('transaction.apply') as Sent[]).at(-1)!.ops).toEqual([{ op: 'set_layer', photo: 'p1', layer: 'y2', content: {
      ...ownSent, faces: [{ face: 'f2', smoothing: 0.7, brighten: 0.1, eyes: 0.1, teeth: 0.1 }],
    } }]);
    // Face 1 has none of its own: its sliders are the layer's.
    fireEvent.click(inFace('f1', 'beauty-face-pick'));
    expect(all('beauty-own')).toEqual([]);
    expect(one('beauty-value-beauty-smoothing').textContent).toBe('50');
  });

  it('binds the faces tool to show the mesh, and chooses in the list the face clicked with it', async () => {
    const tab = mountTab(photoWith([BEAUTY, RESHAPE, GRADE]));
    await settle();
    fireEvent.click(one('beauty-show-mesh'));
    expect(tab.pick).toHaveBeenLastCalledWith('faces');
    const state: PhotoToolState = { binding: 3, photo: 'p1', kind: 'faces', phase: 'idle', face: 'f2' };
    tab.show(photoWith([BEAUTY, RESHAPE, GRADE]), { tool: { chosen: { kind: 'faces', options: {}, target: 'pixels' }, state } });
    expect(one('beauty-show-mesh').getAttribute('aria-pressed')).toBe('true');
    expect(face('f2').dataset.chosen).toBe('true');
    expect(face('f1').dataset.chosen).toBeUndefined();
    fireEvent.click(one('beauty-show-mesh'));
    expect(tab.pick).toHaveBeenLastCalledWith(null);
  });

  it('erases beauty and deformation with the page\'s brush in black on the mask of the beauty or the reshape layer', async () => {
    const tab = mountTab(photoWith([BEAUTY, RESHAPE, GRADE]));
    await settle();
    fireEvent.click(one('beauty-erase'));
    expect(tab.onLayer).toHaveBeenLastCalledWith('y2');
    expect(tab.pick).toHaveBeenLastCalledWith('brush', { target: 'mask', options: { colour: [0, 0, 0] } });
    fireEvent.click(one('beauty-erase-deformation'));
    expect(tab.onLayer).toHaveBeenLastCalledWith('y3');
    // While the brush paints the reshape layer's mask, its button is pressed, the tab says how, and a second press puts it away.
    tab.show(photoWith([BEAUTY, RESHAPE, GRADE]), { tool: { chosen: { kind: 'brush', options: {} as never, target: 'mask' } }, layer: 'y3' });
    expect(one('beauty-erase-deformation').getAttribute('aria-pressed')).toBe('true');
    expect(one('beauty-erase').getAttribute('aria-pressed')).toBe('false');
    expect(one('beauty-erasing').textContent).toBe(en.hint.studio.photoBeauty['Paint black on the photo to take this away there, and white to bring it back.']);
    fireEvent.click(one('beauty-erase-deformation'));
    expect(tab.pick).toHaveBeenLastCalledWith(null);
    cleanup();
    // An inspector that cannot choose a layer says to paint the mask from the Layers panel.
    mountTab(photoWith([BEAUTY, RESHAPE, GRADE]), { onLayer: false });
    await settle();
    expect((one('beauty-erase') as HTMLButtonElement).disabled).toBe(true);
    expect(one('beauty-erase').title).toBe(en.hint.studio.photoBeauty['Choose the layer in the Layers panel and paint its mask with black.']);
  });

  it('detects the faces again with the analysis forced, and resets by taking both layers away in one step', async () => {
    const tab = mountTab(photoWith([BEAUTY, RESHAPE, GRADE]));
    await settle();
    expect(one('beauty-detect').textContent).toBe('Detect faces again');
    fireEvent.click(one('beauty-detect'));
    expect(tab.start).toHaveBeenLastCalledWith('p1', { kind: 'analyze', force: true }, {});
    fireEvent.click(one('beauty-reset'));
    expect(one('beauty-reset-words').textContent).toBe(en.hint.studio.photoBeauty['Takes the beauty and reshape layers away from this version.']);
    fireEvent.click(one('beauty-reset-confirm'));
    expect(tab.onApply).toHaveBeenLastCalledWith([
      { op: 'remove_layer', photo: 'p1', layer: 'y2' }, { op: 'remove_layer', photo: 'p1', layer: 'y3' },
    ]);
  });

  it('takes no change of a locked layer and says so, and says when the faces are not detected yet', async () => {
    mountTab(photoWith([{ ...BEAUTY, locked: true }, RESHAPE, GRADE]), { analysis: { photo: 'p1', analysed: false, faces: [], people: [] } });
    await settle();
    expect(one('beauty-locked').textContent).toBe(en.hint.studio.photoBeauty['The beauty layer is locked.']);
    expect((one('beauty-slider-beauty-smoothing') as HTMLInputElement).disabled).toBe(true);
    // The faces are not detected yet: the items of the faces are held still too, the body is not.
    expect((one('beauty-slider-reshape-eyes') as HTMLInputElement).disabled).toBe(true);
    expect((one('beauty-slider-reshape-body') as HTMLInputElement).disabled).toBe(false);
    expect((one('beauty-style-natural') as HTMLButtonElement).disabled).toBe(true);
    expect(one('beauty-not-analysed').textContent).toBe(en.hint.studio.photoBeauty['The faces of this photo are not detected yet.']);
    expect(one('beauty-detect').textContent).toBe('Detect faces');
    expect(all('beauty-face')).toEqual([]);
  });

  it('says to choose a photo where there is none', () => {
    mountTab(null);
    expect(one('beauty-tab').textContent).toBe(en.hint.studio.photoPage.noPhoto);
  });
});

describe('the deformed mark of a photo', () => {
  const thumbnails = {
    keyOf: () => 'k', request: (photo: Photo) => ({ of: photo.id, key: 'k', load: () => new Promise<string>(() => {}) }),
  } as unknown as PhotoThumbnails;
  const card = (photo: Photo) => render(<Words.Provider value={en}><ul>
    <PhotoCard photo={photo} media={undefined} picture={undefined} thumbnails={thumbnails} chosen={false} current={false} session={1}
      dragged={() => []} onPick={() => {}} />
  </ul></Words.Provider>);

  it('is on the card of a photo whose current version shows a reshape or a liquify layer, and on no other', () => {
    card(photoWith([BEAUTY, RESHAPE, GRADE]));
    expect(one('photo-deformed').textContent).toBe('Deformed');
    expect(one('photo-deformed').title).toBe(en.hint.studio.photoBeauty['Its faces or its body are reshaped, or it is liquified.']);
    cleanup();
    card(photoWith([LIQUIFY, GRADE]));
    expect(all('photo-deformed')).toHaveLength(1);
    cleanup();
    card(photoWith([BEAUTY, { ...RESHAPE, visible: false }, GRADE]));
    expect(all('photo-deformed')).toEqual([]);
    cleanup();
    card(photoWith([]));
    expect(all('photo-deformed')).toEqual([]);
  });
});

describe('Mark as retouched', () => {
  /** The export dialog of photo `p1`, on a shell that starts every export it is asked for. */
  function dialog() {
    const exportPhotos = vi.fn(async (_asked: PhotoExportAsked) => ({ ok: true, result: { job: 'render-3' } }));
    const bridge = { call: vi.fn(async () => ({ ok: true, result: {} })), exportPhotos, reveal: vi.fn(async () => true), onEvent: () => () => {} };
    const photo = { ...newPhoto('m1'), id: 'p1' };
    render(<Words.Provider value={en}>
      <ExportDialog sets={{ chosen: [photo], album: [photo], inAlbum: false }} exports={new PhotoExports(bridge as never)} session={1} language="en"
        onClose={() => {}} />
    </Words.Provider>);
    return exportPhotos;
  }

  it('is off at first, kept with the other choices, and asked of photo.export only where it is ticked', () => {
    expect(defaultChoices().retouched_flag).toBe(false);
    expect(exportAsked(['p1'], defaultChoices(), 'en')).not.toHaveProperty('retouched_flag');
    expect(exportAsked(['p1'], { ...defaultChoices(), retouched_flag: true }, 'en')).toMatchObject({ retouched_flag: true });
    keepChoices({ ...defaultChoices(), retouched_flag: true });
    expect(keptChoices().retouched_flag).toBe(true);
  });

  it('is sent as retouched_flag by the export dialog where it is ticked, and not where it is not', async () => {
    const plain = dialog();
    expect((one('export-retouched') as HTMLInputElement).checked).toBe(false);
    expect(one('export-retouched-said').textContent).toBe(
      en.hint.studio.photoBeauty['The file says in its XMP that the photo was retouched, by hand or with generative AI.'],
    );
    fireEvent.click(one('export-confirm'));
    await settle();
    expect(plain.mock.calls[0][0]).not.toHaveProperty('retouched_flag');
    cleanup();
    localStorage.clear();
    const marked = dialog();
    fireEvent.click(one('export-retouched'));
    fireEvent.click(one('export-confirm'));
    await settle();
    expect(marked.mock.calls[0][0]).toMatchObject({ photos: ['p1'], retouched_flag: true });
  });
});
