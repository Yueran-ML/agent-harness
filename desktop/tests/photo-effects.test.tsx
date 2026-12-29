// @vitest-environment jsdom
/**
 * The Effects tab of the Photo page (spec of 2026-11-27 §14.1; Lightroom's Detail and Effects panels): how its sliders show the
 * engine's values and where a group starts, which groups a version does not set, a drag as one gesture of `set_photo_effects`
 * with the effects whole, a group first set from where it starts, a double click and a value typed, the style of the vignette, a
 * change to every photo chosen, and Reset, which takes the effects away.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { newPhoto, type Op, type Photo, type PhotoEffects } from '../src/studio/engine';
import { EffectsTab } from '../src/studio/photo/effects/EffectsTab';
import {
  EFFECT_GROUPS, EFFECT_SLIDERS, GRAIN_DEFAULT, groupIsSet, keptShown, keyedShown, neutralOf, NOISE_DEFAULT, readShown,
  SHARPEN_DEFAULT, shownOf, shownText, styleOf, VIGNETTE_DEFAULT, withShown, withStyle,
} from '../src/studio/photo/effects/effects';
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

/** An engine that applies every transaction, revision 4 on. */
function engine() {
  let revision = 3;
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>): Promise<unknown> => {
    if (method === 'transaction.apply') return { ok: true, result: { revision: ++revision, done: [], names: {}, next_id: 30, clamped: [] } };
    return { ok: true, result: {} };
  });
  return {
    bridge: { call, onEvent: () => () => {} }, call, revision: () => revision,
    calls: (method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params as Record<string, unknown>),
  };
}

function photoWith(id: string, effects?: PhotoEffects): Photo {
  const photo: Photo = { ...newPhoto('m1'), id };
  photo.versions = [{ ...photo.versions[0], ...(effects ? { effects } : {}) }];
  return photo;
}

function mount(given: ReturnType<typeof engine>, photo: Photo | null, chosen: Photo[] = [], messages = en) {
  const onProblem = vi.fn();
  const tab = (revision: number) => <Words.Provider value={messages}>
    <EffectsTab bridge={given.bridge as never} session={1} revision={revision} photo={photo} look={photo === null ? null : 'v1'}
      chosen={chosen} onProblem={onProblem} />
  </Words.Provider>;
  const view = render(tab(3));
  // The copy is told of what the engine did: the next gesture may begin.
  const catchUp = () => act(() => { view.rerender(tab(given.revision())); });
  return { ...view, onProblem, catchUp };
}

const track = (name: string) => the(`effect-slider-${name}`);
const field = (name: string) => the(`effect-value-${name}`) as HTMLInputElement;
const last = (given: ReturnType<typeof engine>) => given.calls('transaction.apply').at(-1)!.ops as Op[];
/** Some sharpening of the photo's own. */
const SHARPENED: PhotoEffects = { sharpen: { amount: 0.5, radius: 1.5, detail: 0.25, masking: 0 } };

