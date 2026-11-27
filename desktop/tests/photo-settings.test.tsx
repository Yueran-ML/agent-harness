// @vitest-environment jsdom
/**
 * Copy, Paste and Sync Settings and Reset Settings of the Photo page (P7 of the photo plan): what is copied of each part of the
 * settings of a photo, what a photo that nobody touched has, when the last preset can come along, the parts kept for the next
 * time, and the dialog that chooses them; the lens corrections, the effects, the beauty and the reshaping (its deformation) among
 * the parts (spec of 2026-11-27 §3.8, §14.2).
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import {
  emptyGrade, newPhoto, newPhotoLens, pastePhotoSettings, presetMix, withoutPhotoNode, type AppliedPreset, type Grade, type GradeNode,
  type Photo, type PhotoLayer,
} from '../src/studio/engine';
import { SettingsDialog } from '../src/studio/photo/SettingsDialog';
import {
  ALL_SLIDERS, anyPart, beautyCopyOf, copiedOf, defaultParts, everyPart, keepCopied, keepParts, keptParts, PARTS_KEPT, presetComes,
  presetCovered, reshapeCopyOf, resetSettings, settingsGiven, settingsOf, type SettingsParts,
} from '../src/studio/photo/settings';
import { likeABrowser } from './mounted';

const all = (name: string, root: ParentNode = document) => [...root.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const the = (name: string, root: ParentNode = document) => {
  const found = all(name, root);
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
beforeEach(() => { likeABrowser(); localStorage.clear(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); delete document.body.dataset.overlay; localStorage.clear(); });

function tab(id: string, given: Partial<Record<string, number>> = {}): GradeNode {
  return {
    id, kind: 'photo', label: '', enabled: true, locked: false, pos: null,
    params: {
      temperature: 0, tint: 0, exposure: 0, contrast: 0, highlights: 0, shadows: 0, whites: 0, blacks: 0, texture: 0, clarity: 0, dehaze: 0,
      vibrance: 0, saturation: 0, ...given,
    },
  } as GradeNode;
}
const mixer = (id: string): GradeNode => ({ id, kind: 'parallel_mixer', label: '', enabled: true, params: { inputs: 2 } });
/** The node of the Photo tab n3 with Exposure 0.5 and the preset's Temperature, then n4, then the preset's n9. */
function lookOf(temperature: number): Grade {
  return {
    nodes: [tab('n3', { exposure: 0.5, temperature }), mixer('n4'), mixer('n9')],
    links: [
      { from: 'source', to: 'n3', kind: 'rgb', input: 0 }, { from: 'n3', to: 'n4', kind: 'rgb', input: 0 },
      { from: 'n4', to: 'n9', kind: 'rgb', input: 0 }, { from: 'n9', to: 'output', kind: 'rgb', input: 0 },
    ],
  };
}
const PRESET: AppliedPreset = {
  preset: 'builtin:film_warm', name: 'Warm Film', amount: 60,
  look: { basic: { temperature: 10 }, grade: { nodes: [mixer('n9')], links: [{ from: 'source', to: 'n9', kind: 'rgb', input: 0 }, { from: 'n9', to: 'output', kind: 'rgb', input: 0 }] } },
  base: { temperature: 0 },
};
/** p1 of m1, turned a quarter and cropped, with the preset as it left it, rated, picked, labelled, with a keyword and a title. */
function photo(temperature = presetMix(0, 10, 60, -100, 100)): Photo {
  const made: Photo = { ...newPhoto('m1'), id: 'p1', rating: 4, flag: 'pick', label: 'teal', keywords: ['Lake'], title: 'Geneva' };
  made.versions = [{
    ...made.versions[0], grade: lookOf(temperature), preset: PRESET,
    frame: { crop: { x: 10, y: 20, width: 300, height: 200 }, angle: 2.5, turns: 1, flip_horizontal: false, flip_vertical: true },
  }];
  return made;
}

