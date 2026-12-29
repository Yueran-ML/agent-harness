// @vitest-environment jsdom
/**
 * The Lens section of the Photo tab (photo plan P10, Lightroom's Lens Corrections and Transform): how its sliders show the engine's
 * values and keep their own; what it says of the profile in use by what `photo.lens` tells (the profile found, the corrections of a
 * DNG, no database, none found) and what the file says; a drag as one gesture of `set_photo_lens` with the whole lens; a value
 * typed, a double click, a profile chosen, each one step; a change to every photo chosen; and Reset, which takes the lens away.
 * Constrain crop and Upright (a job of each photo chosen; Off sets the Transform back to rest), and the hint that painted layers,
 * masks and the selection stay where they are while a change of the lens, or a turn of the crop tool, moves the picture under them.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import { en } from '../src/messages/en';
import { zhCN } from '../src/messages/zh-CN';
import {
  emptyGrade, newPhoto, newPhotoLens, type Op, type Photo, type PhotoLayer, type PhotoLens, type PhotoLensInfo, type PhotoLensProfile,
  type PhotoLook, type PhotoSelection,
} from '../src/studio/engine';
import { CropPanel, type CropTool } from '../src/studio/photo/CropTool';
import { LensSection } from '../src/studio/photo/LensSection';
import {
  factText, holdsBitmaps, isLensInfo, keptShown, keyedShown, lensStatus, profileChoices, profileKey, profileName, profileOfKey, readShown,
  restingTransform, shownOf, shownText, transformAtRest, turnsMoveBitmaps, withConstrain, withoutUpright, withShown,
} from '../src/studio/photo/lens';
import { composing } from './composing';
import { likeABrowser } from './mounted';

const all = (name: string, root: ParentNode = document) => [...root.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const the = (name: string, root: ParentNode = document) => {
  const found = all(name, root);
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const settle = () => act(async () => { for (let i = 0; i < 40; i++) await Promise.resolve(); });
beforeEach(() => {
  likeABrowser();
  // A track is 200 pixels wide, from the left of the window.
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(() => ({
    left: 0, right: 200, top: 0, bottom: 14, width: 200, height: 14, x: 0, y: 0, toJSON() {},
  }) as DOMRect);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

const EVERYTHING = ['camera', 'lens', 'focal_length', 'aperture', 'distance'] as const;
/** What `photo.lens` tells where no database is installed and the file says nothing. */
const NOTHING: PhotoLensInfo = {
  photo: 'p1', database: false, camera: null, lens: null, focal_length: null, aperture: null, distance: null, missing: [...EVERYTHING],
  found: null, embedded: null, profiles: [],
};
const CANON = 'Canon EF 24-105mm f/4L IS USM';
const SIGMA = '24-70mm f/2.8 DG OS HSM | A';
/** A profile found by the camera and the lens that the file names; the file does not say the distance. */
const FOUND: PhotoLensInfo = {
  photo: 'p1', database: true, camera: { maker: 'Canon', model: 'Canon EOS 5D Mark IV' }, lens: 'EF24-105mm f/4L IS USM',
  focal_length: 35, aperture: 5.6, distance: null, missing: ['distance'], found: { maker: 'Canon', model: CANON }, embedded: null,
  profiles: [
    { maker: 'Canon', model: CANON, distortion: true, tca: true, vignetting: false },
    { maker: 'Sigma', model: SIGMA, distortion: true, tca: false, vignetting: true },
  ],
};
/** A DNG that holds corrections of its own, of a camera that the database does not know. */
const EMBEDDED: PhotoLensInfo = {
  ...NOTHING, database: true, camera: { maker: 'Leica Camera AG', model: 'LEICA Q2' }, missing: ['lens', 'distance'],
  embedded: { distortion: true, tca: false, vignetting: true },
};

/** An engine that applies every transaction (revision 4 on), and tells `info` of any photo, or refuses to. */
function engine(info: PhotoLensInfo | 'refused') {
  let revision = 3;
  const call = vi.fn(async (method: string, params?: Record<string, unknown>): Promise<unknown> => {
    if (method === 'transaction.apply') return { ok: true, result: { revision: ++revision, done: [], names: {}, next_id: 30, clamped: [] } };
    if (method === 'photo.lens') {
      if (info === 'refused') return { ok: false, error: { code: -32602, message: 'there is no photo', data: { reason: 'missing', photo: params?.photo } } };
      return { ok: true, result: { ...info, photo: params?.photo } };
    }
    if (method === 'photo.job') return { ok: true, result: { job: 'pj1' } };
    return { ok: true, result: {} };
  });
  return {
    bridge: { call }, call, revision: () => revision,
    calls: (method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params as Record<string, unknown>),
  };
}

