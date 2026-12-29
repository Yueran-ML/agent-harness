// @vitest-environment jsdom
/**
 * The tool bar, the options bar, the AI actions, the Select menu and the photo menu of the Photo page (spec of 2026-11-27 §17.4):
 * what `photo/tools/optionControls.ts` works out apart from them (a control for each option, the bar and its keys, sliders,
 * percentages and colours), the jobs that the AI buttons and Super Resolution ask for, and the parts of the page on a bridge of
 * the test's, with the tool of the page (`usePhotoTool`) and its jobs (`useJobs`) as the page has them: the bar binds the tool
 * pressed, an option changed goes to the tool bound, the Pixels / Mask switch binds it again on the mask, the AI buttons ask for
 * the jobs of their kinds with the tool's mode and Object by a click binds the AI select tool, Modify and Color Range send their
 * `photo.select`, Super Resolution says what fits, and a job that lacks its model opens the AI models of the settings.
 *
 * Every number checked is worked out exactly (the sums of the controls are checked against themselves); none is a guessed bound.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Key } from '../src/app/keys';
import { Words } from '../src/app/locale';
import type { EngineBridge } from '../src/bridge';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import { fullCorrector } from '../src/studio/color/corrector';
import { qualifierAfter } from '../src/studio/color/qualifierPick';
import { emptyGrade, newQualifier, type EngineEvent, type Grade, type Media, type Photo, type PhotoLayer, type ViewPointer } from '../src/studio/engine';
import { useJobs } from '../src/studio/photo/jobs/useJobs';
import { copiedLayersOf } from '../src/studio/photo/layers/clipboard';
import {
  modelMissing, peopleJob, PEOPLE_PARTS, PhotoMenu, selectionJob, tooLargeHint, upscaleJob, useModelPrompt,
} from '../src/studio/photo/tools/AiActions';
import { ColorRangeDialog, sourceNodeOf, withEdits } from '../src/studio/photo/tools/ColorRangeDialog';
import { MODIFY_KINDS, MODIFY_PIXELS, MODIFY_WORDS, modifyPixels } from '../src/studio/photo/tools/ModifyDialog';
import {
  colourOf, controlsOf, hexOf, LIQUIFY_BRUSHES, modeOf, MODES, OPTION_CONTROLS, placeOf, shownOf, SLIDER_PLACES, TOOL_BAR, TOOL_KEYS, toolTitle,
  typedValue, valueAt, type NumberControl,
} from '../src/studio/photo/tools/optionControls';
import { selectItems, SelectMenu, type SelectRun } from '../src/studio/photo/tools/SelectMenu';
import { ToolBar } from '../src/studio/photo/tools/ToolBar';
import { ToolOptions } from '../src/studio/photo/tools/ToolOptions';
import { DEFAULT_OPTIONS, MASK_HARDNESS, TOOL_KINDS, toolKey } from '../src/studio/photo/tools/tools';
import { usePhotoTool } from '../src/studio/photo/tools/usePhotoTool';
import { composing } from './composing';
import { likeABrowser } from './mounted';

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); document.body.innerHTML = ''; });

const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });

const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const found = marked(name);
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const pressed = (name: string) => one(name).getAttribute('aria-pressed');
const checked = (name: string) => one(name).getAttribute('aria-checked');
const off = (name: string) => (one(name) as HTMLButtonElement).disabled;

/** A key as the page is told of it, from the way a tooltip writes it: `Ctrl+Shift+X`. */
function keyOfTitle(written: string): Key {
  const parts = written.split('+');
  const name = parts[parts.length - 1];
  return {
    key: name.toLowerCase(), code: `Key${name}`, shift: parts.includes('Shift'), ctrl: parts.includes('Ctrl'), alt: false, meta: false, repeat: false,
    composing: false,
  };
}

const HASH = 'a'.repeat(64);
const MASK = 'b'.repeat(64);
/** A layer of a version as the model writes it: a pixel layer of a set, or a layer of another kind, which the tools take by its kind. */
const stackLayer = (id: string, kind: string, given: Record<string, unknown> = {}) => ({
  id, content: kind === 'pixel' ? { kind, pixels: HASH } : { kind }, ...given,
}) as unknown as PhotoLayer;
/** The stack of the tests, from the bottom: a pixel layer with a mask, an adjustment layer, the grade layer. */
const LAYERS: readonly PhotoLayer[] = [stackLayer('y1', 'pixel', { mask: { pixels: MASK } }), stackLayer('y2', 'adjust'), stackLayer('grade', 'grade')];
/** A grade whose source goes into its first node. */
const GRADE = {
  nodes: [{ id: 'n1', label: '', enabled: true, kind: 'corrector', params: fullCorrector(undefined) }],
  links: [{ from: 'source', to: 'n1', kind: 'rgb', input: 0 }, { from: 'n1', to: 'output', kind: 'rgb', input: 0 }],
} as Grade;
const FRAME = { crop: null, angle: 0, turns: 0, flip_horizontal: false, flip_vertical: false };
/** The photo of the tests: its current version has the stack of the tests and a selection. */
const PHOTO = {
  id: 'p1', media: 'm1', version: 0, rating: 0, flag: 'none', label: null,
  versions: [{ name: 'Version 1', grade: GRADE, frame: FRAME, layers: LAYERS, selection: { mask: MASK } }],
} as unknown as Photo;
const WORDS = { Retouch: 'Retouch', Liquify: 'Liquify', Beauty: 'Beauty' };
/** The colour that goes into the first node of the photo's grade wherever the picker samples it. */
const COLOUR: [number, number, number] = [0.8, 0.3, 0.2];
/** How many pixels of the view are a pixel of the photo, as `viewer.photo` answers. */
const SCALE = 2;