describe('the sliders of the Effects tab', () => {
  it('show the engine\'s values as Lightroom does, and each group where Lightroom starts it where a version does not set it', () => {
    expect(shownOf({}, 'sharpen.amount')).toBe(40);
    expect(shownOf({}, 'sharpen.radius')).toBe(1);
    expect(shownOf({}, 'noise.color')).toBe(25);
    expect(shownOf({}, 'vignette.midpoint')).toBe(50);
    expect(shownOf({}, 'grain.size')).toBe(25);
    expect(shownOf(SHARPENED, 'sharpen.amount')).toBe(50);
    expect(shownOf(SHARPENED, 'sharpen.radius')).toBe(1.5);
    expect(shownOf({ vignette: { ...VIGNETTE_DEFAULT, amount: -0.35 } }, 'vignette.amount')).toBe(-35);
    expect(neutralOf('sharpen.amount')).toBe(40);
    expect(neutralOf('vignette.roundness')).toBe(0);
    expect(groupIsSet(SHARPENED, 'sharpen')).toBe(true);
    expect(groupIsSet(SHARPENED, 'grain')).toBe(false);
    expect(styleOf({})).toBe('highlight_priority');
    // Every slider of the groups is shown, eighteen in all, as Lightroom's panels have them.
    expect(EFFECT_GROUPS.flatMap(group => group.sliders).sort()).toEqual(Object.keys(EFFECT_SLIDERS).sort());
    expect(Object.keys(EFFECT_SLIDERS)).toHaveLength(18);
  });

  it('write and step their values and keep them to their bounds', () => {
    expect(shownText('vignette.amount', 25)).toBe('+25');
    expect(shownText('grain.amount', 25)).toBe('25');
    expect(shownText('sharpen.radius', 1)).toBe('1.0');
    expect(shownText('vignette.roundness', -12.5)).toBe('-12.5');
    expect(keptShown('sharpen.amount', 200)).toBe(150);
    expect(keptShown('sharpen.radius', 0.1)).toBe(0.5);
    expect(keptShown('sharpen.radius', 1.24)).toBe(1.2);
    expect(Object.is(keptShown('vignette.roundness', -0.01), 0)).toBe(true);
    expect(keyedShown('sharpen.radius', 1, 'ArrowRight', false)).toBe(1.1);
    expect(keyedShown('noise.luminance', 40, 'PageDown', false)).toBe(30);
    expect(keyedShown('grain.amount', 10, 'ArrowUp', true)).toBe(10.1);
    expect(keyedShown('vignette.amount', 0, 'Home', false)).toBe(-100);
    expect(keyedShown('grain.amount', 0, 'Enter', false)).toBeNull();
    expect(readShown('noise.luminance', '+40')).toBe(40);
    expect(readShown('noise.luminance', 'abc')).toBeNull();
  });

  it('set a group whole from where it starts, the other groups as they are', () => {
    expect(withShown({}, 'sharpen.radius', 2)).toEqual({ sharpen: { ...SHARPEN_DEFAULT, radius: 2 } });
    const grained: PhotoEffects = { grain: { ...GRAIN_DEFAULT, amount: 0.3 } };
    expect(withShown(grained, 'noise.luminance', 30)).toEqual({ ...grained, noise: { ...NOISE_DEFAULT, luminance: 0.3 } });
    expect(withShown(SHARPENED, 'sharpen.amount', 120)).toEqual({ sharpen: { ...SHARPENED.sharpen!, amount: 1.2 } });
    expect(withShown({}, 'vignette.amount', -250)).toEqual({ vignette: { ...VIGNETTE_DEFAULT, amount: -1 } });
    expect(withStyle(grained, 'paint_overlay')).toEqual({ ...grained, vignette: { ...VIGNETTE_DEFAULT, style: 'paint_overlay' } });
    // What it started from is left as it was.
    expect(grained).toEqual({ grain: { ...GRAIN_DEFAULT, amount: 0.3 } });
  });
});

