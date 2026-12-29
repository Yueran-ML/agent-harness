// @vitest-environment jsdom
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  colorAiHintsEn, colorAiHintsJa, colorAiHintsZh, colorAiLabelsEn, colorAiLabelsJa, colorAiLabelsZh,
} from '../src/messages/colorAi';
import { AiContextOf, type AiBridge, type AiContext } from '../src/studio/ai/context';
import { subjectMatches, type VideoJob, type VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import { EffectsPalette } from '../src/studio/color/ai/EffectsPalette';
import { SERIES_DELAY_MS } from '../src/studio/color/ai/effects/parts';
import {
  analysesOf, choiceOf, effectOf, fullDepthMap, fullRelight, heldIn, mergedRuns, missingModels, newDepthMap, newEffect, newRelight, placeOf,
  runParts,
} from '../src/studio/color/ai/effects/settings';
import { fullCorrector } from '../src/studio/color/corrector';
import { useNodeEdit, type EditedNode } from '../src/studio/color/useNodeEdit';
import { firstComposition, mergePatch, type Corrector, type Project, type Target } from '../src/studio/engine';
import type { VideoJobAsk, VideoJobFinished } from '../src/studio/videoAiEngine';
import type { DepthIsolate, DepthMap, NodeEffect, Relight } from '../src/studio/videoAiModel';
import { likeABrowser } from './mounted';
import { clip, media, timeline } from './timeline-fixture';

// The bounds of this file that are guesses until it runs: how long a test waits for the palette to ask `video.series`, which it
// asks `SERIES_DELAY_MS` after it is drawn (a timer of the page), and a margin for the answer to be drawn.
const GUESSED = { waitMs: SERIES_DELAY_MS + 60 };

// React tells of children with the same key on the console; a palette that renders such fails.
let errors: ReturnType<typeof vi.spyOn>;
beforeEach(() => {
  likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
  errors = vi.spyOn(console, 'error');
});
afterEach(() => {
  cleanup();
  const keys = errors.mock.calls.map(call => call.map(String).join(' ')).filter(said => /same key|unique "key"/.test(said));
  vi.restoreAllMocks(); vi.unstubAllGlobals();
  expect(keys).toEqual([]);
});

const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });
const waitForSeries = () => act(async () => {
  await new Promise(resolve => setTimeout(resolve, GUESSED.waitMs));
  for (let i = 0; i < 20; i++) await Promise.resolve();
});
const pointer = (element: Element, kind: 'pointerDown' | 'pointerMove' | 'pointerUp', x = 0) => fireEvent[kind](element, { pointerId: 1, button: 0, clientX: x, clientY: 0 });
const byTest = (id: string) => document.querySelector<HTMLElement>(`[data-test="${id}"]`);
const box = (path: string) => document.querySelector<HTMLInputElement>(`[data-field="${path}"] input`);
const checkbox = (id: string) => byTest(id)!.querySelector<HTMLInputElement>('input')!;
/** Drag the box of a number by `dx` pixels and let it go. */
const drag = (path: string, dx: number) => {
  const at = box(path)!;
  pointer(at, 'pointerDown', 0); pointer(at, 'pointerMove', dx); pointer(at, 'pointerUp', dx);
};

type Sent = { revision: number; ops: { op: string; grade: Target; id: string; params: Record<string, unknown> }[]; gesture?: { id: string; end?: boolean } };
type Answered = { ok: true; result: unknown } | { ok: false; error: { code: number; message: string } };

const CLIP: Target = { level: 'clip', timeline: 't1', clip: 'c1' };
const NODE = { grade: CLIP, node: 'n1' };
const projectWith = (fields: Parameters<typeof clip>[3] = {}): Project => ({
  schema: 6, next_id: 10, bins: [], groups: [], media: [media], timelines: [timeline([clip('c1', 0, 100, fields), clip('c2', 100)])],
});
const depthMap = (settings: Partial<DepthMap> = {}): NodeEffect => ({ kind: 'depth_map', ...newDepthMap(), ...settings });
const relight = (settings: Partial<Relight> = {}): NodeEffect => ({ kind: 'relight', ...newRelight(), ...settings });