/**
 * A bridge of the test's: it binds a tool with the next number, numbers the jobs asked for, selects, copies a layer, shows the
 * photo at `SCALE`, samples `COLOUR`, and tells what the test tells.
 */
function fakeBridge() {
  const listeners = new Set<(event: EngineEvent) => void>();
  let bound = 0;
  let jobs = 0;
  const call = vi.fn(async (method: string, params?: Record<string, unknown>) => {
    switch (method) {
      case 'photo.tool': {
        const tool = params?.tool as { kind: string } | null;
        return { ok: true as const, result: tool === null ? { binding: null, kind: null } : { binding: ++bound, kind: tool.kind } };
      }
      case 'photo.job':
        return { ok: true as const, result: { job: `pj${++jobs}` } };
      case 'photo.select':
        return { ok: true as const, result: { revision: 2, empty: false, bounds: [0, 0, 10, 10] } };
      case 'photo.selection.copy':
        return { ok: true as const, result: { layer: stackLayer('', 'pixel') } };
      case 'photo.tool.action':
        return { ok: true as const, result: { phase: 'idle' } };
      case 'viewer.photo':
        return { ok: true as const, result: { monitor: 'timeline', photo: 'p1', scale: SCALE } };
      case 'view.sample':
        return {
          ok: true as const, result: {
            monitor: 'timeline', photo: 'p1', frame: null, x: params?.x, y: params?.y, size: 3, width: 100, height: 100,
            region: { x: 0, y: 0, width: 3, height: 3 }, rgb: [0.5, 0.5, 0.5],
            node: { grade: { level: 'photo', photo: 'p1' }, node: 'n1', input: COLOUR, output: COLOUR, key: 1 },
          },
        };
      default:
        return { ok: true as const, result: {} };
    }
  });
  const bridge = { call, onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; } };
  const tell = (event: EngineEvent) => act(() => { for (const listener of [...listeners]) listener(event); });
  return { bridge, call, tell };
}
const calls = (call: ReturnType<typeof fakeBridge>['call'], method: string) => call.mock.calls.filter(([each]) => each === method).map(([, params]) => params);
const told = (method: string, params: Record<string, unknown>): EngineEvent => ({ kind: 'notification', session: 1, method, params });
const finished = (job: string, outcome: string, more: Record<string, unknown> = {}) =>
  told('photo.job.finished', { job, photo: 'p1', kind: 'subject', outcome, ...more });
/** What the pointer did on the picture of the view, at a point of the view. */
const pointer = (kind: ViewPointer['kind'], x: number, y: number) => told('view.pointer', {
  kind, monitor: 'timeline', button: kind === 'move' ? null : 'left', buttons: kind === 'up' ? [] : ['left'], x, y, inside: true,
  window: { x, y }, shift: false, ctrl: false, alt: false,
});

/**
 * The parts of the Photo page that this package makes, as the page puts them together: the Select menu and the photo menu of its
 * bar, Color Range where the page shows it, the options bar and the tool bar, over the tool and the jobs of the page.
 */
function Page({ bridge, layer = null, enabled = true, picture, onOpenSettings }: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  layer?: string | null;
  enabled?: boolean;
  picture?: Media;
  onOpenSettings?: (panel: 'ai') => void;
}) {
  const jobs = useJobs({ bridge, session: 1, onFailure: () => {} });
  const tool = usePhotoTool({
    bridge, session: 1, photo: 'p1', enabled, layers: LAYERS, layer, words: WORDS, jobs, onApply: async () => true, onFailure: () => {},
  });
  useModelPrompt(jobs.jobs, onOpenSettings);
  const [ranging, setRanging] = useState(false);
  return <>
    <SelectMenu bridge={bridge} session={1} control={tool} photo={PHOTO} picture={picture} layers={LAYERS} layer={layer}
      onColorRange={() => setRanging(true)} onFailure={() => {}} />
    <PhotoMenu photo="p1" picture={picture} jobs={jobs} />
    {ranging && <ColorRangeDialog bridge={bridge} session={1} photo={PHOTO} control={tool} onClose={() => setRanging(false)} onFailure={() => {}} />}
    <ToolOptions tool={tool.chosen?.kind ?? null} options={tool.chosen?.options ?? null} onOptions={tool.setOptions}
      onAction={(action) => { void tool.action(action); }} control={tool} jobs={jobs} />
    <ToolBar tool={tool.chosen?.kind ?? null} onTool={kind => tool.pick(kind)} disabled={!tool.available} />
  </>;
}