function photoWith(id: string, lens?: PhotoLens): Photo {
  const photo: Photo = { ...newPhoto('m1'), id };
  photo.versions = [{ ...photo.versions[0], ...(lens ? { lens } : {}) }];
  return photo;
}

function mount(given: ReturnType<typeof engine>, photo: Photo | null, chosen: Photo[] = [], messages = en) {
  const onProblem = vi.fn();
  const section = (revision: number) => <Words.Provider value={messages}>
    <LensSection bridge={given.bridge as never} session={1} revision={revision} photo={photo} chosen={chosen} onProblem={onProblem} />
  </Words.Provider>;
  const view = render(section(3));
  // The copy is told of what the engine did: the next gesture may begin.
  const catchUp = () => act(() => { view.rerender(section(given.revision())); });
  return { ...view, onProblem, catchUp };
}

const track = (name: string) => the(`lens-slider-${name}`);
const field = (name: string) => the(`lens-value-${name}`) as HTMLInputElement;
const choice = () => the('lens-profile') as HTMLSelectElement;
const last = (given: ReturnType<typeof engine>) => given.calls('transaction.apply').at(-1)!.ops as Op[];

describe('the sliders of the Lens section', () => {
  it('show the engine\'s values as Lightroom does: amounts 0 to 200, one\'s own and the Transform −100 to 100, Scale 50 to 150', () => {
    const lens: PhotoLens = {
      ...newPhotoLens(), tca: 0.5, manual_distortion: -0.25, transform: { ...newPhotoLens().transform, rotate: 1.5, scale: 1.125 },
    };
    expect(shownOf(lens, 'distortion')).toBe(100);
    expect(shownOf(lens, 'tca')).toBe(50);
    expect(shownOf(lens, 'manual_distortion')).toBe(-25);
    expect(shownOf(lens, 'rotate')).toBe(1.5);
    expect(shownOf(lens, 'scale')).toBe(112.5);
    expect(shownText('tca', 50)).toBe('50');
    expect(shownText('manual_distortion', 25)).toBe('+25');
    expect(shownText('manual_distortion', -12.3)).toBe('-12.3');
    expect(shownText('rotate', 1.5)).toBe('+1.5');
    expect(shownText('rotate', 0)).toBe('0.0');
    expect(shownText('rotate', -1.25)).toBe('-1.25');
    expect(shownText('scale', 112.5)).toBe('112.5');
  });

  it('keep a value to their bounds, step by their keys, and write the whole lens with one of them moved', () => {
    expect(keptShown('distortion', 250)).toBe(200);
    expect(keptShown('scale', 10)).toBe(50);
    expect(keptShown('rotate', -12)).toBe(-10);
    expect(Object.is(keptShown('vertical', -0.01), 0)).toBe(true);
    expect(readShown('aspect', '+40')).toBe(40);
    expect(readShown('aspect', 'abc')).toBeNull();
    expect(readShown('aspect', ' ')).toBeNull();
    expect(keyedShown('rotate', 0, 'ArrowRight', false)).toBe(0.1);
    expect(keyedShown('tca', 100, 'PageDown', false)).toBe(90);
    expect(keyedShown('vertical', 10, 'ArrowUp', true)).toBe(10.1);
    expect(keyedShown('scale', 120, 'End', false)).toBe(150);
    expect(keyedShown('tca', 100, 'Enter', false)).toBeNull();
    const lens = newPhotoLens();
    expect(withShown(lens, 'tca', 50)).toEqual({ ...lens, tca: 0.5 });
    expect(withShown(lens, 'vertical', -30)).toEqual({ ...lens, transform: { ...lens.transform, vertical: -0.3 } });
    expect(withShown(lens, 'rotate', 2.5).transform.rotate).toBe(2.5);
    expect(withShown(lens, 'scale', 400).transform.scale).toBe(1.5);
    expect(lens).toEqual(newPhotoLens());
  });

  it('name a profile chosen by a value of the choice, and list the one named where the database does not', () => {
    const sigma: PhotoLensProfile = { kind: 'named', maker: 'Sigma', model: SIGMA };
    expect(profileOfKey(profileKey(sigma))).toEqual(sigma);
    expect(profileOfKey('auto')).toEqual({ kind: 'auto' });
    expect(profileOfKey(profileKey({ kind: 'none' }))).toEqual({ kind: 'none' });
    expect(profileName('Canon', CANON)).toBe(CANON);
    expect(profileName('Sigma', SIGMA)).toBe(`Sigma ${SIGMA}`);
    expect(profileChoices(FOUND, { kind: 'auto' }).map(each => each.model)).toEqual([CANON, SIGMA]);
    expect(profileChoices(NOTHING, sigma)).toEqual([{ maker: 'Sigma', model: SIGMA }]);
    expect(profileChoices(FOUND, sigma)).toHaveLength(2);
  });

  it('say of Automatic the profile found, else the corrections of a DNG, else that no database is installed, else that none was found', () => {
    const auto: PhotoLensProfile = { kind: 'auto' };
    expect(lensStatus(FOUND, auto)).toEqual({ kind: 'found', maker: 'Canon', model: CANON });
    expect(lensStatus(EMBEDDED, auto)).toEqual({ kind: 'embedded' });
    expect(lensStatus(NOTHING, auto)).toEqual({ kind: 'no-database' });
    expect(lensStatus({ ...NOTHING, database: true }, auto)).toEqual({ kind: 'not-found' });
    expect(lensStatus(FOUND, { kind: 'none' })).toEqual({ kind: 'none' });
    expect(lensStatus(NOTHING, { kind: 'named', maker: 'Canon', model: CANON })).toEqual({ kind: 'no-database' });
    expect(lensStatus(FOUND, { kind: 'named', maker: 'Canon', model: CANON })).toEqual({ kind: 'none' });
    expect(lensStatus('failed', auto)).toEqual({ kind: 'failed' });
    expect(lensStatus(null, auto)).toEqual({ kind: 'none' });
    expect(factText(FOUND, 'camera')).toBe('Canon EOS 5D Mark IV');
    expect(factText(FOUND, 'focal_length')).toBe('35 mm');
    expect(factText(FOUND, 'aperture')).toBe('f/5.6');
    expect(factText(FOUND, 'distance')).toBeNull();
    expect(factText({ ...FOUND, distance: 3.25, missing: [] }, 'distance')).toBe('3.25 m');
    // An answer that is not one of `photo.lens` is not read as one.
    expect(isLensInfo(FOUND)).toBe(true);
    expect(isLensInfo({})).toBe(false);
    expect(isLensInfo(null)).toBe(false);
  });
});