/** The palette as the palettes mount it, its node edited by `useNodeEdit` and drawn anew where that makes another owner. */
function Harness({ edited, bridge, told }: { edited: EditedNode; bridge: AiBridge; told: boolean }) {
  const edit = useNodeEdit(edited);
  return <EffectsPalette key={edit.interaction} edit={edit} bridge={bridge} session={1} edited={told ? edited : undefined} />;
}

/**
 * The palette on a corrector `n1` of the grade of clip `c1` of timeline `t1`, whose params are `params`; the engine answers each
 * method of `answers` with what it gives, refuses the others, and holds each `transaction.apply` until the test answers it.
 */
function mount({ params = {}, extra = {}, project = projectWith(), answers = {}, jobs = [], told = true }: {
  params?: unknown; extra?: Partial<EditedNode>; project?: Project; answers?: Record<string, unknown>; jobs?: VideoJob[]; told?: boolean;
} = {}) {
  const pending: ((answer: Answered) => void)[] = [];
  const call = vi.fn((method: string, _params?: Record<string, unknown>, _context?: unknown) => {
    if (method === 'transaction.apply') return new Promise<any>(resolve => pending.push(resolve));
    if (Object.hasOwn(answers, method)) return Promise.resolve<any>({ ok: true, result: answers[method] });
    return Promise.resolve<any>({ ok: false, error: { code: -32601, message: `${method} is not here` } });
  });
  const bridge: AiBridge = { call, onEvent: vi.fn(() => () => {}) };
  const listeners = new Set<(finished: VideoJobFinished) => void>();
  const ask = vi.fn(async (_job: VideoJobAsk, _revision?: number) => 'vj9');
  const cancel = vi.fn();
  const openSettings = vi.fn();
  const handle: VideoJobsHandle = {
    jobs, ask, cancel, dismiss: vi.fn(),
    of: query => jobs.filter(each => subjectMatches(each.subject, query)),
    onFinished: (listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  };
  const ctx: AiContext = {
    bridge, session: 1, revision: 10, project, onProblem: vi.fn(), openWindow: vi.fn(), openSettings, jobs: handle,
  };
  let context: EditedNode = {
    bridge: { call }, session: 1, revision: 10, target: CLIP, clip: 'c1', clock: 'source-clock', timelineFrame: 0, playing: false,
    node: { id: 'n1', kind: 'corrector', label: '', enabled: true, params: fullCorrector(params) }, frame: 0, onFailure: vi.fn(), ...extra,
  };
  const tree = () => <AiContextOf.Provider value={ctx}><Harness edited={context} bridge={bridge} told={told} /></AiContextOf.Provider>;
  const view = render(tree());
  return {
    call, ask, cancel, openSettings,
    sent: () => call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, sent]) => sent as unknown as Sent),
    asked: (method: string) => call.mock.calls.filter(([each]) => each === method).map(([, given]) => given),
    answer: async (revision: number) => { await act(async () => pending.shift()!({ ok: true, result: { revision } })); },
    sync: (revision: number, patch: unknown) => {
      context = { ...context, revision, node: { ...context.node, params: mergePatch(context.node.params, patch) as Corrector } as EditedNode['node'] };
      view.rerender(tree());
    },
    update: (change: Partial<EditedNode>) => { context = { ...context, ...change }; view.rerender(tree()); },
    finish: (finished: VideoJobFinished) => { act(() => { for (const listener of [...listeners]) listener(finished); }); },
  };
}