describe('the controls of the tools', () => {
  it('give every option of every tool one control, and the bar every tool once but the AI select tool and the faces tool', () => {
    for (const kind of TOOL_KINDS) {
      expect(controlsOf(kind).map(each => each.name).sort(), kind).toEqual(Object.keys(DEFAULT_OPTIONS[kind]).sort());
    }
    const shown = TOOL_BAR.flat();
    expect(new Set(shown).size).toBe(shown.length);
    expect([...shown].sort()).toEqual(TOOL_KINDS.filter(each => each !== 'ai_select' && each !== 'faces').sort());
    expect(LIQUIFY_BRUSHES.map(each => each.value)).toEqual(
      ['forward', 'reconstruct', 'smooth', 'twirl_cw', 'twirl_ccw', 'pucker', 'bloat', 'push_left', 'freeze', 'thaw']);
  });

  it('name in each tooltip the key that chooses its tool, as the keys of the tools read it', () => {
    const none = { bound: null, clipboard: false };
    for (const [kind, written] of Object.entries(TOOL_KEYS)) {
      expect(toolKey(keyOfTitle(written ?? ''), none), kind).toEqual({ kind: 'tool', tool: kind });
    }
    expect(Object.keys(TOOL_KEYS).sort()).toEqual(['brush', 'clone', 'eraser', 'heal', 'lasso', 'liquify', 'marquee', 'move', 'spot_heal', 'transform', 'wand']);
    expect([toolTitle('Marquee', 'marquee'), toolTitle('Fill', 'fill'), toolTitle('Liquify', 'liquify')]).toEqual(['Marquee (M)', 'Fill', 'Liquify (Ctrl+Shift+X)']);
  });

  it('hold every option that a tool starts from within its control, a choice among its values', () => {
    for (const kind of TOOL_KINDS) {
      for (const control of controlsOf(kind)) {
        const value = (DEFAULT_OPTIONS[kind] as Readonly<Record<string, unknown>>)[control.name];
        if (control.type === 'slider' || control.type === 'number') {
          expect(value, `${kind}.${control.name}`).toBeGreaterThanOrEqual(control.low);
          expect(value, `${kind}.${control.name}`).toBeLessThanOrEqual(control.high);
        } else if (control.type === 'choice' || control.type === 'brushes') {
          expect(control.choices.map(each => each.value), `${kind}.${control.name}`).toContain(value);
        } else if (control.type === 'toggle') {
          expect(typeof value, `${kind}.${control.name}`).toBe('boolean');
        }
      }
    }
  });

  it('put a size on a slider that grows as it goes, a share as a percentage, and what is typed within the bounds', () => {
    const size = controlsOf('brush').find(each => each.name === 'size') as NumberControl;
    const hardness = controlsOf('brush').find(each => each.name === 'hardness') as NumberControl;
    const spacing = controlsOf('brush').find(each => each.name === 'spacing') as NumberControl;
    expect([placeOf(size, 1), placeOf(size, 5000), placeOf(size, 0), placeOf(size, 9000)]).toEqual([0, SLIDER_PLACES, 0, SLIDER_PLACES]);
    // ln 100 / ln 5000 = 0.5407: the slider's middle is far below the middle of the sizes.
    expect(placeOf(size, 100)).toBe(541);
    expect([valueAt(size, 0), valueAt(size, SLIDER_PLACES), valueAt(size, placeOf(size, 100))]).toEqual([1, 5000, 100]);
    expect([placeOf(hardness, 0.5), valueAt(hardness, 250), shownOf(hardness, 0.8), shownOf(spacing, 0.25)]).toEqual([500, 0.25, 80, 25]);
    expect([typedValue(hardness, '55'), typedValue(hardness, '150 %'), typedValue(hardness, 'soft'), typedValue(hardness, ' ')]).toEqual([0.55, 1, null, null]);
    expect([typedValue(size, '12.4'), typedValue(size, '0'), typedValue(spacing, '1000%')]).toEqual([12, 1, 10]);
  });

  it('write a colour as the system picker takes it and read it back, and take the mode of a selection tool only', () => {
    expect([hexOf([1, 0.5, 0]), hexOf([0, 0, 0]), hexOf([2, -1, 1])]).toEqual(['#ff8000', '#000000', '#ff00ff']);
    expect(colourOf('#FF8000')).toEqual([1, 128 / 255, 0]);
    expect([colourOf('red'), colourOf('#ff80')]).toEqual([null, null]);
    expect(modeOf({ ...DEFAULT_OPTIONS.marquee, mode: 'add' })).toBe('add');
    // The patch's mode is of its source or destination, not of a selection.
    expect([modeOf(DEFAULT_OPTIONS.patch), modeOf(DEFAULT_OPTIONS.brush), modeOf(null)]).toEqual(['replace', 'replace', 'replace']);
    expect(MODES.map(each => each.value)).toEqual(['replace', 'add', 'subtract', 'intersect']);
  });

  it('name every control, choice and item in the words of the three languages', () => {
    const labels = new Set<string>();
    for (const kind of TOOL_KINDS) {
      for (const control of OPTION_CONTROLS[kind]) {
        labels.add(control.label);
        if (control.type === 'choice' || control.type === 'brushes') for (const each of control.choices) labels.add(each.label);
        if (control.type === 'colour' && control.none !== undefined) labels.add(control.none);
      }
    }
    for (const by of MODIFY_KINDS) for (const word of Object.values(MODIFY_WORDS[by])) labels.add(word);
    for (const word of ['Paint into', 'Width', 'Height', 'Clear source', 'Select', 'All', 'Deselect', 'Inverse', 'Modify', 'Color Range',
      'Load Selection from Layer', 'Transparency', 'Layer via Copy', 'Layer via Cut', 'Copy Merged', 'pixels', 'Pixels', 'Mask', 'Tools', 'Tool options']) {
      labels.add(word);
    }
    for (const catalogue of [en, zhCN, ja]) {
      const words = catalogue.label.studio.photoTools as Readonly<Record<string, string>>;
      for (const label of labels) expect(words[label], label).toBeTruthy();
      expect(catalogue.hint.studio.photoTools['Click or drag on the photo to take the colors to select.']).toBeTruthy();
      const ai = catalogue.label.studio.photoAi as Readonly<Record<string, string>>;
      for (const label of ['Person', 'Face skin', 'Body skin', 'Hair', 'Clothes', 'Others', 'Background', 'Object by a click', 'Sky by a click',
        'Remove (AI)', 'Super Resolution ×2', 'Super Resolution ×4']) {
        expect(ai[label], label).toBeTruthy();
      }
    }
  });
});