describe('the Lens section', () => {
  it('shows nothing and asks nothing where there is no photo', async () => {
    const given = engine(NOTHING);
    mount(given, null);
    await settle();
    expect(all('lens-section')).toEqual([]);
    expect(given.calls('photo.lens')).toEqual([]);
  });

  it('says that no profile database is installed, what the file does not say, and shows the lens that a first change makes', async () => {
    const given = engine(NOTHING);
    mount(given, photoWith('p1', newPhotoLens()));
    await settle();
    expect(given.calls('photo.lens')).toEqual([{ photo: 'p1' }]);
    expect(the('lens-status').dataset.status).toBe('no-database');
    expect(the('lens-status').textContent).toBe(en.hint.studio.lens['No lens profile database is installed, so no profile can be found.']);
    for (const fact of EVERYTHING) {
      expect(the(`lens-fact-${fact}`).dataset.missing).toBe('true');
      expect(the(`lens-fact-${fact}`).querySelector('dd')!.textContent).toBe(en.label.studio.lens['Not in the file']);
    }
    expect(choice().value).toBe('auto');
    expect(field('distortion').value).toBe('100');
    expect(field('manual_vignetting').value).toBe('0');
    expect(field('rotate').value).toBe('0.0');
    expect(field('scale').value).toBe('100');
    expect(the('lens-distortion').dataset.changed).toBeUndefined();
    expect((the('lens-reset') as HTMLButtonElement).disabled).toBe(false);
    expect(given.calls('transaction.apply')).toEqual([]);
  });

  it('names the profile found and the lenses to choose from, and says what the file says', async () => {
    mount(engine(FOUND), photoWith('p1', newPhotoLens()), [], zhCN);
    await settle();
    expect(the('lens-status').dataset.status).toBe('found');
    expect(the('lens-status').querySelector('.photo-lens-found')!.textContent).toBe(CANON);
    expect(the('lens-status').textContent).toContain(zhCN.label.studio.lens['Profile found']);
    expect([...choice().options].map(option => option.textContent))
      .toEqual([zhCN.label.studio.lens.Automatic, zhCN.label.studio.lens.None, CANON, `Sigma ${SIGMA}`]);
    expect(the('lens-fact-camera').querySelector('dd')!.textContent).toBe('Canon EOS 5D Mark IV');
    expect(the('lens-fact-lens').querySelector('dd')!.textContent).toBe('EF24-105mm f/4L IS USM');
    expect(the('lens-fact-focal_length').querySelector('dd')!.textContent).toBe('35 mm');
    expect(the('lens-fact-aperture').querySelector('dd')!.textContent).toBe('f/5.6');
    expect(the('lens-fact-distance').dataset.missing).toBe('true');
    expect(the('lens-fact-camera').dataset.missing).toBeUndefined();
    expect(the('lens-group-transform').querySelector('h4')!.textContent).toBe(zhCN.label.studio.lens.Transform);
  });

  it('says that the corrections of the DNG are used where no profile is found, and that the file could not be read where it could not', async () => {
    const view = mount(engine(EMBEDDED), photoWith('p1', newPhotoLens()));
    await settle();
    expect(the('lens-status').dataset.status).toBe('embedded');
    expect(the('lens-status').textContent).toBe(en.hint.studio.lens['The corrections that the DNG file holds are used.']);
    view.unmount();
    mount(engine('refused'), photoWith('p1', newPhotoLens()));
    await settle();
    expect(the('lens-status').dataset.status).toBe('failed');
    expect(all('lens-file')).toEqual([]);
  });

  it('says nothing of the profile where None is chosen, and shows the one named as the choice', async () => {
    const view = mount(engine(FOUND), photoWith('p1', { ...newPhotoLens(), profile: { kind: 'none' } }));
    await settle();
    expect(all('lens-status')).toEqual([]);
    expect(choice().value).toBe('none');
    view.unmount();
    const named: PhotoLensProfile = { kind: 'named', maker: 'Sigma', model: SIGMA };
    mount(engine(FOUND), photoWith('p1', { ...newPhotoLens(), profile: named }));
    await settle();
    expect(choice().value).toBe(profileKey(named));
  });

  it('sends a drag as one gesture of set_photo_lens, each move with the whole lens, one step', async () => {
    const given = engine(FOUND);
    const lens: PhotoLens = { ...newPhotoLens(), profile: { kind: 'none' }, manual_vignetting: 0.5 };
    mount(given, photoWith('p1', lens));
    await settle();
    expect(field('manual_vignetting').value).toBe('+50');
    // Down on the thumb of Vertical, then 20 pixels right: 20 × 200 / 200 = 20; then 10 more.
    const thumb = track('vertical').querySelector('.photo-slider-thumb')!;
    fireEvent.pointerDown(thumb, { button: 0, clientX: 100, pointerId: 1 });
    fireEvent.pointerMove(track('vertical'), { clientX: 120, pointerId: 1 });
    await settle();
    expect(field('vertical').value).toBe('+20');
    fireEvent.pointerMove(track('vertical'), { clientX: 130, pointerId: 1 });
    await settle();
    fireEvent.pointerUp(track('vertical'), { clientX: 130, pointerId: 1 });
    await settle();
    const sent = given.calls('transaction.apply');
    expect(sent.length).toBeGreaterThanOrEqual(2);
    // Every transaction of the drag is of one gesture, the last its end, each the whole lens of the photo.
    expect(new Set(sent.map(each => (each.gesture as { id: string }).id)).size).toBe(1);
    expect(sent.at(-1)!.gesture).toMatchObject({ end: true });
    expect(sent[0].ops).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: { ...lens, transform: { ...lens.transform, vertical: 0.2 } } }]);
    expect(sent.at(-1)!.ops).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: { ...lens, transform: { ...lens.transform, vertical: 0.3 } } }]);
    expect(sent.every(each => each.revision === 3)).toBe(true);
  });

  it('puts a slider back to where it starts on a double click, and takes a value typed, kept to its bounds', async () => {
    const given = engine(NOTHING);
    const lens: PhotoLens = { ...newPhotoLens(), vignetting: 1.5 };
    const view = mount(given, photoWith('p1', lens));
    await settle();
    expect(field('vignetting').value).toBe('150');
    expect(the('lens-vignetting').dataset.changed).toBe('true');
    fireEvent.doubleClick(track('vignetting'));
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: { ...lens, vignetting: 1 } }]);
    view.catchUp();
    field('scale').focus();
    fireEvent.change(field('scale'), { target: { value: '400' } });
    fireEvent.keyDown(field('scale'), { key: 'Enter' });
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: { ...lens, transform: { ...lens.transform, scale: 1.5 } } }]);
    // Nothing where it is where it starts already.
    view.catchUp();
    const before = given.calls('transaction.apply').length;
    fireEvent.doubleClick(the('lens-aspect').querySelector('label')!);
    await settle();
    expect(given.calls('transaction.apply')).toHaveLength(before);
  });

  it('leaves Enter and Escape in a value to an input method that is putting a number together', async () => {
    const given = engine(NOTHING);
    const lens: PhotoLens = { ...newPhotoLens(), vignetting: 1.5 };
    mount(given, photoWith('p1', lens));
    await settle();
    field('scale').focus();
    fireEvent.change(field('scale'), { target: { value: '120' } });
    fireEvent.keyDown(field('scale'), composing('Enter'));
    await settle();
    expect(given.calls('transaction.apply')).toEqual([]);
    fireEvent.keyDown(field('scale'), composing('Escape'));
    expect(field('scale').value).toBe('120');
    fireEvent.keyDown(field('scale'), { key: 'Enter' });
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: { ...lens, transform: { ...lens.transform, scale: 1.2 } } }]);
  });

  it('sets a profile chosen with the rest of the lens as it was, and takes the lens away on Reset', async () => {
    const given = engine(FOUND);
    const lens: PhotoLens = { ...newPhotoLens(), tca: 0.5 };
    const view = mount(given, photoWith('p1', lens));
    await settle();
    const sigma: PhotoLensProfile = { kind: 'named', maker: 'Sigma', model: SIGMA };
    fireEvent.change(choice(), { target: { value: profileKey(sigma) } });
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: { ...lens, profile: sigma } }]);
    view.catchUp();
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    fireEvent.click(the('lens-reset'));
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: null }]);
  });

  it('sends a change to every photo chosen, each with its own lens otherwise as it was', async () => {
    const given = engine(NOTHING);
    const first = photoWith('p1', { ...newPhotoLens(), tca: 0.5, manual_distortion: 0.25 });
    const second = photoWith('p2');
    const view = mount(given, first, [first, second]);
    await settle();
    fireEvent.doubleClick(track('tca'));
    await settle();
    expect(last(given)).toEqual([
      { op: 'set_photo_lens', photo: 'p1', lens: { ...newPhotoLens(), tca: 1, manual_distortion: 0.25 } },
      { op: 'set_photo_lens', photo: 'p2', lens: { ...newPhotoLens(), profile: { kind: 'none' } } },
    ]);
    // Reset takes it away from those that have one.
    view.catchUp();
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    fireEvent.click(the('lens-reset'));
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: null }]);
  });
});

