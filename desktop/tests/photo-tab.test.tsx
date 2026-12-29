// @vitest-environment jsdom
/**
 * The Photo tab of the Photo page (P6 of the photo plan, Lightroom's Basic panel): how a slider keeps, writes and steps its value;
 * the sliders shown as the node of the Photo tab has them, or at 0; a drag, a run of keys, a value typed and a double click, each
 * one step of `set_photo_basic` to every photo chosen; the sliders that the last preset set; Reset All, once confirmed; the
 * histogram of the photo where the engine draws one; and the tab in the inspector of the page.
 */
import { act, cleanup, fireEvent, render, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import { en } from '../src/messages/en';
import { zhCN } from '../src/messages/zh-CN';
import { emptyGrade, newPhoto, presetMix, type AppliedPreset, type Grade, type GradeNode, type Photo } from '../src/studio/engine';
import { FINE, HISTOGRAM_BINS, HISTOGRAM_MS, keptValue, keyed, PhotoTab, sliderText } from '../src/studio/photo/PhotoTab';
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
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.useRealTimers(); delete document.body.dataset.overlay; });

/** A node of the Photo tab `id` with the sliders given, the others 0. */
function tab(id: string, given: Partial<Record<string, number>> = {}, locked = false): GradeNode {
  return {
    id, kind: 'photo', label: '', enabled: true, locked, pos: null,
    params: {
      temperature: 0, tint: 0, exposure: 0, contrast: 0, highlights: 0, shadows: 0, whites: 0, blacks: 0, texture: 0, clarity: 0, dehaze: 0,
      vibrance: 0, saturation: 0, ...given,
    },
  } as GradeNode;
}
const graded = (node: GradeNode): Grade => ({
  nodes: [node], links: [{ from: 'source', to: node.id, kind: 'rgb', input: 0 }, { from: node.id, to: 'output', kind: 'rgb', input: 0 }],
});
function photoWith(id: string, grade: Grade, preset?: AppliedPreset): Photo {
  const photo: Photo = { ...newPhoto('m1'), id };
  photo.versions = [{ ...photo.versions[0], grade, ...(preset ? { preset } : {}) }];
  return photo;
}

/** An engine that applies every transaction (revision 4 on), and measures the photo where `figures` is given, else refuses. */
function engine(figures: 'none' | 'drawn' = 'drawn') {
  let revision = 3;
  const call = vi.fn(async (method: string, params?: Record<string, unknown>): Promise<unknown> => {
    if (method === 'transaction.apply') return { ok: true, result: { revision: ++revision, done: [], names: {}, next_id: 30, clamped: [] } };
    if (method === 'scopes.statistics') {
      if (figures === 'none') return { ok: false, error: { code: -32601, message: 'the replay draws no photo', data: null } };
      const bins = Number(params?.bins);
      const channel = Array.from({ length: bins }, (_, at) => at);
      return { ok: true, result: { photo: params?.photo, histogram: { bins, red: channel, green: channel, blue: channel, luma: channel } } };
    }
    return { ok: true, result: {} };
  });
  return {
    bridge: { call }, call, revision: () => revision,
    calls: (method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params as Record<string, unknown>),
  };
}

function mount(given: ReturnType<typeof engine>, photo: Photo | null, chosen: Photo[] = [], messages = en) {
  const onApply = vi.fn(async () => true);
  const onProblem = vi.fn();
  const tab = (revision: number) => <Words.Provider value={messages}>
    <PhotoTab bridge={given.bridge as never} session={1} revision={revision} photo={photo} look={photo === null ? null : `${photo.id}-look`}
      chosen={chosen} onApply={onApply} onProblem={onProblem} />
  </Words.Provider>;
  const view = render(tab(3));
  // The copy is told of what the engine did: the next gesture may begin.
  const catchUp = () => act(() => { view.rerender(tab(given.revision())); });
  return { ...view, onApply, onProblem, catchUp };
}

const track = (name: string) => the(`basic-slider-${name}`);
const field = (name: string) => the(`basic-value-${name}`) as HTMLInputElement;