describe('what the AI actions and the menus ask', () => {
  it('ask for the jobs of the AI selections with the mode, of a part of the people, and of Super Resolution by its factor', () => {
    expect([selectionJob('subject', 'add'), selectionJob('sky', 'replace')]).toEqual([{ kind: 'subject', mode: 'add' }, { kind: 'sky', mode: 'replace' }]);
    expect(peopleJob('hair', 'intersect')).toEqual({ kind: 'people', parts: ['hair'], mode: 'intersect' });
    expect(PEOPLE_PARTS).toEqual(['person', 'face_skin', 'body_skin', 'hair', 'clothes', 'others', 'background']);
    expect([upscaleJob(2), upscaleJob(4)]).toEqual([{ kind: 'upscale', factor: 2 }, { kind: 'upscale', factor: 4 }]);
  });

  it('tell a job that lacks its model from other failures, and say the largest factor that fits', () => {
    expect([
      modelMissing({ outcome: 'failed', reason: 'model' }), modelMissing({ outcome: 'failed', reason: 'stale' }),
      modelMissing({ outcome: 'done' }), modelMissing({ outcome: null, reason: 'model' }),
    ]).toEqual([true, false, false, false]);
    expect([tooLargeHint({ most_factor: 2 }), tooLargeHint({ most_factor: null }), tooLargeHint(undefined)])
      .toEqual(['At most ×2 fits this photo.', 'Neither ×2 nor ×4 fits this photo.', 'Neither ×2 nor ×4 fits this photo.']);
  });

  it('take the pixels of Modify within the bounds of each, to its step', () => {
    expect([modifyPixels('expand', '8'), modifyPixels('contract', '500'), modifyPixels('feather', '2.5'), modifyPixels('feather', '0.1')]).toEqual([8, 500, 2.5, 0.1]);
    expect([modifyPixels('expand', '0'), modifyPixels('smooth', '501'), modifyPixels('contract', 'x'), modifyPixels('feather', '')]).toEqual([null, null, null, null]);
    for (const by of MODIFY_KINDS) expect(modifyPixels(by, String(MODIFY_PIXELS[by].first)), by).toBe(MODIFY_PIXELS[by].first);
  });

  it('sample the node that the source of the grade goes into, and put the edits of the qualifier into a corrector of its own', () => {
    expect([sourceNodeOf(GRADE), sourceNodeOf(emptyGrade()), sourceNodeOf(undefined)]).toEqual(['n1', null, null]);
    const keyed = withEdits(fullCorrector(undefined), [['qualifier', { whole: newQualifier() }]]);
    expect(keyed.qualifier).toEqual(newQualifier());
    const moved = withEdits(keyed, [['qualifier.hue.center', 30], ['qualifier.invert', { whole: true }]]);
    expect([moved.qualifier?.hue.center, moved.qualifier?.invert, moved.qualifier?.hue.width]).toEqual([30, true, 100]);
    expect(withEdits(moved, [['qualifier', { whole: null }]]).qualifier).toBeNull();
  });

  it('keep the items of the Select menu off where they have nothing to work on, each with its key', () => {
    const run: SelectRun = { select: () => {}, modify: () => {}, range: () => {}, copy: () => {} };
    const labels = en.label.studio.photoTools;
    const bare = selectItems({ photo: true, selected: false, layer: null, shown: false }, labels, run);
    expect(bare.map(each => [each.id, each.disabled === true, each.keys ?? null])).toEqual([
      ['select-all', false, null], ['select-none', true, 'Ctrl+D'], ['select-invert', false, 'Ctrl+Shift+I'], ['select-modify', true, null],
      ['select-range', true, null], ['select-layer', true, null], ['layer-copy', false, 'Ctrl+J'], ['layer-cut', true, 'Ctrl+Shift+J'],
      ['copy-merged', false, 'Ctrl+Alt+Shift+C'],
    ]);
    const locked = selectItems({ photo: true, selected: true, layer: stackLayer('y4', 'pixel', { locked: true }), shown: true }, labels, run);
    expect(locked.filter(each => each.disabled === true).map(each => each.id)).toEqual(['layer-cut']);
    expect(locked.find(each => each.id === 'select-layer')?.items?.map(each => [each.id, each.disabled === true])).toEqual([['layer-mask', true], ['layer-alpha', false]]);
    const adjust = selectItems({ photo: true, selected: true, layer: LAYERS[1], shown: true }, labels, run);
    expect(adjust.find(each => each.id === 'select-layer')?.items?.map(each => each.disabled === true)).toEqual([true, true]);
    expect(selectItems({ photo: false, selected: false, layer: null, shown: false }, labels, run).every(each => each.disabled === true)).toBe(true);
  });
});