describe('what is copied of a photo', () => {
  it('copies each part chosen: the frame with its canvas, the sliders chosen, the nodes after the Photo tab and the last preset', () => {
    const settings = settingsOf(photo(), { width: 600, height: 400 }, everyPart(true));
    expect(settings.frame).toEqual({ crop: { x: 10, y: 20, width: 300, height: 200 }, angle: 2.5, turns: 1, flip_horizontal: false, flip_vertical: true, canvas: { width: 400, height: 600 } });
    expect(Object.keys(settings.basic!)).toEqual([...ALL_SLIDERS]);
    expect(settings.basic!.exposure).toBe(0.5);
    expect(settings.grade).toEqual(withoutPhotoNode(lookOf(6)));
    expect(settings.grade!.nodes.map(node => node.id)).toEqual(['n4', 'n9']);
    expect(settings.grade!.links).toContainEqual({ from: 'source', to: 'n4', kind: 'rgb', input: 0 });
    expect(settings.preset).toBe(PRESET);
    expect([settings.rating, settings.flag, settings.label, settings.keywords, settings.title, settings.caption]).toEqual([4, 'pick', 'teal', ['Lake'], 'Geneva', '']);
    // What Lightroom chooses at first: the look alone, with the developing of its camera raw (none set: as its file says), its lens
    // corrections and its effects (none).
    expect(Object.keys(settingsOf(photo(), null, defaultParts()))).toEqual(['basic', 'grade', 'preset', 'raw', 'lens', 'effects']);
    expect(settingsOf(photo(), null, defaultParts()).raw).toBeNull();
    expect(settingsOf(photo(), null, defaultParts()).lens).toBeNull();
    // Two sliders, and no frame where the size of a cropped picture is not known.
    const some = settingsOf(photo(), null, { ...everyPart(false), sliders: ['saturation', 'tint'], frame: true });
    expect(some).toEqual({ basic: { tint: 0, saturation: 0 } });
    expect(settingsGiven(some)).toBe(true);
    expect(settingsGiven(settingsOf(photo(), null, everyPart(false)))).toBe(false);
  });

  it('copies how the camera raw of the current version is developed, whole, and a copy of it', () => {
    const made = photo();
    const raw = { white_balance: 'custom', temperature: 4300, exposure: 1 };
    const developed: Photo = { ...made, versions: [{ ...made.versions[0], raw }] };
    const settings = settingsOf(developed, null, { ...everyPart(false), raw: true });
    expect(settings).toEqual({ raw });
    expect(settings.raw).not.toBe(raw);
    expect(settingsOf(developed, null, { ...everyPart(false), grade: true })).not.toHaveProperty('raw');
    expect(resetSettings({ ...everyPart(false), raw: true })).toEqual({ raw: null });
  });

  it('copies the lens corrections and the effects whole, and the beauty and the reshaping without what is of their own picture', () => {
    const made = photo();
    const lens = { ...newPhotoLens(), tca: 0.5, constrain: true };
    const effects = { grain: { amount: 0.2, size: 0.25, roughness: 0.5 } };
    const beauty: PhotoLayer = {
      id: 'y1',
      content: {
        kind: 'beauty', analysis: 'e'.repeat(64), style: 'natural', smoothing: 0.4, texture: 0.9, brighten: 0.2, eyes: 0.3, teeth: 0.1,
        blemishes: 'red', faces: [{ face: 'f1', off: true }], spots: [{ x: 10, y: 20, radius: 3 }], rejected: [{ x: 5, y: 5, radius: 2 }],
      },
    };
    const reshape: PhotoLayer = {
      id: 'y2',
      content: {
        kind: 'reshape', analysis: 'e'.repeat(64), eyes: 0.2, face: 0.1, chin: 0, body: 0.3, legs: 0.1, protect: 1, band: [100, 400],
        person: 'b1', faces: [{ face: 'f1', eyes: 0.5 }],
      },
    };
    const look = { ...made.versions[0], lens, effects, layers: [beauty, reshape, { id: 'grade', content: { kind: 'grade' } } as PhotoLayer] };
    const given: Photo = { ...made, versions: [look] };
    const parts: SettingsParts = { ...everyPart(false), lens: true, effects: true, beauty: true, reshape: true };
    const settings = settingsOf(given, null, parts);
    expect(Object.keys(settings)).toEqual(['lens', 'effects', 'beauty', 'reshape']);
    expect(settings.lens).toEqual(lens);
    expect(settings.lens).not.toBe(lens);
    expect(settings.effects).toEqual(effects);
    expect(settings.beauty).toEqual({ style: 'natural', smoothing: 0.4, texture: 0.9, brighten: 0.2, eyes: 0.3, teeth: 0.1, blemishes: 'red' });
    expect(settings.reshape).toEqual({ eyes: 0.2, face: 0.1, chin: 0, body: 0.3, legs: 0.1, protect: 1 });
    expect(beautyCopyOf(look)).toEqual(settings.beauty);
    expect(reshapeCopyOf(look)).toEqual(settings.reshape);
    // A version that has none of them copies none, and pastes them away.
    expect(settingsOf(photo(), null, parts)).toEqual({ lens: null, effects: null, beauty: null, reshape: null });
    expect(settingsGiven({ reshape: null })).toBe(true);
    expect(resetSettings({ ...everyPart(false), lens: true, beauty: true })).toEqual({ lens: null, beauty: null });
    expect(pastePhotoSettings(['p2'], settings)).toEqual({ edit: 'paste_photo_settings', photos: ['p2'], settings });
  });

  it('lets the last preset come only where it is as it left it, with the sliders that it set and its nodes', () => {
    const parts = defaultParts();
    expect(presetComes(photo(), parts)).toBe(true);
    expect(presetCovered(PRESET, { ...parts, grade: false })).toBe(false);
    expect(presetCovered(PRESET, { ...parts, sliders: ['exposure'] })).toBe(false);
    expect(presetCovered({ ...PRESET, look: { basic: { temperature: 10 } } }, { ...parts, grade: false })).toBe(true);
    // Changed by hand, or none: it does not come.
    expect(presetComes(photo(3), parts)).toBe(false);
    expect(settingsOf(photo(3), null, parts).preset).toBeUndefined();
    expect(presetComes({ ...newPhoto('m1'), id: 'p2' }, parts)).toBe(false);
    expect(presetComes(null, parts)).toBe(false);
  });

  it('pastes them as one edit of the photos', () => {
    const settings = settingsOf(photo(), null, defaultParts());
    expect(pastePhotoSettings(['p2', 'p3'], settings)).toEqual({ edit: 'paste_photo_settings', photos: ['p2', 'p3'], settings });
  });

  it('resets each part chosen to what a photo that nobody touched has', () => {
    expect(resetSettings(everyPart(true))).toEqual({
      frame: { crop: null, angle: 0, turns: 0, flip_horizontal: false, flip_vertical: false },
      basic: Object.fromEntries(ALL_SLIDERS.map(slider => [slider, 0])), grade: emptyGrade(), preset: null, raw: null,
      lens: null, effects: null, beauty: null, reshape: null,
      rating: 0, flag: 'none', label: null, keywords: [], title: '', caption: '',
    });
    expect(resetSettings({ ...everyPart(false), sliders: ['exposure'], label: true })).toEqual({ basic: { exposure: 0 }, label: null });
    expect(anyPart(everyPart(false))).toBe(false);
    expect(anyPart({ ...everyPart(false), caption: true })).toBe(true);
  });

  it('keeps the parts chosen for the next time, and the settings copied for the engine they are of', () => {
    expect(keptParts('copy')).toEqual(defaultParts());
    const chosen: SettingsParts = { ...everyPart(false), sliders: ['exposure', 'tint'], frame: true };
    keepParts('sync', chosen);
    expect(keptParts('sync')).toEqual({ ...chosen, sliders: ['tint', 'exposure'] });
    expect(keptParts('copy')).toEqual(defaultParts());
    // What is not one is read as at first; a window that keeps nothing chooses as at first.
    localStorage.setItem(PARTS_KEPT.reset, JSON.stringify({ sliders: ['sharpness', 'clarity'], grade: 'yes', caption: true }));
    expect(keptParts('reset')).toEqual({ ...defaultParts(), sliders: ['clarity'], caption: true });
    localStorage.setItem(PARTS_KEPT.reset, '{not json');
    expect(keptParts('reset')).toEqual(defaultParts());
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => { throw new Error('denied'); });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('denied'); });
    expect(keptParts('sync')).toEqual(defaultParts());
    expect(() => keepParts('sync', chosen)).not.toThrow();
    const bridge = {};
    keepCopied(bridge, { from: 'p1', parts: chosen, settings: { rating: 3 }, session: 2 });
    expect(copiedOf(bridge, 2)?.settings).toEqual({ rating: 3 });
    expect(copiedOf(bridge, 3)).toBeNull();
    expect(copiedOf({}, 2)).toBeNull();
  });
});

