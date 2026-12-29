// @vitest-environment jsdom
/**
 * The presets of the Photo page (P7 of the photo plan): what the copy works out as the engine does (the amount of a slider, a
 * node at an amount, whether the last preset applied is as it left it), what the panel works out (names, groups, copies, what a
 * refusal says, the thumbnails asked for together), and the Presets panel: its cards and groups, a click that applies a preset to
 * the photos chosen, the amount of the last preset, the pointer resting on a card, and saving, renaming, duplicating, deleting,
 * importing and exporting presets.
 */
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import type { EngineBridge } from '../src/bridge';
import { en } from '../src/messages/en';
import { zhCN } from '../src/messages/zh-CN';
import {
  EngineError, emptyGrade, FULL_AMOUNT, newPhoto, presetIsLive, presetMix, presetNodeAt, type AppliedPreset, type EngineEvent, type Grade,
  type GradeNode, type Photo, type PhotoPreset,
} from '../src/studio/engine';
import { HOVER_MS, PresetsPanel } from '../src/studio/photo/PresetsPanel';
import {
  appliedName, copyName, presetName, presetNameValid, presetProblem, PresetPreviews, presetsShown,
} from '../src/studio/photo/presets';
import { likeABrowser } from './mounted';

/** The elements marked `name` (`data-test`) within `root`, and the one of them where there is exactly one. */
const all = (name: string, root: ParentNode = document) => [...root.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const the = (name: string, root: ParentNode = document) => {
  const found = all(name, root);
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const settle = () => act(async () => { for (let i = 0; i < 40; i++) await Promise.resolve(); });
beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.useRealTimers(); delete document.body.dataset.overlay; });

/** A corrector as the engine writes a new one, `id`, its saturation `saturation` and its Key Output Gain `gain`. */
function corrector(id: string, saturation: number, gain = 1): GradeNode {
  const wheel = (value: number) => ({ y: value, r: value, g: value, b: value });
  const rgb = (value: number) => ({ r: value, g: value, b: value });
  const curve = () => ({ points: [[0, 0], [1, 1]] as [number, number][], intensity: 100 });
  return {
    id, kind: 'corrector', label: '', enabled: true, locked: false, pos: null,
    params: {
      primaries: {
        lift: wheel(0), gamma: wheel(0), gain: wheel(1), offset: rgb(25), contrast: 1, pivot: 0.435, saturation, hue: 50, lum_mix: 100,
        temperature: 0, tint: 0, color_boost: 0, midtone_detail: 0, shadows: 0, highlights: 0,
      },
      log: { shadow: rgb(0), midtone: rgb(0), highlight: rgb(0), low_range: 0.333, high_range: 0.55 },
      curves: { ganged: true, y: curve(), r: curve(), g: curve(), b: curve() },
      hsl: { hue_vs_hue: [], hue_vs_sat: [], hue_vs_lum: [], lum_vs_sat: [], sat_vs_sat: [], sat_vs_lum: [] },
      lut: null,
      soft_clip: { low: rgb(0), high: rgb(100), low_soft: rgb(0), high_soft: rgb(0) },
      key: {
        input: { invert: false, matte: true, gain: 1, offset: 0 }, output: { invert: false, gain, offset: 0 },
        qualifier: { invert: false, matte: true, gain: 1, offset: 0 }, input_blur: { radius: 0, ratio: 0.5 },
      },
      shot_match: null, qualifier: null, windows: [],
    },
  } as unknown as GradeNode;
}

/** A node of the Photo tab `id` with Exposure and Contrast. */
function photoNode(id: string, exposure: number, contrast: number): GradeNode {
  return {
    id, kind: 'photo', label: '', enabled: true, locked: false, pos: null,
    params: {
      temperature: 0, tint: 0, exposure, contrast, highlights: 0, shadows: 0, whites: 0, blacks: 0, texture: 0, clarity: 0, dehaze: 0,
      vibrance: 0, saturation: 0,
    },
  };
}

/** A grade of `nodes` one after another, from the source to the output. */
function serial(nodes: GradeNode[]): Grade {
  const links = [];
  let from = 'source';
  for (const node of nodes) { links.push({ from, to: node.id, kind: 'rgb' as const, input: 0 }); from = node.id; }
  links.push({ from, to: 'output', kind: 'rgb' as const, input: 0 });
  return { nodes, links };
}