describe('the tool bar and the options bar', () => {
  it('bind the tool pressed in the bar, press it, and put it away when it is pressed again', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} />);
    expect([marked('tool-ai_select'), marked('tool-faces')]).toEqual([[], []]);
    expect(one('tool-marquee').title).toBe(`${en.label.studio.photoTools.Marquee} (M)`);
    expect(one('tool-fill').title).toBe(en.label.studio.photoTools.Fill);
    // No tool: the options bar is there, empty.
    expect(one('photo-tool-options').dataset.tool).toBeUndefined();
    expect(marked('tool-options-name')).toEqual([]);
    fireEvent.click(one('tool-marquee'));
    await settle();
    expect(calls(given.call, 'photo.tool')).toEqual([{ photo: 'p1', tool: { kind: 'marquee', options: DEFAULT_OPTIONS.marquee } }]);
    expect(pressed('tool-marquee')).toBe('true');
    expect(pressed('tool-lasso')).toBe('false');
    expect(one('photo-tool-bar').dataset.tool).toBe('marquee');
    expect(one('tool-options-name').textContent).toBe(en.label.studio.photoTools.Marquee);
    fireEvent.click(one('tool-marquee'));
    await settle();
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: null });
    expect(one('photo-tool-bar').dataset.tool).toBeUndefined();
  });

  it('keep every button of the bar off while no tool can be bound, and name the tools in the language of the page', () => {
    render(<ToolBar tool={null} onTool={() => {}} disabled />);
    expect(one('photo-tool-bar').dataset.disabled).toBe('true');
    expect(one('photo-tool-bar').querySelectorAll('button:not(:disabled)')).toHaveLength(0);
    expect(one('photo-tool-bar').querySelectorAll('button')).toHaveLength(TOOL_BAR.flat().length);
    cleanup();
    render(<Words.Provider value={zhCN}><ToolBar tool="brush" onTool={() => {}} disabled={false} /></Words.Provider>);
    expect(one('tool-brush').getAttribute('aria-label')).toBe(zhCN.label.studio.photoTools.Brush);
    expect(one('tool-brush').title).toBe(`${zhCN.label.studio.photoTools.Brush} (B)`);
  });

  it('send an option changed to the tool bound: a field on Enter, a switch, a choice, a slider and a colour', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} layer="y1" />);
    fireEvent.click(one('tool-wand'));
    await settle();
    const tolerance = one('tool-option-tolerance-box') as HTMLInputElement;
    expect(tolerance.value).toBe('32');
    tolerance.focus();
    fireEvent.change(tolerance, { target: { value: '50' } });
    fireEvent.keyDown(tolerance, { key: 'Enter' });
    fireEvent.click(one('tool-option-contiguous'));
    fireEvent.change(one('tool-option-mode-choice'), { target: { value: 'add' } });
    await settle();
    expect(calls(given.call, 'photo.tool.set')).toEqual([
      { binding: 1, options: { tolerance: 50 } }, { binding: 1, options: { contiguous: false } }, { binding: 1, options: { mode: 'add' } },
    ]);
    expect(pressed('tool-option-contiguous')).toBe('false');
    // Escape gives back what was typed; what is no number is given back as the field is left.
    fireEvent.change(tolerance, { target: { value: '7' } });
    fireEvent.keyDown(tolerance, { key: 'Escape' });
    fireEvent.change(tolerance, { target: { value: 'many' } });
    fireEvent.blur(tolerance);
    await settle();
    expect(calls(given.call, 'photo.tool.set')).toHaveLength(3);
    expect(tolerance.value).toBe('50');

    fireEvent.click(one('tool-brush'));
    await settle();
    const size = controlsOf('brush').find(each => each.name === 'size') as NumberControl;
    fireEvent.change(one('tool-option-size-slider'), { target: { value: String(placeOf(size, 100)) } });
    fireEvent.change(one('tool-option-colour-swatch'), { target: { value: '#ff8000' } });
    await settle();
    expect(calls(given.call, 'photo.tool.set').slice(3)).toEqual([
      { binding: 2, options: { size: valueAt(size, placeOf(size, 100)) } }, { binding: 2, options: { colour: [1, 128 / 255, 0] } },
    ]);
  });

  it('leave Enter and Escape in an option typed to an input method that is putting a number together', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} layer="y1" />);
    fireEvent.click(one('tool-wand'));
    await settle();
    const tolerance = one('tool-option-tolerance-box') as HTMLInputElement;
    tolerance.focus();
    fireEvent.change(tolerance, { target: { value: '50' } });
    fireEvent.keyDown(tolerance, composing('Enter'));
    await settle();
    expect(calls(given.call, 'photo.tool.set')).toEqual([]);
    fireEvent.keyDown(tolerance, composing('Escape'));
    expect(tolerance.value).toBe('50');
    fireEvent.keyDown(tolerance, { key: 'Enter' });
    await settle();
    expect(calls(given.call, 'photo.tool.set')).toEqual([{ binding: 1, options: { tolerance: 50 } }]);
  });

  it('bind the brush again on the mask of the layer chosen with the Pixels / Mask switch, which the marquee has not', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} layer="y1" />);
    fireEvent.click(one('tool-brush'));
    await settle();
    expect(calls(given.call, 'photo.tool')).toEqual([{ photo: 'p1', tool: { kind: 'brush', layer: 'y1', target: 'pixels', options: DEFAULT_OPTIONS.brush } }]);
    expect(checked('tool-target-pixels')).toBe('true');
    fireEvent.click(one('tool-target-mask'));
    await settle();
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({
      photo: 'p1', tool: { kind: 'brush', layer: 'y1', target: 'mask', options: { ...DEFAULT_OPTIONS.brush, hardness: MASK_HARDNESS } },
    });
    expect([checked('tool-target-pixels'), checked('tool-target-mask')]).toEqual(['false', 'true']);
    fireEvent.click(one('tool-marquee'));
    await settle();
    expect(marked('tool-target')).toEqual([]);
  });

  it('ask free transform to apply or cancel, the healing brush to forget its source, and pick a brush of the liquify tool', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} layer="y1" />);
    fireEvent.click(one('tool-transform'));
    await settle();
    fireEvent.click(one('tool-action-commit'));
    fireEvent.click(one('tool-action-cancel'));
    fireEvent.click(one('tool-heal'));
    await settle();
    fireEvent.click(one('tool-action-clear_source'));
    await settle();
    expect(calls(given.call, 'photo.tool.action')).toEqual([
      { binding: 1, action: 'commit' }, { binding: 1, action: 'cancel' }, { binding: 2, action: 'clear_source' },
    ]);
    fireEvent.click(one('tool-liquify'));
    await settle();
    expect(checked('liquify-brush-forward')).toBe('true');
    fireEvent.click(one('liquify-brush-pucker'));
    await settle();
    expect(calls(given.call, 'photo.tool.set')).toEqual([{ binding: 3, options: { brush: 'pucker' } }]);
    expect(checked('liquify-brush-pucker')).toBe('true');
  });

  it('turn a gradient to transparent and back, and hold the marquee to a ratio', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} layer="y1" />);
    fireEvent.click(one('tool-gradient'));
    await settle();
    fireEvent.click(one('tool-option-to-none'));
    await settle();
    expect(pressed('tool-option-to-none')).toBe('true');
    fireEvent.click(one('tool-option-to-none'));
    fireEvent.click(one('tool-marquee'));
    await settle();
    fireEvent.click(one('tool-option-aspect-toggle'));
    await settle();
    const width = one('tool-option-aspect-width') as HTMLInputElement;
    width.focus();
    fireEvent.change(width, { target: { value: '16' } });
    fireEvent.keyDown(width, { key: 'Enter' });
    await settle();
    expect(calls(given.call, 'photo.tool.set')).toEqual([
      { binding: 1, options: { to: null } }, { binding: 1, options: { to: [1, 1, 1] } },
      { binding: 2, options: { aspect: [1, 1] } }, { binding: 2, options: { aspect: [16, 1] } },
    ]);
  });
});