describe('a slider of the Photo tab', () => {
  it('keeps its value to its bounds and to its step, and writes it as Lightroom does', () => {
    expect(keptValue('exposure', 7)).toBe(5);
    expect(keptValue('exposure', 0.123)).toBe(0.12);
    expect(keptValue('contrast', -12.34)).toBe(-12.3);
    expect(Object.is(keptValue('contrast', -0.01), 0)).toBe(true);
    expect(sliderText('exposure', 0.5)).toBe('+0.50');
    expect(sliderText('exposure', -1)).toBe('-1.00');
    expect(sliderText('exposure', 0)).toBe('0.00');
    expect(sliderText('contrast', 25)).toBe('+25');
    expect(sliderText('contrast', -12.3)).toBe('-12.3');
    expect(sliderText('contrast', 0)).toBe('0');
  });

  it('steps by its arrows, finer with Shift, by ten with the page keys, and to its ends with Home and End', () => {
    expect(keyed('contrast', 10, 'ArrowRight', false)).toBe(11);
    expect(keyed('contrast', 10, 'ArrowDown', false)).toBe(9);
    expect(keyed('contrast', 10, 'ArrowUp', true)).toBe(10.1);
    expect(keyed('exposure', 0, 'ArrowUp', false)).toBe(0.05);
    expect(keyed('exposure', 0, 'ArrowUp', true)).toBe(0.01);
    expect(keyed('exposure', 0, 'PageUp', false)).toBe(0.5);
    expect(keyed('saturation', 95, 'PageUp', false)).toBe(100);
    expect(keyed('saturation', 3, 'Home', false)).toBe(-100);
    expect(keyed('exposure', 3, 'End', false)).toBe(5);
    expect(keyed('exposure', 3, 'Enter', false)).toBeNull();
    expect(FINE).toBe(0.1);
  });
});