/** A pixel layer, which lies on the picture of its version. */
const PIXELS: PhotoLayer = { id: 'y1', content: { kind: 'pixel', pixels: 'a'.repeat(64) } };
/** The grade layer of a stack. */
const GRADE: PhotoLayer = { id: 'grade', content: { kind: 'grade' } };
/** Photo p1 whose current version has the layers and the selection of `look`, and `lens`. */
function versionWith(look: { layers?: PhotoLayer[]; selection?: PhotoSelection }, lens?: PhotoLens): Photo {
  const photo = photoWith('p1', lens);
  photo.versions = [{ ...photo.versions[0], ...look }];
  return photo;
}
/** A lens of no profile whose Transform is turned 2°, as Level set it. */
const LEVELLED: PhotoLens = { ...newPhotoLens(), profile: { kind: 'none' }, transform: { ...restingTransform(), rotate: 2, upright: 'level' } };

describe('Constrain crop, Upright and what a change of the lens moves', () => {
  it('constrain the crop of a lens whole and take it back as the engine writes it, and set the Transform at rest for Off', () => {
    const lens = newPhotoLens();
    expect(withConstrain(lens, true)).toEqual({ ...lens, constrain: true });
    expect(Object.keys(withConstrain({ ...lens, constrain: true }, false))).not.toContain('constrain');
    expect(transformAtRest(lens.transform)).toBe(true);
    expect(transformAtRest({ ...lens.transform, upright: 'auto' })).toBe(true);
    expect(transformAtRest(LEVELLED.transform)).toBe(false);
    expect(withoutUpright(LEVELLED)).toEqual({ ...LEVELLED, transform: restingTransform() });
    expect(withoutUpright({ ...lens, transform: { ...lens.transform, upright: 'auto' } })).toEqual(lens);
    expect(withoutUpright(lens)).toBeNull();
  });

  it('tell where a version holds a bitmap, and where a turn of its frame moves the picture under it', () => {
    const look = (given: { layers?: PhotoLayer[]; selection?: PhotoSelection }, lens?: PhotoLens): PhotoLook =>
      versionWith(given, lens).versions[0];
    expect(holdsBitmaps(look({}))).toBe(false);
    expect(holdsBitmaps(look({ layers: [PIXELS, GRADE] }))).toBe(true);
    expect(holdsBitmaps(look({ selection: { mask: 'b'.repeat(64) } }))).toBe(true);
    expect(holdsBitmaps(look({ layers: [{ id: 'y2', content: { kind: 'liquify', field: 'c'.repeat(64) } }, GRADE] }))).toBe(true);
    const adjust: PhotoLayer = { id: 'y3', content: { kind: 'adjust', grade: emptyGrade() } };
    expect(holdsBitmaps(look({ layers: [adjust, GRADE] }))).toBe(false);
    expect(holdsBitmaps(look({ layers: [{ ...adjust, mask: { pixels: 'd'.repeat(64) } }, GRADE] }))).toBe(true);
    expect(holdsBitmaps(undefined)).toBe(false);
    // A turn moves the picture under the layers only where the Transform, made as the picture is shown, is not at rest.
    expect(turnsMoveBitmaps(look({ layers: [PIXELS, GRADE] }, LEVELLED))).toBe(true);
    expect(turnsMoveBitmaps(look({ layers: [PIXELS, GRADE] }, newPhotoLens()))).toBe(false);
    expect(turnsMoveBitmaps(look({ layers: [PIXELS, GRADE] }))).toBe(false);
    expect(turnsMoveBitmaps(look({}, LEVELLED))).toBe(false);
  });

  it('shows Constrain crop under the Transform, and sets it with the rest of the lens as it was', async () => {
    const given = engine(NOTHING);
    const lens: PhotoLens = { ...newPhotoLens(), tca: 0.5 };
    const view = mount(given, photoWith('p1', lens));
    await settle();
    const box = the('lens-constrain') as HTMLInputElement;
    expect(the('lens-group-transform').contains(box)).toBe(true);
    expect(box.checked).toBe(false);
    fireEvent.click(box);
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: { ...lens, constrain: true } }]);
    view.unmount();
    const constrained = engine(NOTHING);
    mount(constrained, photoWith('p1', { ...lens, constrain: true }));
    await settle();
    expect((the('lens-constrain') as HTMLInputElement).checked).toBe(true);
    fireEvent.click(the('lens-constrain'));
    await settle();
    const sent = last(constrained);
    expect(sent).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens }]);
    // As the engine writes it: no `constrain` where the crop is not constrained.
    expect(JSON.stringify(sent)).not.toContain('constrain');
  });

  it('constrains the crop of a photo with no lens corrections with those that a first change makes', async () => {
    const given = engine(NOTHING);
    mount(given, photoWith('p1'));
    await settle();
    fireEvent.click(the('lens-constrain'));
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: { ...newPhotoLens(), profile: { kind: 'none' }, constrain: true } }]);
  });

  it('asks for Upright as a job of each photo chosen, and shows the mode that set the Transform last', async () => {
    const given = engine(NOTHING);
    const first = photoWith('p1', LEVELLED);
    const second = photoWith('p2');
    mount(given, first, [first, second]);
    await settle();
    expect(the('lens-group-transform').contains(the('lens-upright'))).toBe(true);
    expect(the('lens-upright-level').getAttribute('aria-pressed')).toBe('true');
    expect(the('lens-upright-auto').getAttribute('aria-pressed')).toBe('false');
    expect(the('lens-upright-off').getAttribute('aria-pressed')).toBe('false');
    expect(the('lens-upright-full').textContent).toBe(en.label.studio.lens.Full);
    fireEvent.click(the('lens-upright-vertical'));
    await settle();
    expect(given.calls('photo.job')).toEqual([
      { photo: 'p1', job: { kind: 'upright', mode: 'vertical' } },
      { photo: 'p2', job: { kind: 'upright', mode: 'vertical' } },
    ]);
    // The job sets the Transform: the section sends nothing of its own.
    expect(given.calls('transaction.apply')).toEqual([]);
  });

  it('sets the Transform back to rest and no mode on Off, of the photos chosen whose Transform is not so', async () => {
    const given = engine(NOTHING);
    const first = photoWith('p1', LEVELLED);
    const second = photoWith('p2', newPhotoLens());
    const view = mount(given, first, [first, second]);
    await settle();
    fireEvent.click(the('lens-upright-off'));
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_lens', photo: 'p1', lens: { ...LEVELLED, transform: restingTransform() } }]);
    view.unmount();
    // Nothing to set back: Off is pressed, and cannot be pressed again.
    mount(engine(NOTHING), second);
    await settle();
    expect(the('lens-upright-off').getAttribute('aria-pressed')).toBe('true');
    expect((the('lens-upright-off') as HTMLButtonElement).disabled).toBe(true);
  });

  it('says that painted layers, masks and the selection stay where they are where a version holds them, and nothing where it does not', async () => {
    const sentence = en.hint.studio.lens['Painted layers, masks and the selection stay where they are while the picture under them moves.'];
    const view = mount(engine(NOTHING), versionWith({ layers: [PIXELS, GRADE] }));
    await settle();
    expect(the('lens-moved-hint').textContent).toBe(sentence);
    view.unmount();
    const plain = mount(engine(NOTHING), photoWith('p1', newPhotoLens()));
    await settle();
    expect(all('lens-moved-hint')).toEqual([]);
    plain.unmount();
    mount(engine(NOTHING), versionWith({ selection: { mask: 'b'.repeat(64) } }), [], zhCN);
    await settle();
    expect(the('lens-moved-hint').textContent)
      .toBe(zhCN.hint.studio.lens['Painted layers, masks and the selection stay where they are while the picture under them moves.']);
  });
});