/** A job of the node as the studio's video jobs follow it. */
const jobOf = (fields: Partial<VideoJob>): VideoJob => ({
  job: 'vj3', kind: 'depth', subject: { timeline: 't1', clip: 'c1', node: 'n1' }, lane: 'gpu', state: 'running', stage: 'running_model',
  share: 0.25, own: false, outcome: null, cancelling: false, ...fields,
});

describe('the effects of nodes as the palette reads and writes them (video spec §3.9)', () => {
  it('makes a new effect of each kind with every setting that the engine writes of a new one', () => {
    expect(newEffect('depth_map')).toEqual({
      kind: 'depth_map', quality: 'better', preview: true, invert: false, far: 0, near: 1, gamma: 1, isolate: null, post_filter: 0, contract: 0,
      blur: 0, blanking: 'automatic', crop: [0, 0, 0, 0],
    });
    expect(newEffect('relight')).toEqual({
      kind: 'relight', quality: 'better', surface: 'internal', output_surface_map: false, light: 'directional', preview: true,
      diffuse_brightness: 1, diffuse_softness: 0.5, falloff: 0.5, brightness: 1, reach: 0.5, contrast: 1, glossiness: 0, specularity: 0.5,
      shadow_softness: 0, beam_angle: 45, edge_softness: 0.5, azimuth: 0, elevation: 45, position: [0.5, 0.5, 0.5], target: [0.5, 0.5],
      follows_tracker: false,
    });
    expect(newEffect('object_removal')).toEqual({
      kind: 'object_removal', assume_no_motion: false, scene: 'background', grow: 4, search: 10, blend: 'linear', clean_plate: 'internal',
      plate_frame: null, show_mask: false, generation: 0,
    });
    const face = newEffect('face_refinement');
    expect(face).toMatchObject({ kind: 'face_refinement', face: null, strength: 1, corrections: [], show_overlay: false, generation: 0 });
    expect(face.kind === 'face_refinement' && face.skin).toMatchObject({ source: 'internal', shadow: [0, 1], limit_to_face: true });
  });

  it('reads an effect whole, what the node leaves out as a new one has it', () => {
    expect(fullDepthMap({ far: 0.2, isolate: { target: 0.7 } as DepthIsolate })).toMatchObject({ far: 0.2, near: 1, gamma: 1, isolate: { target: 0.7, tolerance: 0.2, softness: 0.1 } });
    expect(fullRelight({ light: 'spot' })).toMatchObject({ light: 'spot', beam_angle: 45, position: [0.5, 0.5, 0.5] });
    expect(effectOf(fullCorrector({}))).toBeNull();
    // An effect just taken away is null in the copy until the engine tells of it.
    expect(effectOf(fullCorrector({ effect: null }))).toBeNull();
    expect(effectOf(fullCorrector({ effect: { kind: 'relight' } }))?.kind).toBe('relight');
    expect(effectOf(fullCorrector({ effect: { kind: 'sky_replacement' } }))).toBeNull();
  });

  it('puts an effect on a node whole, and in place of one of another kind only after that one is taken away', () => {
    expect(choiceOf(null, 'depth_map')).toEqual([[['effect', { whole: newEffect('depth_map') }]]]);
    expect(choiceOf(depthMap(), 'depth_map')).toEqual([]);
    expect(choiceOf(depthMap(), 'relight')).toEqual([[['effect', { whole: null }]], [['effect', { whole: newEffect('relight') }]]]);
  });

  it('analyses a Depth Map by its depth, and a Relight by its surfaces and by the depth of a light that reads it', () => {
    expect(analysesOf(depthMap())).toEqual(['depth']);
    expect(analysesOf(relight())).toEqual(['normals']);
    expect(analysesOf(relight({ light: 'point' }))).toEqual(['normals', 'depth']);
    expect(analysesOf(relight({ light: 'spot', output_surface_map: true }))).toEqual(['normals']);
    expect(analysesOf(newEffect('object_removal'))).toEqual([]);
  });

  it('wants the model of the depth of its quality, Faster on the processor, and none for surfaces that MoGe-2 makes alone', () => {
    const none: ReadonlySet<string> = new Set();
    expect(missingModels(depthMap(), 'gpu', none)).toEqual(['vda_small']);
    expect(missingModels(depthMap(), 'cpu', none)).toEqual(['da2_small']);
    expect(missingModels(depthMap({ quality: 'faster' }), 'gpu', none)).toEqual(['da2_small']);
    expect(missingModels(depthMap(), 'gpu', new Set(['vda_small']))).toEqual([]);
    const moge = new Set(['moge2_vits_normal']);
    expect(missingModels(relight(), 'gpu', moge)).toEqual([]);
    expect(missingModels(relight({ light: 'spot' }), 'gpu', moge)).toEqual(['vda_small']);
    expect(missingModels(relight(), 'gpu', none)).toEqual(['vda_small']);
    expect(missingModels(relight({ quality: 'faster' }), 'gpu', moge)).toEqual(['da2_small']);
    expect(missingModels(newEffect('face_refinement'), 'gpu', none)).toEqual([]);
  });

  it('merges the runs of a series and of a job, counts them within the frames of the clip, and draws them in at most so many parts', () => {
    expect(mergedRuns([[0, 4], [10, 12]], [[5, 6]], null)).toEqual([[0, 6], [10, 12]]);
    expect(mergedRuns([[3, 1], [Number.NaN, 2]])).toEqual([]);
    expect(heldIn([[0, 6], [10, 12]], [5, 11])).toBe(4);
    expect(runParts([[0, 49]], [0, 99])).toEqual([{ left: 0, width: 0.5 }]);
    const sparse = Array.from({ length: 300 }, (_, at): [number, number] => [at * 2, at * 2]);
    const parts = runParts(sparse, [0, 599]);
    expect(parts.length).toBeLessThanOrEqual(128);
    expect(parts.reduce((sum, part) => sum + part.width, 0)).toBeCloseTo(1, 6);
  });

  it('finds where a node of a clip is: its media, the source frames that the clip shows, the playhead, and its own composition', () => {
    const edited = { target: CLIP, node: { id: 'n1' }, frame: 42 } as EditedNode;
    expect(placeOf(edited, projectWith())).toEqual({
      target: NODE, timeline: 't1', clip: 'c1', node: 'n1', found: true, media: 'm1', span: [0, 99], frame: 42, composed: false,
    });
    expect(placeOf(edited, projectWith({ fusion: firstComposition() }))?.composed).toBe(true);
    expect(placeOf(edited, projectWith({ source: { kind: 'color', color: '#808080' } }))).toMatchObject({ found: true, media: null, span: null });
    expect(placeOf(edited, null)).toMatchObject({ found: false, media: null, span: null });
    expect(placeOf({ ...edited, target: { level: 'timeline', timeline: 't1' } } as EditedNode, projectWith())).toBeNull();
    expect(placeOf(null, projectWith())).toBeNull();
  });
});