describe('the Photo tab', () => {
  it('shows the sliders of the node of the Photo tab in their groups, and 0 where the photo has none', async () => {
    const given = engine();
    const view = mount(given, photoWith('p1', graded(tab('n3', { exposure: 0.5, clarity: -20 }))));
    await settle();
    expect(all('basic-group-balance').length + all('basic-group-tone').length + all('basic-group-presence').length).toBe(3);
    expect(within(the('basic-group-tone')).getAllByRole('slider').map(each => each.getAttribute('aria-label')))
      .toEqual(['Exposure', 'Contrast', 'Highlights', 'Shadows', 'Whites', 'Blacks']);
    expect(field('exposure').value).toBe('+0.50');
    expect(field('clarity').value).toBe('-20');
    expect(track('exposure').getAttribute('aria-valuenow')).toBe('0.5');
    expect(track('exposure').getAttribute('aria-valuetext')).toBe('+0.50');
    expect(the('basic-exposure').dataset.changed).toBe('true');
    expect(the('basic-contrast').dataset.changed).toBeUndefined();
    view.unmount();
    mount(given, photoWith('p2', emptyGrade()), [], zhCN);
    await settle();
    expect(all('photo-tab')).toHaveLength(1);
    expect(field('exposure').value).toBe('0.00');
    expect(track('temperature').getAttribute('aria-label')).toBe('色温');
    expect(the('basic-group-presence').querySelector('h3')!.textContent).toBe('质感');
  });

  it('says to choose a photo where there is none', () => {
    mount(engine(), null);
    expect(the('basic-empty').textContent).toBe(en.hint.studio.photoPage.noPhoto);
  });

  it('sends a drag as one gesture of set_photo_basic to every photo chosen, the same value to each, one step', async () => {
    const given = engine();
    const first = photoWith('p1', graded(tab('n3', { exposure: 0.5 })));
    const second = photoWith('p2', emptyGrade());
    mount(given, first, [first, second]);
    await settle();
    expect(the('basic-chosen').textContent).toBe(en.label.studio.media.selected(2));
    // Down on the thumb, then 20 pixels right: Exposure moves by 20 × 10 / 200 = 1.
    const thumb = track('exposure').querySelector('.photo-slider-thumb')!;
    fireEvent.pointerDown(thumb, { button: 0, clientX: 100, pointerId: 1 });
    fireEvent.pointerMove(track('exposure'), { clientX: 120, pointerId: 1 });
    await settle();
    expect(field('exposure').value).toBe('+1.50');
    // With Shift, a tenth as far.
    fireEvent.pointerMove(track('exposure'), { clientX: 140, pointerId: 1, shiftKey: true });
    await settle();
    expect(field('exposure').value).toBe('+1.60');
    fireEvent.pointerUp(track('exposure'), { clientX: 140, pointerId: 1 });
    await settle();
    const sent = given.calls('transaction.apply');
    expect(sent.length).toBeGreaterThanOrEqual(2);
    // Every transaction of the drag is of one gesture, the last its end; each sets both photos.
    const ids = new Set(sent.map(each => (each.gesture as { id: string }).id));
    expect(ids.size).toBe(1);
    expect(sent.at(-1)!.gesture).toMatchObject({ end: true });
    expect(sent.at(-1)!.ops).toEqual([
      { edit: 'set_photo_basic', photo: 'p1', settings: { exposure: 1.6 } },
      { edit: 'set_photo_basic', photo: 'p2', settings: { exposure: 1.6 } },
    ]);
    expect(sent.every(each => each.revision === 3)).toBe(true);
  });

  it('puts the value where the track is clicked, and back to 0 where it is double-clicked', async () => {
    const given = engine();
    const view = mount(given, photoWith('p1', graded(tab('n3', { contrast: 10 }))));
    await settle();
    fireEvent.pointerDown(track('contrast'), { button: 0, clientX: 150, pointerId: 2 });
    fireEvent.pointerUp(track('contrast'), { clientX: 150, pointerId: 2 });
    await settle();
    expect(given.calls('transaction.apply').at(-1)!.ops).toEqual([{ edit: 'set_photo_basic', photo: 'p1', settings: { contrast: 50 } }]);
    view.catchUp();
    fireEvent.doubleClick(track('contrast').querySelector('.photo-slider-thumb')!);
    await settle();
    expect(given.calls('transaction.apply').at(-1)!.ops).toEqual([{ edit: 'set_photo_basic', photo: 'p1', settings: { contrast: 0 } }]);
    // The name, double-clicked, too; nothing where it is at 0 already.
    const before = given.calls('transaction.apply').length;
    fireEvent.doubleClick(the('basic-saturation').querySelector('label')!);
    await settle();
    expect(given.calls('transaction.apply')).toHaveLength(before);
  });

  it('steps by a run of keys as one step, and takes a value typed into its field', async () => {
    const given = engine();
    const view = mount(given, photoWith('p1', emptyGrade()));
    await settle();
    track('shadows').focus();
    for (const shiftKey of [false, false, true]) fireEvent.keyDown(track('shadows'), { key: 'ArrowRight', shiftKey });
    fireEvent.keyUp(track('shadows'), { key: 'ArrowRight' });
    await settle();
    const sent = given.calls('transaction.apply');
    expect(new Set(sent.map(each => (each.gesture as { id: string }).id)).size).toBe(1);
    expect(sent.at(-1)).toMatchObject({ ops: [{ edit: 'set_photo_basic', photo: 'p1', settings: { shadows: 2.1 } }], gesture: { end: true } });
    // A key that is the slider's goes no further: the filmstrip is not stepped by it.
    const arrow = new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true, cancelable: true });
    act(() => { track('shadows').dispatchEvent(arrow); });
    expect(arrow.defaultPrevented).toBe(true);
    fireEvent.keyUp(track('shadows'), { key: 'ArrowLeft' });
    await settle();
    view.catchUp();
    // Typed: Enter sets it, kept to its bounds; Escape puts it back.
    field('whites').focus();
    fireEvent.change(field('whites'), { target: { value: '+250' } });
    fireEvent.keyDown(field('whites'), { key: 'Enter' });
    await settle();
    expect(given.calls('transaction.apply').at(-1)!.ops).toEqual([{ edit: 'set_photo_basic', photo: 'p1', settings: { whites: 100 } }]);
    const count = given.calls('transaction.apply').length;
    fireEvent.change(field('blacks'), { target: { value: '30' } });
    fireEvent.keyDown(field('blacks'), { key: 'Escape' });
    fireEvent.blur(field('blacks'));
    await settle();
    expect(given.calls('transaction.apply')).toHaveLength(count);
    expect(field('blacks').value).toBe('0');
  });

  it('leaves Enter and Escape in the field of a slider to an input method that is putting a number together', async () => {
    const given = engine();
    mount(given, photoWith('p1', emptyGrade()));
    await settle();
    field('whites').focus();
    fireEvent.change(field('whites'), { target: { value: '+20' } });
    fireEvent.keyDown(field('whites'), composing('Enter'));
    await settle();
    expect(given.calls('transaction.apply')).toEqual([]);
    fireEvent.keyDown(field('whites'), composing('Escape'));
    expect(field('whites').value).toBe('+20');
    fireEvent.keyDown(field('whites'), { key: 'Enter' });
    await settle();
    expect(given.calls('transaction.apply').at(-1)!.ops).toEqual([{ edit: 'set_photo_basic', photo: 'p1', settings: { whites: 20 } }]);
  });

  it('marks the sliders that the last preset set while it is as it left them', async () => {
    const applied: AppliedPreset = {
      preset: 'builtin:film_warm', name: 'Warm Film', amount: 60, look: { basic: { temperature: 10, saturation: -8 } },
      base: { temperature: 0, saturation: 0 },
    };
    const live = graded(tab('n3', { temperature: presetMix(0, 10, 60, -100, 100), saturation: presetMix(0, -8, 60, -100, 100) }));
    const view = mount(engine(), photoWith('p1', live, applied), [], zhCN);
    await settle();
    expect(all('basic-mark-temperature')).toHaveLength(1);
    expect(all('basic-mark-saturation')).toHaveLength(1);
    expect(all('basic-mark-exposure')).toHaveLength(0);
    expect(the('basic-mark-temperature').getAttribute('aria-label')).toBe(`${zhCN.label.studio.photoPage.basic.setByPreset}: 暖调胶片`);
    view.unmount();
    // Changed by hand: no more.
    mount(engine(), photoWith('p1', graded(tab('n3', { temperature: 3 })), applied));
    await settle();
    expect(all('basic-mark-temperature')).toHaveLength(0);
  });

  it('resets every slider of the photos chosen once that is confirmed, as one step', async () => {
    const given = engine();
    const first = photoWith('p1', graded(tab('n3', { exposure: 1 })));
    const second = photoWith('p2', emptyGrade());
    const third = photoWith('p3', graded(tab('n9', { dehaze: 20 })));
    const view = mount(given, first, [first, second, third]);
    await settle();
    fireEvent.click(the('basic-reset-all'));
    expect(the('basic-reset-words').textContent).toBe(en.hint.studio.photoPage.basic.resetAll);
    fireEvent.click(the('basic-reset-confirm'));
    await settle();
    const zeros = {
      temperature: 0, tint: 0, exposure: 0, contrast: 0, highlights: 0, shadows: 0, whites: 0, blacks: 0, texture: 0, clarity: 0, dehaze: 0,
      vibrance: 0, saturation: 0,
    };
    expect(view.onApply).toHaveBeenCalledTimes(1);
    expect(view.onApply).toHaveBeenCalledWith([
      { edit: 'set_photo_basic', photo: 'p1', settings: zeros }, { edit: 'set_photo_basic', photo: 'p3', settings: zeros },
    ]);
    view.unmount();
    // Nothing to reset: the button is off.
    mount(given, second, [second]);
    expect((the('basic-reset-all') as HTMLButtonElement).disabled).toBe(true);
  });

  it('cannot move the sliders of a node of the Photo tab that is locked', async () => {
    const given = engine();
    mount(given, photoWith('p1', graded(tab('n3', { exposure: 1 }, true))));
    await settle();
    expect(the('basic-locked').textContent).toBe(en.hint.studio.photoPage.basic.locked);
    expect(track('exposure').getAttribute('aria-disabled')).toBe('true');
    expect(field('exposure').disabled).toBe(true);
    fireEvent.keyDown(track('exposure'), { key: 'ArrowRight' });
    fireEvent.doubleClick(track('exposure'));
    await settle();
    expect(given.calls('transaction.apply')).toEqual([]);
  });

  it('shows the histogram of the photo a moment after its look changes, and none where the engine draws none', async () => {
    vi.useFakeTimers();
    const given = engine();
    const view = mount(given, photoWith('p1', emptyGrade()));
    expect(all('basic-histogram')).toHaveLength(0);
    await act(async () => { await vi.advanceTimersByTimeAsync(HISTOGRAM_MS); });
    await settle();
    expect(given.calls('scopes.statistics')).toEqual([{ photo: 'p1', bins: HISTOGRAM_BINS }]);
    expect(all('basic-histogram')).toHaveLength(1);
    expect(the('basic-histogram').querySelectorAll('polyline')).toHaveLength(3);
    view.unmount();
    const none = engine('none');
    mount(none, photoWith('p1', emptyGrade()));
    await act(async () => { await vi.advanceTimersByTimeAsync(HISTOGRAM_MS); });
    await settle();
    expect(none.calls('scopes.statistics')).toHaveLength(1);
    expect(all('basic-histogram')).toHaveLength(0);
  });
});