describe('the AI actions of the selection tools', () => {
  it('ask for the AI selections with the mode of the tool, a part of the people from its menu, and bind the AI select tool by a click', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} />);
    // Only the selection tools carry them.
    fireEvent.click(one('tool-heal'));
    await settle();
    expect(marked('ai-actions')).toEqual([]);
    fireEvent.click(one('tool-lasso'));
    await settle();
    fireEvent.change(one('tool-option-mode-choice'), { target: { value: 'add' } });
    await settle();
    fireEvent.click(one('ai-subject'));
    fireEvent.click(one('ai-sky'));
    fireEvent.click(one('ai-people'));
    fireEvent.click(one('menu-people-hair'));
    await settle();
    expect(calls(given.call, 'photo.job')).toEqual([
      { photo: 'p1', job: { kind: 'subject', mode: 'add' } }, { photo: 'p1', job: { kind: 'sky', mode: 'add' } },
      { photo: 'p1', job: { kind: 'people', parts: ['hair'], mode: 'add' } },
    ]);
    fireEvent.click(one('ai-object-click'));
    await settle();
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: { kind: 'ai_select', options: { what: 'object', mode: 'add' } } });
    expect(one('photo-tool-bar').dataset.tool).toBe('ai_select');
    expect([pressed('ai-object-click'), pressed('ai-sky-click')]).toEqual(['true', 'false']);
    fireEvent.click(one('ai-sky-click'));
    await settle();
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: { kind: 'ai_select', options: { what: 'sky', mode: 'add' } } });
  });

  it('fill or remove the selection into the Retouch layer, named in the language of the page', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} />);
    fireEvent.click(one('tool-marquee'));
    await settle();
    fireEvent.click(one('ai-fill'));
    fireEvent.click(one('ai-remove'));
    await settle();
    expect(calls(given.call, 'photo.job')).toEqual([
      { photo: 'p1', job: { kind: 'fill' }, name: 'Retouch' }, { photo: 'p1', job: { kind: 'remove' }, name: 'Retouch' },
    ]);
  });

  it('keep the AI selections by a click and Color Range off while the photo is not shown as it is, and the others on', async () => {
    const given = fakeBridge();
    const view = render(<Page bridge={given.bridge} />);
    fireEvent.click(one('tool-marquee'));
    await settle();
    // The LightBox, the crop tool or a comparison: the tool is let go, and stays chosen with its options.
    view.rerender(<Page bridge={given.bridge} enabled={false} />);
    await settle();
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: null });
    expect([off('ai-object-click'), off('ai-sky-click'), off('ai-subject'), off('ai-fill')]).toEqual([true, true, false, false]);
    fireEvent.click(one('select-menu'));
    expect([off('menu-select-range'), off('menu-select-all')]).toEqual([true, false]);
  });
});