describe('the Effects Library (pp. 3418–3421)', () => {
  it('lists the four effects in their categories, and puts one on a node that has none as one step', async () => {
    const edit = mount();
    expect(byTest('effects-palette')!.getAttribute('data-view')).toBe('library');
    expect([...document.querySelectorAll('[data-effect]')].map(each => each.getAttribute('data-effect')))
      .toEqual(['depth_map', 'face_refinement', 'relight', 'object_removal']);
    expect([...document.querySelectorAll('.effects-category > h4')].map(each => each.textContent)).toEqual(['Resolve FX Refine', 'Resolve FX Revival']);
    fireEvent.click(byTest('effects-item-depth_map')!);
    expect(edit.sent()).toHaveLength(1);
    expect(edit.sent()[0]).toMatchObject({ revision: 10, ops: [{ op: 'set_node', grade: CLIP, id: 'n1', params: { effect: newEffect('depth_map') } }] });
    expect(edit.sent()[0].gesture).toBeUndefined();
    // Its settings show at once, as the edit is shown before the engine tells of it.
    expect(byTest('depth-map-panel')).not.toBeNull();
    expect(byTest('effects-name')!.textContent).toBe('Depth Map');
  });

  it('puts an effect in place of one of another kind by taking that one away first, then giving the new one whole', async () => {
    const edit = mount({ params: { effect: depthMap({ far: 0.3 }) } });
    fireEvent.click(byTest('effects-view-library')!);
    expect(byTest('effects-item-depth_map')!.getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(byTest('effects-item-relight')!);
    expect(edit.sent()).toHaveLength(1);
    expect(edit.sent()[0].ops[0].params).toEqual({ effect: null });
    await edit.answer(11);
    edit.sync(11, { effect: null });
    await settle();
    expect(edit.sent()).toHaveLength(2);
    expect(edit.sent()[1]).toMatchObject({ revision: 11, ops: [{ op: 'set_node', id: 'n1', params: { effect: newEffect('relight') } }] });
    expect(byTest('relight-panel')).not.toBeNull();
  });

  it('shows the settings of the effect that the node holds when it is chosen again, and sends nothing', () => {
    const edit = mount({ params: { effect: depthMap() } });
    fireEvent.click(byTest('effects-view-library')!);
    fireEvent.click(byTest('effects-item-depth_map')!);
    expect(edit.sent()).toEqual([]);
    expect(byTest('effects-palette')!.getAttribute('data-view')).toBe('settings');
  });

  it('takes the effect away by its trash can, and then shows the library', () => {
    const edit = mount({ params: { effect: depthMap() } });
    fireEvent.click(byTest('effects-remove')!);
    expect(edit.sent()[0].ops[0].params).toEqual({ effect: null });
    expect(byTest('effects-library')).not.toBeNull();
  });

  it('keeps the view chosen as the palette is drawn anew for another frame', () => {
    const edit = mount({ params: { effect: depthMap() } });
    expect(byTest('effects-palette')!.getAttribute('data-view')).toBe('settings');
    fireEvent.click(byTest('effects-view-library')!);
    edit.update({ timelineFrame: 5, frame: 5 });
    expect(byTest('effects-palette')!.getAttribute('data-view')).toBe('library');
  });

  it('takes no effect on a node of the grade of a timeline, and says why', () => {
    mount({ extra: { target: { level: 'timeline', timeline: 't1' } } });
    expect(byTest('effects-not-clip')).not.toBeNull();
    expect((byTest('effects-item-relight') as HTMLButtonElement).disabled).toBe(true);
  });

  it('says on a clip with a composition of its own that the effects do nothing there, and keeps the controls', () => {
    mount({ params: { effect: depthMap() }, project: projectWith({ fusion: firstComposition() }) });
    expect(byTest('effects-composed')).not.toBeNull();
    expect(box('effect.far')!.disabled).toBe(false);
  });

  it('says that a node that is not a corrector holds no effect', () => {
    mount({ extra: { node: { id: 'm', kind: 'parallel_mixer', label: '', enabled: true, params: { inputs: 2 } } as EditedNode['node'] } });
    expect(byTest('no-corrector')).not.toBeNull();
    expect(byTest('effects-library')).toBeNull();
  });
});

describe('the Depth Map panel (pp. 3531–3534)', () => {
  it('drags Far Limit as one gesture, and stops it short of Near Limit', async () => {
    const edit = mount({ params: { effect: depthMap({ near: 0.5 }) } });
    drag('effect.far', 400);
    expect(edit.sent()).toHaveLength(1);
    expect(edit.sent()[0].ops[0].params).toEqual({ effect: { far: 0.499 } });
    expect(edit.sent()[0].gesture?.id).toMatch(/^palette-/);
    await edit.answer(11);
    expect(edit.sent()).toHaveLength(2);
    expect(edit.sent()[1]).toMatchObject({ revision: 10, gesture: { id: edit.sent()[0].gesture!.id, end: true }, ops: [{ params: { effect: { far: 0.499 } } }] });
  });

  it('keeps Near Limit above Far Limit', () => {
    const edit = mount({ params: { effect: depthMap({ far: 0.4 }) } });
    drag('effect.near', -400);
    expect(edit.sent()[0].ops[0].params).toEqual({ effect: { near: 0.401 } });
  });

  it('turns Isolate Specific Depth on about the middle depth, shows its band, and turns it off again', async () => {
    const edit = mount({ params: { effect: depthMap() } });
    expect(box('effect.isolate.target')).toBeNull();
    fireEvent.click(checkbox('depth-isolation'));
    expect(edit.sent()[0].ops[0].params).toEqual({ effect: { isolate: { target: 0.5, tolerance: 0.2, softness: 0.1 } } });
    await edit.answer(11);
    edit.sync(11, { effect: { isolate: { target: 0.5, tolerance: 0.2, softness: 0.1 } } });
    expect(box('effect.isolate.tolerance')!.value).toBe('0.200');
    fireEvent.click(checkbox('depth-isolation'));
    expect(edit.sent()[1].ops[0].params).toEqual({ effect: { isolate: null } });
  });

  it('sets its quality, preview and invert as a step each', () => {
    const edit = mount({ params: { effect: depthMap() } });
    fireEvent.click(byTest('depth-quality')!.querySelector('[data-value="faster"]')!);
    expect(edit.sent()[0].ops[0].params).toEqual({ effect: { quality: 'faster' } });
    expect(edit.sent()[0].gesture).toBeUndefined();
  });

  it('shows the sides of the crop where the Blanking Regions crop, and sends the crop whole', async () => {
    const edit = mount({ params: { effect: depthMap() } });
    expect(document.querySelector('[data-field="effect.crop.0"]')).toBeNull();
    fireEvent.change(byTest('depth-blanking')!.querySelector('select')!, { target: { value: 'manual' } });
    expect(edit.sent()[0].ops[0].params).toEqual({ effect: { blanking: 'manual' } });
    await edit.answer(11);
    edit.sync(11, { effect: { blanking: 'manual' } });
    expect(document.querySelectorAll('[data-field^="effect.crop."]')).toHaveLength(4);
    drag('effect.crop.2', 100);
    expect(edit.sent()[1].ops[0].params).toEqual({ effect: { crop: [0, 0, 0.1, 0] } });
  });
});

describe('the Relight panel (pp. 3542–3549)', () => {
  it('shows the azimuth and elevation of a directional light', () => {
    mount({ params: { effect: relight() } });
    expect(box('effect.azimuth')).not.toBeNull();
    expect(box('effect.elevation')!.value).toBe('45.0');
    expect(document.querySelector('[data-field="effect.position.0"]')).toBeNull();
    expect(byTest('relight-spot')).toBeNull();
  });

  it('shows the place of a point light, and its following of the FX Tracker', () => {
    mount({ params: { effect: relight({ light: 'point' }) } });
    expect(['0', '1', '2'].map(at => document.querySelector(`[data-field="effect.position.${at}"]`) !== null)).toEqual([true, true, true]);
    expect(document.querySelector('[data-field="effect.target.0"]')).toBeNull();
    expect(byTest('relight-follows')!.textContent).toBe('Source Follows FX Tracker');
    expect(box('effect.azimuth')).toBeNull();
  });

  it('shows the beam and the target of a spotlight', () => {
    const edit = mount({ params: { effect: relight({ light: 'spot' }) } });
    expect(byTest('relight-spot')).not.toBeNull();
    expect(document.querySelector('[data-field="effect.target.1"]')).not.toBeNull();
    expect(byTest('relight-follows')!.textContent).toBe('Spot Follows FX Tracker');
    drag('effect.position.2', 100);
    expect(edit.sent()[0].ops[0].params).toEqual({ effect: { position: [0.5, 0.5, 0.7] } });
  });

  it('chooses the kind of light as a step', () => {
    const edit = mount({ params: { effect: relight() } });
    fireEvent.click(byTest('relight-light')!.querySelector('[data-value="spot"]')!);
    expect(edit.sent()[0].ops[0].params).toEqual({ effect: { light: 'spot' } });
  });

  it('lights nothing with Output Surface Map on: the light is not shown, and only the surfaces are analysed', () => {
    mount({ params: { effect: relight({ light: 'point', output_surface_map: true }) } });
    expect(byTest('relight-output-note')).not.toBeNull();
    expect(byTest('relight-diffuse')).toBeNull();
    expect(byTest('relight-light')).toBeNull();
    expect(byTest('effects-analysis-normals')).not.toBeNull();
    expect(byTest('effects-analysis-depth')).toBeNull();
  });

  it('analyses the depth too where a point light reads it', () => {
    mount({ params: { effect: relight({ light: 'point' }) } });
    expect(byTest('effects-analysis-normals')).not.toBeNull();
    expect(byTest('effects-analysis-depth')).not.toBeNull();
  });
});

describe('the analysis of an effect (video spec §6.2, §7.2, §14.3, §14.4)', () => {
  const held = { 'video.series': { series: [{ media: 'm1', done: [[0, 49]] }] } };

  it('draws what the series of the node hold of the frames that the clip shows, and says where the playhead is not analysed', async () => {
    const edit = mount({ params: { effect: depthMap() }, answers: held, extra: { frame: 60 } });
    await waitForSeries();
    expect(edit.asked('video.series')).toEqual([{ job: { kind: 'depth', target: NODE } }]);
    expect(byTest('effects-analysed-depth')!.textContent).toBe('Analyzed 50%');
    expect(document.querySelectorAll('[data-test="effects-runs-depth"] [data-test="effects-run"]')).toHaveLength(1);
    expect(byTest('effects-not-at-playhead')).not.toBeNull();
  });

  it('says nothing of the playhead where its frame is analysed', async () => {
    mount({ params: { effect: depthMap() }, answers: held, extra: { frame: 10 } });
    await waitForSeries();
    expect(byTest('effects-not-at-playhead')).toBeNull();
  });

  it('asks the jobs of the analysis of the node at Generate', async () => {
    const edit = mount({ params: { effect: relight({ light: 'spot' }) } });
    fireEvent.click(byTest('effects-generate')!);
    await settle();
    expect(edit.ask.mock.calls.map(([job]) => job)).toEqual([{ kind: 'normals', target: NODE }, { kind: 'depth', target: NODE }]);
  });

  it('shows a job of the node that runs, with its stage, how far it has come and the frames it made, and Cancel stops it', async () => {
    const edit = mount({ params: { effect: depthMap() }, answers: held, jobs: [jobOf({ done: [[50, 59]] })] });
    await waitForSeries();
    expect(byTest('effects-job-depth')!.textContent).toContain('Running the model');
    expect(byTest('effects-job-depth')!.textContent).toContain('25%');
    expect(byTest('effects-analysed-depth')!.textContent).toBe('Analyzed 60%');
    fireEvent.click(byTest('effects-cancel-depth')!);
    expect(edit.cancel).toHaveBeenCalledWith('vj3');
  });

  it('says why a job of the node ended where it gives a reason', () => {
    mount({ params: { effect: depthMap() }, jobs: [jobOf({ state: 'ended', outcome: 'done', reason: 'vda_cpu', share: 1 })] });
    expect(byTest('effects-why-depth')!.textContent).toBe('On the processor, the depth of Better is made by the model of Faster.');
  });

  it('asks the series again once a job of the node has ended', async () => {
    const edit = mount({ params: { effect: depthMap() }, answers: held });
    await waitForSeries();
    expect(edit.asked('video.series')).toHaveLength(1);
    edit.finish({ job: 'vj3', kind: 'depth', subject: { timeline: 't1', clip: 'c1', node: 'n1' }, outcome: 'done' });
    await waitForSeries();
    expect(edit.asked('video.series')).toHaveLength(2);
    // A job of another node changes nothing here.
    edit.finish({ job: 'vj4', kind: 'depth', subject: { timeline: 't1', clip: 'c2', node: 'n1' }, outcome: 'done' });
    edit.finish({ job: 'vj5', kind: 'depth', subject: { node: 'n1' }, outcome: 'done' });
    await waitForSeries();
    expect(edit.asked('video.series')).toHaveLength(2);
  });

  it('asks nothing while the effect is on its way to the engine', async () => {
    const edit = mount();
    fireEvent.click(byTest('effects-item-depth_map')!);
    expect((byTest('effects-generate') as HTMLButtonElement).disabled).toBe(true);
    await waitForSeries();
    expect(edit.asked('video.series')).toEqual([]);
  });

  it('says that it cannot ask for the analysis where the palette is not told where the node is', () => {
    const edit = mount({ params: { effect: depthMap() }, told: false });
    expect(byTest('effects-no-place')).not.toBeNull();
    expect(byTest('effects-generate')).toBeNull();
    // The settings work as ever.
    fireEvent.click(checkbox('depth-invert'));
    expect(edit.sent()[0].ops[0].params).toEqual({ effect: { invert: true } });
  });

  it('says that a clip cut from no media has nothing to analyse', () => {
    mount({ params: { effect: depthMap() }, project: projectWith({ source: { kind: 'color', color: '#808080' } }) });
    expect(byTest('effects-no-media')).not.toBeNull();
  });

  it('says that a model that the effect needs is not installed, and opens the AI models panel to download it', async () => {
    const models = {
      runtime: { available: true, device: 'gpu' }, runtimes: [],
      models: [{ id: 'vda_small', title: 'Video Depth Anything Small', state: 'missing' }, { id: 'da2_small', title: 'Depth Anything V2 Small', state: 'installed' }],
    };
    const edit = mount({ params: { effect: depthMap() }, answers: { 'ai.models': models } });
    await settle();
    expect(byTest('effects-models-names')!.textContent).toBe('Video Depth Anything Small');
    fireEvent.click(byTest('effects-models-download')!);
    expect(edit.openSettings).toHaveBeenCalledWith('ai', 'vda_small');
  });

  it('says nothing of the models where those it needs are there', async () => {
    const models = { runtime: { available: true, device: 'gpu' }, runtimes: [], models: [{ id: 'vda_small', title: 'Video Depth Anything Small', state: 'imported' }] };
    mount({ params: { effect: depthMap() }, answers: { 'ai.models': models } });
    await settle();
    expect(byTest('effects-models')).toBeNull();
  });
});

describe('the words of the Effects palette', () => {
  it('are said in English, Chinese and Japanese: labels without a full stop, sentences with one', () => {
    expect(Object.keys(colorAiLabelsZh)).toEqual(Object.keys(colorAiLabelsEn));
    expect(Object.keys(colorAiLabelsJa)).toEqual(Object.keys(colorAiLabelsEn));
    expect(Object.keys(colorAiHintsZh)).toEqual(Object.keys(colorAiHintsEn));
    expect(Object.keys(colorAiHintsJa)).toEqual(Object.keys(colorAiHintsEn));
    for (const table of [colorAiLabelsEn, colorAiLabelsZh, colorAiLabelsJa]) expect(Object.values(table).filter(text => /[.。]$/.test(text))).toEqual([]);
    expect(Object.values(colorAiHintsEn).filter(text => !text.endsWith('.'))).toEqual([]);
    for (const table of [colorAiHintsZh, colorAiHintsJa]) expect(Object.values(table).filter(text => !text.endsWith('。'))).toEqual([]);
  });
});