/** The preset that sets Exposure to 1 and Contrast to 40 and puts the corrector n31 of saturation 70 after the grade, at `amount`. */
function applied(amount: number): AppliedPreset {
  return {
    preset: 'builtin:film_warm', name: 'Warm Film', amount,
    look: { basic: { exposure: 1, contrast: 40 }, grade: serial([corrector('n31', 70)]) },
    base: { exposure: 0.25, contrast: 0 },
  };
}

/** A grade as applying `applied(amount)` to the photo's own (Exposure 0.25, its corrector n4) makes it. */
function made(amount: number): Grade {
  const tab = photoNode('n3', presetMix(0.25, 1, amount, -5, 5), presetMix(0, 40, amount, -100, 100));
  return amount <= 0 ? serial([tab, corrector('n4', 60)]) : serial([tab, corrector('n4', 60), presetNodeAt(corrector('n31', 70), amount)]);
}

describe('what the copy works out of a preset, as the engine does', () => {
  it('mixes a slider from where it was, exactly at 0 and 100 and within its bounds between', () => {
    const values = [-100, -37.3, -0.1, 0, 0.1, 1 / 3, 12.5, 99.999, 100];
    for (const base of values) {
      for (const value of values) {
        expect(Object.is(presetMix(base, value, 0, -100, 100), base)).toBe(true);
        expect(Object.is(presetMix(base, value, FULL_AMOUNT, -100, 100), value)).toBe(true);
        for (const amount of [0.01, 33, 50, 99.99]) {
          const mixed = presetMix(base, value, amount, -100, 100);
          expect(mixed).toBeGreaterThanOrEqual(Math.min(base, value) - 1e-9);
          expect(mixed).toBeLessThanOrEqual(Math.max(base, value) + 1e-9);
        }
      }
    }
    // The doubles of the engine, in its order: (1 − a) · base + a · value.
    expect(presetMix(-20, 40, 50, -100, 100)).toBe(10);
    expect(presetMix(0.25, 1, 30, -5, 5)).toBe(0.7 * 0.25 + 0.3 * 1);
    expect(presetMix(100, 100, 30, -100, 100)).toBeLessThanOrEqual(100);
  });

  it('weakens a corrector by its Key Output Gain, and leaves a mixer as it is', () => {
    const node = corrector('a', 70, 0.8);
    expect(presetNodeAt(node, FULL_AMOUNT)).toStrictEqual(node);
    const half = presetNodeAt(node, 50);
    expect(half.kind === 'corrector' && half.params.key.output.gain).toBe(0.4);
    expect(node.kind === 'corrector' && node.params.key.output.gain).toBe(0.8);
    const mixer: GradeNode = { id: 'm', kind: 'layer_mixer', label: '', enabled: true, params: { inputs: 2, composite: 'normal' } };
    expect(presetNodeAt(mixer, 10)).toBe(mixer);
  });

  it('tells whether the last preset is as it left it, its sliders to the bit and its nodes by their settings', () => {
    for (const amount of [0, 30, 60, FULL_AMOUNT]) expect(presetIsLive(made(amount), applied(amount))).toBe(true);
    // Another slider, the photo's own corrector, the preset's node disabled or moved: still.
    const other = made(60);
    const tab = photoNode('n3', presetMix(0.25, 1, 60, -5, 5), presetMix(0, 40, 60, -100, 100));
    if (tab.kind === 'photo') tab.params.saturation = 30;
    other.nodes[0] = tab;
    other.nodes[1] = corrector('n4', 10);
    other.nodes[2] = { ...other.nodes[2], enabled: false, pos: { x: 400, y: 20 } };
    expect(presetIsLive(other, applied(60))).toBe(true);
    // A slider of the preset moved by hand, its node set otherwise, or taken away: no more.
    const slider = made(60);
    slider.nodes[0] = photoNode('n3', 0.9, presetMix(0, 40, 60, -100, 100));
    expect(presetIsLive(slider, applied(60))).toBe(false);
    const node = made(60);
    node.nodes[2] = presetNodeAt(corrector('n31', 71), 60);
    expect(presetIsLive(node, applied(60))).toBe(false);
    expect(presetIsLive(serial(made(60).nodes.slice(0, 2)), applied(60))).toBe(false);
    // At 0 its nodes are not there; one of them there is not the preset's doing.
    expect(presetIsLive(made(60), applied(0))).toBe(false);
    // A grade with no node of the Photo tab reads its sliders as 0.
    const plain: AppliedPreset = { ...applied(0), base: { exposure: 0, contrast: 0 } };
    expect(presetIsLive(emptyGrade(), plain)).toBe(true);
  });
});