function dialog(kind: 'copy' | 'sync' | 'reset', given: Photo | null, messages = en) {
  const onConfirm = vi.fn();
  const onClose = vi.fn();
  let parts = defaultParts();
  const onParts = vi.fn((next: SettingsParts) => { parts = next; view.rerender(made()); });
  const made = () => <Words.Provider value={messages}>
    <SettingsDialog kind={kind} parts={parts} onParts={onParts} photo={given} onConfirm={onConfirm} onClose={onClose} />
  </Words.Provider>;
  const view = render(made());
  return { ...view, onConfirm, onClose, parts: () => parts };
}
const box = (name: string) => the(`settings-${name}`) as HTMLInputElement;

describe('the dialog of the settings', () => {
  it('chooses the look at first, and copies what is chosen', () => {
    const view = dialog('copy', photo());
    expect(the('settings-said').textContent).toBe(en.hint.studio.photoPage.settings.copy);
    expect([box('frame').checked, box('sliders').checked, box('grade').checked, box('preset').checked, box('rating').checked]).toEqual([false, true, true, true, false]);
    expect(ALL_SLIDERS.every(slider => box(`slider-${slider}`).checked)).toBe(true);
    // One slider off: All Sliders is mixed, and the preset, which sets Temperature, cannot come without it.
    fireEvent.click(box('slider-temperature'));
    expect(box('sliders').checked).toBe(false);
    expect(box('sliders').indeterminate).toBe(true);
    expect(box('sliders').getAttribute('aria-checked')).toBe('mixed');
    expect(box('preset').disabled).toBe(true);
    expect(box('preset').checked).toBe(false);
    expect(the('settings-preset-said').textContent).toBe(en.hint.studio.photoPage.settings.presetNeeds);
    fireEvent.click(box('sliders'));
    expect(view.parts().sliders).toEqual([...ALL_SLIDERS]);
    expect(box('preset').disabled).toBe(false);
    fireEvent.click(box('frame'));
    fireEvent.click(box('keywords'));
    fireEvent.click(the('settings-confirm'));
    expect(view.onConfirm).toHaveBeenCalledWith({ ...defaultParts(), frame: true, keywords: true });
  });

  it('chooses the lens corrections and the effects at first, and the beauty and the deformation only where they are ticked', () => {
    const view = dialog('copy', photo());
    expect([box('lens').checked, box('effects').checked, box('beauty').checked, box('reshape').checked]).toEqual([true, true, false, false]);
    expect(box('lens').closest('label')!.textContent).toBe(en.label.studio.lens['Profile, manual corrections and Transform']);
    expect(box('reshape').closest('label')!.textContent).toBe(en.label.studio.photoBeauty.Deformation);
    expect(the('settings-reshape-said').textContent)
      .toBe(en.hint.studio.photoBeauty['Deformation is copied with the settings of a photo only where it is ticked.']);
    fireEvent.click(box('reshape'));
    fireEvent.click(box('effects'));
    fireEvent.click(the('settings-confirm'));
    expect(view.onConfirm).toHaveBeenCalledWith({ ...defaultParts(), reshape: true, effects: false });
  });

  it('checks every part or none, and confirms nothing where none is chosen', () => {
    const view = dialog('sync', photo(), ja);
    fireEvent.click(the('settings-none'));
    expect(view.parts()).toEqual(everyPart(false));
    expect((the('settings-confirm') as HTMLButtonElement).disabled).toBe(true);
    expect(the('settings-nothing').textContent).toBe(ja.hint.studio.photoPage.settings.nothing);
    fireEvent.click(the('settings-all'));
    expect(view.parts()).toEqual(everyPart(true));
    expect(the('settings-confirm').textContent).toBe(ja.label.studio.photoPage.settings.syncConfirm);
    fireEvent.click(the('settings-confirm'));
    expect(view.onConfirm).toHaveBeenCalledWith(everyPart(true));
  });

  it('says why a photo without a preset as it left it has none to copy, and lets a reset take it away', () => {
    dialog('copy', photo(3));
    expect(box('preset').disabled).toBe(true);
    expect(the('settings-preset-said').textContent).toBe(en.hint.studio.photoPage.settings.presetNone);
    cleanup();
    const view = dialog('reset', { ...newPhoto('m1'), id: 'p2' });
    expect(box('preset').disabled).toBe(false);
    expect(box('preset').checked).toBe(true);
    expect(all('settings-preset-said')).toHaveLength(0);
    expect(the('settings-confirm').className).toContain('btn-bad');
    fireEvent.click(the('settings-confirm'));
    expect(view.onConfirm).toHaveBeenCalledWith(defaultParts());
    act(() => { fireEvent.click(document.querySelector('.sheet-foot .btn:not([data-test])')!); });
    expect(view.onClose).toHaveBeenCalled();
  });
});