/** A crop tool on a photo of 600 × 400, uncropped, whose turns move the picture under painted pixels where `moves` says. */
function cropTool(moves: boolean): CropTool {
  return {
    frame: { crop: null, angle: 0, turns: 0, flip_horizontal: false, flip_vertical: false }, canvas: { width: 600, height: 400 },
    box: { x: 0, y: 0, width: 600, height: 400 }, aspect: 'free', custom: [5, 7], swapped: false, straightening: false, angle: 0,
    setAspect: vi.fn(), setCustom: vi.fn(), swap: vi.fn(), setStraightening: vi.fn(), slide: vi.fn(), slideEnd: vi.fn(), turn: vi.fn(),
    flip: vi.fn(), reset: vi.fn(), apply: vi.fn(), cancel: vi.fn(), moves,
  };
}

describe('the crop tool', () => {
  it('says beside its turns and flips that painted pixels stay where they are where they move the picture under them', () => {
    const view = render(<Words.Provider value={en}><CropPanel tool={cropTool(true)} /></Words.Provider>);
    const hint = the('crop-moved-hint');
    expect(hint.title).toBe(en.hint.studio.lens['Painted layers, masks and the selection stay where they are while the picture under them moves.']);
    expect(hint.textContent).toBe(hint.title);
    view.unmount();
    render(<Words.Provider value={en}><CropPanel tool={cropTool(false)} /></Words.Provider>);
    expect(all('crop-moved-hint')).toEqual([]);
  });

  it('leaves Enter in the sides of a ratio of its own to an input method that is putting a number together', () => {
    const tool: CropTool = { ...cropTool(false), aspect: 'custom' };
    render(<Words.Provider value={en}><CropPanel tool={tool} /></Words.Provider>);
    fireEvent.change(the('crop-ratio-width'), { target: { value: '16' } });
    fireEvent.keyDown(the('crop-ratio-width'), composing('Enter'));
    fireEvent.change(the('crop-ratio-height'), { target: { value: '9' } });
    fireEvent.keyDown(the('crop-ratio-height'), composing('Enter'));
    expect(tool.setCustom).not.toHaveBeenCalled();
    fireEvent.keyDown(the('crop-ratio-height'), { key: 'Enter' });
    expect(tool.setCustom).toHaveBeenCalledWith([16, 9]);
  });
});