const BUILTINS: PhotoPreset[] = [
  { id: 'builtin:portrait_soft', name: 'Soft Light', builtin: true, category: 'portrait', look: { basic: { exposure: 0.15 } } },
  { id: 'builtin:film_warm', name: 'Warm Film', builtin: true, category: 'film', look: { basic: { temperature: 10 } } },
  { id: 'builtin:bw_classic', name: 'Classic B&W', builtin: true, category: 'bw', look: { basic: { saturation: -100 } } },
];
const MINE: PhotoPreset = { id: 'pp1', name: 'Mine', builtin: false, category: 'user', look: { basic: { exposure: 1 } } };

describe('what the panel works out', () => {
  it('names the studio\'s presets in the language of the page, and the user\'s by their own names', () => {
    const names = zhCN.label.studio.photoPage.presets.names;
    expect(presetName(BUILTINS[1], names)).toBe('暖调胶片');
    expect(presetName(MINE, names)).toBe('Mine');
    expect(presetName({ id: 'builtin:unknown', name: 'Unknown Look', builtin: true }, names)).toBe('Unknown Look');
    expect(appliedName('builtin:bw_classic', 'Classic B&W', names)).toBe('经典黑白');
    expect(appliedName('pp4', 'My Film', names)).toBe('My Film');
  });

  it('shows every preset, a group of the studio\'s, or the user\'s', () => {
    const all = [...BUILTINS, MINE];
    expect(presetsShown(all, 'all')).toEqual(all);
    expect(presetsShown(all, 'film').map(preset => preset.id)).toEqual(['builtin:film_warm']);
    expect(presetsShown(all, 'user')).toEqual([MINE]);
    expect(presetsShown(all, 'vintage')).toEqual([]);
  });

  it('names a copy so that no preset of the user\'s has its name', () => {
    expect(copyName('Warm Film', 'copy', BUILTINS)).toBe('Warm Film copy');
    const taken = [...BUILTINS, { ...MINE, name: 'Warm Film copy' }, { ...MINE, id: 'pp2', name: 'Warm Film copy (2)' }];
    expect(copyName('Warm Film', 'copy', taken)).toBe('Warm Film copy (3)');
    expect([...copyName('x'.repeat(100), 'copy', [])].length).toBe(100);
    expect(presetNameValid('  Mine ')).toBe(true);
    expect(presetNameValid('   ')).toBe(false);
    expect(presetNameValid('x'.repeat(101))).toBe(false);
    expect(presetNameValid('a\nb')).toBe(false);
  });

  it('says a refusal of the library in the words of the page', () => {
    const said = en.hint.studio.photoPage.presets;
    const refusal = (data: Record<string, unknown>) => new EngineError({ code: -32001, message: 'refused', data });
    expect(presetProblem(said, refusal({ reason: 'name_taken', name: 'Mine' }))).toBe(said.nameTaken);
    expect(presetProblem(said, refusal({ reason: 'out_of_range', what: 'name' }))).toBe(said.nameInvalid);
    expect(presetProblem(said, refusal({ reason: 'out_of_range', what: 'look' }))).toBe(said.nothingToKeep);
    expect(presetProblem(said, refusal({ reason: 'builtin' }))).toBe(said.builtin);
    expect(presetProblem(said, refusal({ reason: 'photo_presets' }))).toBe(said.library);
    expect(presetProblem(said, refusal({ reason: 'out_of_range', what: 'preset_changed' }))).toBe(said.changed);
    expect(presetProblem(said, refusal({ reason: 'other' }))).toBe('refused');
    expect(presetProblem(said, new Error('gone'))).toBe('gone');
  });

  it('asks for the thumbnails of a photo together, once they rest, and keeps each by the look of the photo', async () => {
    vi.useFakeTimers();
    const call = vi.fn(async (_method: string, params?: Record<string, unknown>) => ({
      ok: true, result: { thumbnails: (params!.presets as string[]).map(preset => (preset === 'gone'
        ? { preset, error: { code: -32602, message: 'there is no photo preset gone' } }
        : { preset, photo: 'p1', version: 0, width: 128, height: 85, png: `${preset}-png` })) },
    }));
    const previews = new PresetPreviews({ call } as unknown as EngineBridge, { width: 128, height: 88 });
    const first = previews.picture('p1', 'look-1', 'builtin:film_warm');
    const second = previews.picture('p1', 'look-1', 'builtin:bw_classic');
    const gone = previews.picture('p1', 'look-1', 'gone');
    expect(previews.picture('p1', 'look-1', 'builtin:film_warm')).toBe(first);
    expect(call).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(PresetPreviews.SETTLE_MS);
    expect(call).toHaveBeenCalledTimes(1);
    expect(call.mock.calls[0]).toEqual(['photo.preset_thumbnails',
      { photo: 'p1', presets: ['builtin:film_warm', 'builtin:bw_classic', 'gone'], width: 128, height: 88 }]);
    await expect(first).resolves.toBe('data:image/png;base64,builtin:film_warm-png');
    await expect(second).resolves.toBe('data:image/png;base64,builtin:bw_classic-png');
    await expect(gone).rejects.toThrow('there is no photo preset gone');
    // Another look of the photo is asked for again; the one that failed too.
    void previews.picture('p1', 'look-2', 'builtin:film_warm');
    void previews.picture('p1', 'look-1', 'gone').catch(() => {});
    await vi.advanceTimersByTimeAsync(PresetPreviews.SETTLE_MS);
    expect(call).toHaveBeenCalledTimes(3);
  });
});