describe('the Select menu', () => {
  it('selects all, none and the inverse, loads the mask of the layer chosen, makes a layer of the selection by copying it, and copies it merged', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} layer="y1" />);
    fireEvent.click(one('select-menu'));
    expect(one('menu-select-all').getAttribute('aria-keyshortcuts')).toBeNull();
    fireEvent.click(one('menu-select-all'));
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-select-none'));
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-select-invert'));
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-select-layer'));
    fireEvent.click(one('menu-layer-mask'));
    await settle();
    expect(calls(given.call, 'photo.select')).toEqual([
      { photo: 'p1', shape: { kind: 'all' } }, { photo: 'p1', shape: { kind: 'none' } }, { photo: 'p1', shape: { kind: 'invert' } },
      { photo: 'p1', shape: { kind: 'layer', layer: 'y1', of: 'mask' } },
    ]);
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-layer-copy'));
    await settle();
    // Copy Merged: what the layers below the grade layer make of the selection, into the clipboard of layers of the page.
    expect(copiedLayersOf(given.bridge, 1)).toBeNull();
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-copy-merged'));
    await settle();
    expect(calls(given.call, 'photo.selection.copy')).toEqual([{ photo: 'p1', layer: 'y1' }, { photo: 'p1', merged: true }]);
    expect(copiedLayersOf(given.bridge, 1)).toMatchObject({ from: 'p1', layers: [{ layer: stackLayer('', 'pixel'), above: false }], session: 1 });
  });

  it('modifies the selection by the pixels of its dialog, which takes nothing beyond its bounds', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} />);
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-select-modify'));
    fireEvent.click(one('menu-modify-expand'));
    expect(one('modify-dialog').dataset.modify).toBe('expand');
    expect((one('modify-pixels') as HTMLInputElement).value).toBe(String(MODIFY_PIXELS.expand.first));
    fireEvent.change(one('modify-pixels'), { target: { value: '8' } });
    fireEvent.click(one('modify-apply'));
    await settle();
    expect(calls(given.call, 'photo.select')).toEqual([{ photo: 'p1', shape: { kind: 'modify', by: 'expand', px: 8 } }]);
    expect(marked('modify-dialog')).toEqual([]);
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-select-modify'));
    fireEvent.click(one('menu-modify-feather'));
    fireEvent.change(one('modify-pixels'), { target: { value: '0' } });
    expect(off('modify-apply')).toBe(true);
    fireEvent.change(one('modify-pixels'), { target: { value: '12.5' } });
    fireEvent.submit(one('modify-dialog'));
    await settle();
    expect(calls(given.call, 'photo.select').at(-1)).toEqual({ photo: 'p1', shape: { kind: 'modify', by: 'feather', px: 12.5 } });
  });

  it('selects by Color Range what its qualifier keys of the colour clicked on the photo, sampled as the Color page samples it', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} />);
    fireEvent.click(one('tool-marquee'));
    await settle();
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-select-range'));
    await settle();
    expect(marked('color-range')).toHaveLength(1);
    // The tool was put away, and the view took the pointer for the picker.
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: null });
    expect(one('photo-tool-bar').dataset.tool).toBeUndefined();
    expect(calls(given.call, 'view.pointer')).toEqual([{ monitor: 'timeline', on: true, cursor: 'crosshair' }]);
    given.tell(pointer('down', 40, 20));
    await settle();
    given.tell(pointer('up', 40, 20));
    await settle();
    // The pointer on the view, divided by the scale that the view shows the photo at, at the first node of its grade.
    expect(calls(given.call, 'view.sample')[0]).toEqual({ monitor: 'timeline', x: 40 / SCALE, y: 20 / SCALE, size: 3, grade: { level: 'photo', photo: 'p1' }, node: 'n1' });
    fireEvent.change(one('color-range-mode'), { target: { value: 'add' } });
    fireEvent.click(one('color-range-apply'));
    await settle();
    expect(calls(given.call, 'photo.select')).toEqual([{ photo: 'p1', shape: { kind: 'range', qualifier: qualifierAfter('pick', [COLOUR], null) }, mode: 'add' }]);
    expect(marked('color-range')).toEqual([]);
    expect(calls(given.call, 'view.pointer').at(-1)).toEqual({ monitor: 'timeline', on: false });
  });

  it('closes Color Range without selecting on Cancel and on Escape, and leaves the pointer to a tool chosen meanwhile', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} />);
    const taken = { monitor: 'timeline', on: true, cursor: 'crosshair' };
    const back = { monitor: 'timeline', on: false };
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-select-range'));
    await settle();
    fireEvent.click(one('color-range-cancel'));
    await settle();
    expect(marked('color-range')).toEqual([]);
    expect(calls(given.call, 'view.pointer')).toEqual([taken, back]);
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-select-range'));
    await settle();
    act(() => { document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); });
    await settle();
    expect(marked('color-range')).toEqual([]);
    expect(calls(given.call, 'view.pointer')).toEqual([taken, back, taken, back]);
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-select-range'));
    await settle();
    fireEvent.click(one('tool-wand'));
    await settle();
    expect(marked('color-range')).toEqual([]);
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: { kind: 'wand', options: DEFAULT_OPTIONS.wand } });
    // The tool took the pointer as it was bound: the dialog does not take it from it as it goes.
    expect(calls(given.call, 'view.pointer').at(-1)).toEqual({ monitor: 'timeline', on: true, cursor: 'crosshair' });
    expect(calls(given.call, 'photo.select')).toEqual([]);
  });

  it('keeps Color Range open while an input method takes Escape, in a number of the dialog or anywhere on the page', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} />);
    fireEvent.click(one('select-menu'));
    fireEvent.click(one('menu-select-range'));
    await settle();
    const number = one('color-range').querySelector<HTMLInputElement>('.color-number-box')!;
    fireEvent.doubleClick(number);
    fireEvent.change(number, { target: { value: '12' } });
    fireEvent.keyDown(number, composing('Escape'));
    await settle();
    expect(marked('color-range')).toHaveLength(1);
    expect([number.readOnly, number.value]).toEqual([false, '12']);
    act(() => { document.body.dispatchEvent(new KeyboardEvent('keydown', { ...composing('Escape'), bubbles: true, cancelable: true })); });
    await settle();
    expect(marked('color-range')).toHaveLength(1);
    act(() => { document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); });
    await settle();
    expect(marked('color-range')).toEqual([]);
    expect(calls(given.call, 'photo.select')).toEqual([]);
  });
});