describe('the Effects tab', () => {
  it('says that there is no photo where there is none', () => {
    mount(engine(), null);
    expect(all('effects-tab')).toEqual([]);
    expect(the('effects-empty').textContent).toBe(en.hint.studio.photoPage.noPhoto);
  });

  it('shows its groups in Lightroom\'s order, those that the version does not set as not set', async () => {
    mount(engine(), photoWith('p1', SHARPENED), [], ja);
    await settle();
    expect(all('effects-tab')[0].querySelectorAll('h3')[0].textContent).toContain(ja.label.studio.photoEffects.Sharpening);
    expect(EFFECT_GROUPS.map(group => the(`effects-group-${group.id}`).dataset.set)).toEqual(['true', undefined, undefined, undefined]);
    expect(all('effects-unset-sharpen')).toEqual([]);
    expect(the('effects-unset-grain').textContent).toContain(ja.label.studio.photoEffects['Not set']);
    expect(field('sharpen-amount').value).toBe('50');
    expect(field('sharpen-radius').value).toBe('1.5');
    expect(field('noise-color').value).toBe('25');
    expect(field('vignette-amount').value).toBe('0');
    expect((the('effects-vignette-style') as HTMLSelectElement).value).toBe('highlight_priority');
    expect(the('effect-sharpen-amount').dataset.changed).toBe('true');
    expect(the('effect-grain-size').dataset.changed).toBeUndefined();
  });

  it('sends a drag as one gesture of set_photo_effects, each move with the effects whole, a group first set from where it starts', async () => {
    const given = engine();
    mount(given, photoWith('p1', SHARPENED));
    await settle();
    // Down on the thumb of the grain's Amount, then 20 pixels right: 20 × 100 / 200 = 10; then 10 more pixels.
    const thumb = track('grain-amount').querySelector('.photo-slider-thumb')!;
    fireEvent.pointerDown(thumb, { button: 0, clientX: 100, pointerId: 1 });
    fireEvent.pointerMove(track('grain-amount'), { clientX: 120, pointerId: 1 });
    await settle();
    expect(field('grain-amount').value).toBe('10');
    fireEvent.pointerMove(track('grain-amount'), { clientX: 130, pointerId: 1 });
    await settle();
    fireEvent.pointerUp(track('grain-amount'), { clientX: 130, pointerId: 1 });
    await settle();
    const sent = given.calls('transaction.apply');
    expect(sent.length).toBeGreaterThanOrEqual(2);
    // Every transaction of the drag is of one gesture, the last its end, each with the photo's effects whole.
    expect(new Set(sent.map(each => (each.gesture as { id: string }).id)).size).toBe(1);
    expect(sent.at(-1)!.gesture).toMatchObject({ end: true });
    expect(sent[0].ops).toEqual([{ op: 'set_photo_effects', photo: 'p1', effects: { ...SHARPENED, grain: { ...GRAIN_DEFAULT, amount: 0.1 } } }]);
    expect(sent.at(-1)!.ops).toEqual([{ op: 'set_photo_effects', photo: 'p1', effects: { ...SHARPENED, grain: { ...GRAIN_DEFAULT, amount: 0.15 } } }]);
    expect(sent.every(each => each.revision === 3)).toBe(true);
  });

  it('puts a slider back where its group starts on a double click, and takes a value typed, kept to its bounds', async () => {
    const given = engine();
    const effects: PhotoEffects = { noise: { ...NOISE_DEFAULT, luminance: 0.4 } };
    const view = mount(given, photoWith('p1', effects));
    await settle();
    expect(field('noise-luminance').value).toBe('40');
    fireEvent.doubleClick(track('noise-luminance'));
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_effects', photo: 'p1', effects: { noise: { ...NOISE_DEFAULT } } }]);
    view.catchUp();
    field('sharpen-radius').focus();
    fireEvent.change(field('sharpen-radius'), { target: { value: '5' } });
    fireEvent.keyDown(field('sharpen-radius'), { key: 'Enter' });
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_effects', photo: 'p1', effects: { ...effects, sharpen: { ...SHARPEN_DEFAULT, radius: 3 } } }]);
    // Nothing where it is where it starts already.
    view.catchUp();
    const before = given.calls('transaction.apply').length;
    fireEvent.doubleClick(the('effect-grain-roughness').querySelector('label')!);
    await settle();
    expect(given.calls('transaction.apply')).toHaveLength(before);
  });

  it('leaves Enter and Escape in a value to an input method that is putting a number together', async () => {
    const given = engine();
    const effects: PhotoEffects = { noise: { ...NOISE_DEFAULT, luminance: 0.4 } };
    mount(given, photoWith('p1', effects));
    await settle();
    field('sharpen-radius').focus();
    fireEvent.change(field('sharpen-radius'), { target: { value: '2' } });
    fireEvent.keyDown(field('sharpen-radius'), composing('Enter'));
    await settle();
    expect(given.calls('transaction.apply')).toEqual([]);
    fireEvent.keyDown(field('sharpen-radius'), composing('Escape'));
    expect(field('sharpen-radius').value).toBe('2');
    fireEvent.keyDown(field('sharpen-radius'), { key: 'Enter' });
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_effects', photo: 'p1', effects: { ...effects, sharpen: { ...SHARPEN_DEFAULT, radius: 2 } } }]);
  });

  it('sets the style of the vignette with the rest as it was, and takes the effects away on Reset', async () => {
    const given = engine();
    const view = mount(given, photoWith('p1', SHARPENED));
    await settle();
    fireEvent.change(the('effects-vignette-style'), { target: { value: 'color_priority' } });
    await settle();
    expect(last(given)).toEqual([
      { op: 'set_photo_effects', photo: 'p1', effects: { ...SHARPENED, vignette: { ...VIGNETTE_DEFAULT, style: 'color_priority' } } },
    ]);
    view.catchUp();
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    fireEvent.click(the('effects-reset'));
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_effects', photo: 'p1', effects: null }]);
  });

  it('sends a change to every photo chosen, each with its own effects otherwise as they were, and resets those that have some', async () => {
    const given = engine();
    const first = photoWith('p1', SHARPENED);
    const second = photoWith('p2');
    const view = mount(given, first, [first, second]);
    await settle();
    expect(the('effects-chosen').textContent).toBe(en.label.studio.media.selected(2));
    field('grain-amount').focus();
    fireEvent.change(field('grain-amount'), { target: { value: '20' } });
    fireEvent.keyDown(field('grain-amount'), { key: 'Enter' });
    await settle();
    expect(last(given)).toEqual([
      { op: 'set_photo_effects', photo: 'p1', effects: { ...SHARPENED, grain: { ...GRAIN_DEFAULT, amount: 0.2 } } },
      { op: 'set_photo_effects', photo: 'p2', effects: { grain: { ...GRAIN_DEFAULT, amount: 0.2 } } },
    ]);
    view.catchUp();
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    fireEvent.click(the('effects-reset'));
    await settle();
    expect(last(given)).toEqual([{ op: 'set_photo_effects', photo: 'p1', effects: null }]);
  });

  it('cannot be reset where no photo chosen has effects', async () => {
    mount(engine(), photoWith('p1'));
    await settle();
    expect((the('effects-reset') as HTMLButtonElement).disabled).toBe(true);
  });
});