/** A photo `id` of m1 whose current version has `grade` and, where given, the last preset `preset`. */
function photoWith(id: string, grade: Grade, preset?: AppliedPreset): Photo {
  const photo: Photo = { ...newPhoto('m1'), id };
  photo.versions = [{ ...photo.versions[0], grade, ...(preset ? { preset } : {}) }];
  return photo;
}

/** An engine of presets: it lists the studio's and the user's, applies, saves and changes them as asked, and draws their thumbnails. */
function presetEngine() {
  let presets = [...BUILTINS, MINE];
  const listeners = new Set<(event: EngineEvent) => void>();
  const call = vi.fn(async (method: string, params?: Record<string, unknown>): Promise<unknown> => {
    if (method === 'photo_presets.list') return { ok: true, result: { presets } };
    if (method === 'photo.preset_thumbnails') {
      return { ok: true, result: { thumbnails: (params!.presets as string[]).map(preset => ({ preset, photo: params!.photo, version: 0, width: 128, height: 85, png: preset })) } };
    }
    if (method === 'photo_presets.rename') {
      presets = presets.map(preset => (preset.id === params!.preset ? { ...preset, name: String(params!.name) } : preset));
    }
    if (method === 'photo_presets.delete') presets = presets.filter(preset => preset.id !== params!.preset);
    return { ok: true, result: {} };
  });
  const bridge = {
    call,
    onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    importPhotoPresets: vi.fn(async () => ({ ok: true, result: { imported: [] } })),
    exportPhotoPresets: vi.fn(async () => ({ ok: true, result: { path: 'C:/p.json', presets: 1 } })),
  };
  return {
    bridge, call,
    calls: (method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params),
    changed: () => act(() => { listeners.forEach(listener => listener({ kind: 'notification', session: 1, method: 'photo_presets.changed', params: {} })); }),
  };
}