describe('the photo menu and the models', () => {
  it('asks for Super Resolution by its factor, and says the largest factor that fits where the result is too large', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} />);
    fireEvent.click(one('photo-menu'));
    fireEvent.click(one('menu-upscale-4'));
    await settle();
    expect(calls(given.call, 'photo.job')).toEqual([{ photo: 'p1', job: { kind: 'upscale', factor: 4 } }]);
    expect(marked('upscale-note')).toEqual([]);
    given.tell(finished('pj1', 'failed', { kind: 'upscale', reason: 'too_large', result: { most_factor: 2 } }));
    await settle();
    expect(one('upscale-note').textContent).toBe(en.hint.studio.photoAi['At most ×2 fits this photo.']);
    fireEvent.click(one('upscale-note').querySelector('button')!);
    expect(marked('upscale-note')).toEqual([]);
    fireEvent.click(one('photo-menu'));
    fireEvent.click(one('menu-upscale-2'));
    await settle();
    given.tell(finished('pj2', 'failed', { kind: 'upscale', reason: 'too_large', result: { most_factor: null } }));
    await settle();
    expect(one('upscale-note').textContent).toBe(en.hint.studio.photoAi['Neither ×2 nor ×4 fits this photo.']);
  });

  it('says that the highlights of camera raw are clipped as it enlarges a raw photo', async () => {
    const given = fakeBridge();
    const raw = { id: 'm1', facts: { video: { codec: 'camera_raw' } } } as unknown as Media;
    render(<Page bridge={given.bridge} picture={raw} />);
    fireEvent.click(one('photo-menu'));
    fireEvent.click(one('menu-upscale-2'));
    await settle();
    expect(one('upscale-note').textContent).toBe(en.hint.studio.photoAi['Highlights brighter than white are clipped in the enlarged photo.']);
    given.tell(finished('pj1', 'done', { kind: 'upscale', result: { version: 1, media: 'm9' } }));
    await settle();
    expect(marked('upscale-note')).toHaveLength(1);
  });

  it('opens the AI models of the settings once for each job that lacks its model, and for no other failure', async () => {
    const given = fakeBridge();
    const opened: string[] = [];
    render(<Page bridge={given.bridge} onOpenSettings={(panel) => { opened.push(panel); }} />);
    given.tell(finished('pj1', 'failed', { reason: 'model', result: { model: 'birefnet_lite' } }));
    await settle();
    expect(opened).toEqual(['ai']);
    given.tell(finished('pj1', 'failed', { reason: 'model', result: { model: 'birefnet_lite' } }));
    given.tell(finished('pj2', 'failed', { reason: 'stale' }));
    given.tell(finished('pj3', 'done'));
    await settle();
    expect(opened).toEqual(['ai']);
    // A job that a tool started is the page's as any other.
    given.tell(finished('pj4', 'failed', { kind: 'remove', reason: 'model', result: { model: 'migan' } }));
    await settle();
    expect(opened).toEqual(['ai', 'ai']);
  });
});