function panel(engine: ReturnType<typeof presetEngine>, photo: Photo | null, targets: Photo[] = photo ? [photo] : [], messages = en) {
  const onTry = vi.fn();
  const onProblem = vi.fn();
  const view = render(<Words.Provider value={messages}>
    <PresetsPanel bridge={engine.bridge as never} session={1} revision={3} language="en" photo={photo} picture={undefined} colour=""
      targets={targets} onTry={onTry} onProblem={onProblem} />
  </Words.Provider>);
  return { ...view, onTry, onProblem };
}

const cards = () => all('preset-card');

describe('the Presets panel', () => {
  it('shows the studio\'s presets in their groups and the user\'s, each a card of the photo drawn with it', async () => {
    const engine = presetEngine();
    vi.useFakeTimers();
    panel(engine, photoWith('p1', emptyGrade()), undefined, zhCN);
    await settle();
    expect(cards().map(card => card.dataset.preset)).toEqual(['builtin:portrait_soft', 'builtin:film_warm', 'builtin:bw_classic', 'pp1']);
    expect(cards()[1].textContent).toContain('暖调胶片');
    expect([...document.querySelectorAll('.photo-preset-group-name')].map(name => name.textContent)).toEqual(['人像', '风景', '胶片', '日系', '黑白', '复古', '我的预设']);
    // Asked for once they rest.
    expect(engine.calls('photo.preset_thumbnails')).toEqual([]);
    await act(async () => { await vi.advanceTimersByTimeAsync(PresetPreviews.SETTLE_MS); });
    await settle();
    expect(engine.calls('photo.preset_thumbnails')[0]).toMatchObject({ photo: 'p1', presets: ['builtin:portrait_soft', 'builtin:film_warm', 'builtin:bw_classic', 'pp1'] });
    expect(cards()[1].querySelector('img')?.getAttribute('src')).toBe('data:image/png;base64,builtin:film_warm');
    // A group alone.
    fireEvent.change(the('preset-filter'), { target: { value: 'film' } });
    expect(cards().map(card => card.dataset.preset)).toEqual(['builtin:film_warm']);
    fireEvent.change(the('preset-filter'), { target: { value: 'user' } });
    expect(cards().map(card => card.dataset.preset)).toEqual(['pp1']);
  });

  it('applies a preset clicked to the photos chosen, and says so where no photo is', async () => {
    const engine = presetEngine();
    const first = photoWith('p1', emptyGrade());
    const view = panel(engine, first, [first, photoWith('p2', emptyGrade())]);
    await settle();
    fireEvent.click(cards()[2]);
    await settle();
    expect(engine.calls('photo_presets.apply')).toEqual([{ preset: 'builtin:bw_classic', photos: ['p1', 'p2'] }]);
    view.unmount();
    panel(engine, null);
    await settle();
    expect(the('preset-no-photo').textContent).toBe(en.hint.studio.photoPage.presets.noPhoto);
    expect(cards().every(card => (card as HTMLButtonElement).disabled)).toBe(true);
    expect((the('preset-save') as HTMLButtonElement).disabled).toBe(true);
  });

  it('moves the amount of the last preset applied, of each photo chosen that has it as it left it, a step at a time', async () => {
    const engine = presetEngine();
    const first = photoWith('p1', made(60), applied(60));
    const second = photoWith('p2', made(60), applied(60));
    const changed = photoWith('p3', made(30), applied(60));
    panel(engine, first, [first, second, changed]);
    await settle();
    expect(the('preset-applied').textContent).toBe('Warm Film');
    expect(the('preset-amount-value').textContent).toBe('60%');
    const amount = the('preset-amount') as HTMLInputElement;
    expect(amount.disabled).toBe(false);
    expect(cards().map(card => card.getAttribute('aria-pressed'))).toEqual(['false', 'true', 'false', 'false']);
    // A key: one step.
    fireEvent.change(amount, { target: { value: '40' } });
    await settle();
    expect(engine.calls('transaction.apply')).toEqual([{
      revision: 3, ops: [{ edit: 'set_photo_preset_amount', photos: ['p1', 'p2'], amount: 40 }], gesture: expect.objectContaining({ end: true }),
    }]);
    expect(the('preset-amount-value').textContent).toBe('40%');
  });

  it('keeps the amount as it is once the look was changed by hand, and says why', async () => {
    const engine = presetEngine();
    panel(engine, photoWith('p1', made(30), applied(60)));
    await settle();
    expect((the('preset-amount') as HTMLInputElement).disabled).toBe(true);
    expect(the('preset-amount-said').textContent).toBe(en.hint.studio.photoPage.presets.changed);
  });

  it('shows the preset that the pointer rests on, on the viewer, and the photo again as it leaves', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const engine = presetEngine();
    const view = panel(engine, photoWith('p1', emptyGrade()));
    await settle();
    fireEvent.mouseEnter(cards()[0]);
    fireEvent.mouseLeave(cards()[0]);
    await act(async () => { await vi.advanceTimersByTimeAsync(HOVER_MS); });
    expect(view.onTry).not.toHaveBeenCalled();
    fireEvent.mouseEnter(cards()[1]);
    await act(async () => { await vi.advanceTimersByTimeAsync(HOVER_MS); });
    expect(view.onTry).toHaveBeenLastCalledWith('builtin:film_warm');
    fireEvent.mouseLeave(cards()[1]);
    expect(view.onTry).toHaveBeenLastCalledWith(null);
  });

  it('saves the look of the current version as a preset, of the parts chosen', async () => {
    const engine = presetEngine();
    panel(engine, photoWith('p1', serial([photoNode('n3', 1, 0), corrector('n4', 60)])));
    await settle();
    fireEvent.click(the('preset-save'));
    const save = the('preset-save-confirm') as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    fireEvent.change(the('preset-save-name'), { target: { value: '  Evening  ' } });
    expect((the('preset-save-grade') as HTMLInputElement).checked).toBe(true);
    fireEvent.click(the('preset-save-grade'));
    fireEvent.click(save);
    await settle();
    expect(engine.calls('photo_presets.save')).toEqual([{ name: 'Evening', photo: 'p1', parts: { sliders: true, grade: false } }]);
    expect(all('preset-save-confirm')).toEqual([]);
  });

  it('keeps the nodes off where the version has none but its node of the Photo tab', async () => {
    const engine = presetEngine();
    panel(engine, photoWith('p1', serial([photoNode('n3', 1, 0)])));
    await settle();
    fireEvent.click(the('preset-save'));
    const grade = the('preset-save-grade') as HTMLInputElement;
    expect(grade.checked).toBe(false);
    expect(grade.disabled).toBe(true);
  });

  it('renames, duplicates, exports and deletes a preset of the user\'s, and duplicates and exports one of the studio\'s', async () => {
    const engine = presetEngine();
    panel(engine, photoWith('p1', emptyGrade()));
    await settle();
    const more = (preset: string) => the('preset-more', cards().find(card => card.dataset.preset === preset)!.closest('li')!);
    // The studio's: no rename and no delete.
    fireEvent.click(more('builtin:film_warm'));
    const menu = the('preset-menu');
    expect(within(menu).getAllByRole('menuitem').map(item => item.dataset.test)).toEqual(['preset-duplicate', 'preset-export']);
    fireEvent.click(the('preset-duplicate', menu));
    await settle();
    expect(engine.calls('photo_presets.duplicate')).toEqual([{ preset: 'builtin:film_warm', name: 'Warm Film copy' }]);
    // The user's.
    fireEvent.click(more('pp1'));
    fireEvent.click(the('preset-rename'));
    fireEvent.change(the('preset-rename-name'), { target: { value: 'Mine at dusk' } });
    fireEvent.click(the('preset-rename-confirm'));
    await settle();
    expect(engine.calls('photo_presets.rename')).toEqual([{ preset: 'pp1', name: 'Mine at dusk' }]);
    await engine.changed();
    await settle();
    expect(cards().find(card => card.dataset.preset === 'pp1')!.textContent).toContain('Mine at dusk');
    fireEvent.click(more('pp1'));
    fireEvent.click(the('preset-export'));
    await settle();
    expect(engine.bridge.exportPhotoPresets).toHaveBeenCalledWith({ language: 'en', presets: ['pp1'], name: 'Mine at dusk' });
    expect(the('preset-note').textContent).toBe(en.hint.studio.photoPage.presets.exported);
    // Deleting asks first; Cancel deletes nothing.
    fireEvent.click(more('pp1'));
    fireEvent.click(the('preset-delete'));
    expect(the('preset-delete-words').textContent).toBe('Mine at dusk');
    fireEvent.click(screen.getByRole('button', { name: en.label.cancel }));
    expect(engine.calls('photo_presets.delete')).toEqual([]);
    fireEvent.click(more('pp1'));
    fireEvent.click(the('preset-delete'));
    fireEvent.click(the('preset-delete-confirm'));
    await settle();
    expect(engine.calls('photo_presets.delete')).toEqual([{ preset: 'pp1' }]);
    await engine.changed();
    await settle();
    expect(the('preset-none-mine').textContent).toBe(en.hint.studio.photoPage.presets.noneMine);
  });

  it('lays the menu of a card over the window under its "…", which the list of the cards does not clip, and a press of the "…" closes it', async () => {
    const engine = presetEngine();
    panel(engine, photoWith('p1', emptyGrade()));
    await settle();
    const item = cards().find(card => card.dataset.preset === 'builtin:film_warm')!.closest('li')!;
    const more = the('preset-more', item);
    vi.spyOn(more, 'getBoundingClientRect').mockReturnValue({
      left: 300, top: 180, right: 320, bottom: 200, width: 20, height: 20, x: 300, y: 180, toJSON() {},
    } as DOMRect);
    fireEvent.pointerDown(more);
    fireEvent.click(more);
    const menu = the('preset-menu');
    expect(menu.parentElement).toBe(document.body);
    expect(menu.closest('[data-test="photo-presets"]')).toBeNull();
    expect([menu.style.left, menu.style.top]).toEqual(['300px', '200px']);
    expect(more.getAttribute('aria-expanded')).toBe('true');
    expect(document.activeElement).toBe(the('preset-duplicate', menu));
    // The "…" again puts it away, and does not open it anew.
    fireEvent.pointerDown(more);
    fireEvent.click(more);
    expect(all('preset-menu')).toEqual([]);
    expect(more.getAttribute('aria-expanded')).toBe('false');
    // A press elsewhere puts it away too.
    fireEvent.click(more);
    expect(all('preset-menu')).toHaveLength(1);
    fireEvent.pointerDown(document.body);
    expect(all('preset-menu')).toEqual([]);
  });

  it('imports presets from a file chosen in the dialog, and exports the user\'s', async () => {
    const engine = presetEngine();
    const view = panel(engine, photoWith('p1', emptyGrade()));
    await settle();
    fireEvent.click(the('preset-export-mine'));
    await settle();
    expect(engine.bridge.exportPhotoPresets).toHaveBeenCalledWith({ language: 'en', presets: ['pp1'], name: 'My presets' });
    fireEvent.click(the('preset-import'));
    await settle();
    expect(engine.bridge.importPhotoPresets).toHaveBeenCalledWith({ language: 'en' });
    expect(the('preset-note').textContent).toBe(en.hint.studio.photoPage.presets.imported);
    expect((the('preset-filter') as HTMLSelectElement).value).toBe('user');
    // A file that is not one of presets says so.
    engine.bridge.importPhotoPresets.mockResolvedValueOnce({
      ok: false, error: { code: -32002, message: 'not one', data: { reason: 'photo_presets' } },
    } as never);
    fireEvent.click(the('preset-import'));
    await settle();
    expect(view.onProblem).toHaveBeenLastCalledWith(en.hint.studio.photoPage.presets.notAFile, expect.anything());
  });

  it('says a refusal of the engine in the words of the page', async () => {
    const engine = presetEngine();
    engine.call.mockImplementation(async (method: string) => (method === 'photo_presets.list'
      ? { ok: true, result: { presets: BUILTINS } }
      : { ok: false, error: { code: -32001, message: 'taken', data: { reason: 'name_taken', name: 'Warm Film copy' } } }));
    const view = panel(engine, photoWith('p1', emptyGrade()));
    await settle();
    fireEvent.click(the('preset-more', cards()[1].closest('li')!));
    fireEvent.click(the('preset-duplicate'));
    await settle();
    expect(view.onProblem).toHaveBeenCalledWith(en.hint.studio.photoPage.presets.nameTaken, expect.anything());
  });
});
