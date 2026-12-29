// @vitest-environment jsdom
/**
 * The pages of the pictures that models make (spec of the video AI round, §3.6, §3.7, §3.9, §10.2–§10.5, §17.1, §17.6): what they
 * work out of the motion, Super Scale, a Smooth Cut, UltraNR's source node and patch and the bands of a clip; the inspector's sections
 * of Motion Estimation, Super Scale and a Smooth Cut; the Master Settings; the bands of what models made of a clip; the Motion Effects
 * palette; a Smooth Cut in the effects library and the transition's panel; the cache of AI of the Render Cache panel; and the stage of
 * an export. None of these has been run yet.
 *
 * No bound below is a guess: every number that a test expects is one that it gave, or worked out of it by the rule it tests (a patch of
 * a quarter to three quarters of a picture of 1920 × 1080 lies from 480, 270 to 1440, 810; 90 s left is "About 2 min left").
 */
import { act, cleanup, configure, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AiBridge, AiContext } from '../src/studio/ai/context';
import { AiContextOf } from '../src/studio/ai/context';
import { subjectMatches, type VideoJob, type VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import { MotionEffectsPalette, standingOfNode, whereOf } from '../src/studio/color/ai/MotionEffectsPalette';
import { fullCorrector } from '../src/studio/color/corrector';
import { useNodeEdit, type EditedNode } from '../src/studio/color/useNodeEdit';
import { effectTarget, effectTransaction } from '../src/studio/effects/drop';
import {
  emptyGrade, type Clip, type ClipTrack, type Corrector, type EngineEvent, type Grade, type GradeNode, type Media, type Project, type Timeline,
  type Transition,
} from '../src/studio/engine';
import { MotionSection } from '../src/studio/inspector/ai/MotionSection';
import { SmoothCutSection } from '../src/studio/inspector/ai/SmoothCutSection';
import { SuperScaleSection } from '../src/studio/inspector/ai/SuperScaleSection';
import {
  bandAsks, bandSpans, drawnBySpeedWarp, holdsWithin, masterOf, motionInForce, motionWith, nearestLevel, outputScaleWith, patchOutline,
  runsOf, scalable, sourceNodeId, sourceNr, smoothWith, standingOf, superScaleWith, writtenAutoBins, writtenFrameInterpolation, NEW_SPATIAL,
} from '../src/studio/inspector/ai/picture';
import { TransitionPanel } from '../src/studio/inspector/TransitionPanel';
import type { Commit } from '../src/studio/inspector/useCommit';
import { RenderProgress } from '../src/studio/render/RenderProgress';
import { stageOf, type RenderJob } from '../src/studio/render/renders';
import { CachePanel } from '../src/studio/settings/CachePanel';
import { MasterPanel } from '../src/studio/settings/MasterPanel';
import type { Change } from '../src/studio/timeline/commands';
import { AiBands } from '../src/studio/timeline/ai/AiBands';
import { DEFAULT_SMOOTH_CUT, type SpatialNr } from '../src/studio/videoAiModel';
import type { VideoJobAsk } from '../src/studio/videoAiEngine';
import { clip, media as interview, timeline } from './timeline-fixture';
import { composing } from './composing';
import { likeABrowser } from './mounted';

// The studio marks what its tests find with `data-test`, as the other tests read it.
configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); localStorage.clear(); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); });
const settle = () => act(async () => { for (let turn = 0; turn < 20; turn++) await Promise.resolve(); });
const GIB = 1024 ** 3;

// --- A project: media of a moving picture, a still, camera raw and sound alone; a timeline of a clip of each.

const still: Media = { ...interview, id: 'm2', name: 'Still', facts: { ...interview.facts, video: { ...interview.facts.video!, still: true } } };
const negative: Media = { ...interview, id: 'm3', name: 'Negative', read_by: 'clavilux.fake-raw' };
const song: Media = { ...interview, id: 'm4', name: 'Song', facts: { ...interview.facts, video: null } };
const of = (id: string, media: string, start: number, fields: Partial<Clip> = {}): Clip =>
  clip(id, start, 100, { source: { kind: 'media', media, in: { ticks: 0, scale: 25 } }, ...fields });
const track = (id: string, kind: 'video' | 'audio', clips: Clip[], fields: Partial<ClipTrack> = {}): ClipTrack => ({
  id, kind, name: id.toUpperCase(), enabled: true, locked: false, clips, transitions: [], ...fields,
});
const main = (clips: Clip[] = [of('c1', 'm1', 0), of('c2', 'm1', 100)], transitions: Transition[] = []): Timeline => ({
  ...timeline(), tracks: [track('v1', 'video', clips, { transitions })],
});
const project = (fields: Partial<Project> = {}, timelines: Timeline[] = [main()]): Project => ({
  schema: 6, next_id: 10, bins: [], groups: [], media: [interview, still, negative, song], timelines, ...fields,
});

/** A corrector node of a grade, its params made whole. */
const corrector = (id: string, params: Partial<Corrector> = {}, enabled = true): GradeNode =>
  ({ id, label: '', enabled, kind: 'corrector', params: fullCorrector(params) }) as GradeNode;
/** A grade of `nodes` in a row, the source into the first. */
const serial = (...nodes: GradeNode[]): Grade => ({
  nodes,
  links: [
    ...nodes.map((node, at) => ({ from: at === 0 ? 'source' : nodes[at - 1].id, to: node.id, kind: 'rgb' as const, input: 0 })),
    { from: nodes.length === 0 ? 'source' : nodes[nodes.length - 1].id, to: 'output', kind: 'rgb' as const, input: 0 },
  ],
});
const spatial = (fields: Partial<SpatialNr> = {}): SpatialNr => ({ ...NEW_SPATIAL, ...fields });

// --- What `ai.models` answers: the runtime on a device, and the models of this round, each installed or not.

const modelsOf = (device: 'cpu' | 'gpu', installed: readonly string[], devices: Record<string, 'cpu' | 'gpu' | 'any'> = {}) => ({
  runtime: { available: true, device, wanted: device, loaded: null, cpu: null, gpu: { installed: device === 'gpu', version: null }, memory: { models: 0 } },
  runtimes: [],
  models: ['rife_425', 'realesr_general_x4v3', 'scunet_real_psnr'].map(id => ({
    id, version: '1', title: `Title of ${id}`, purpose: [], licence: 'MIT', source: '', memory: 0, files: [],
    state: installed.includes(id) ? 'installed' as const : 'missing' as const, loaded: false, ...(devices[id] === undefined ? {} : { devices: devices[id] }),
  })),
});

/**
 * A bridge of the test's: it answers each method by `answers` (a result, or a function of the params that gives one; `null` refuses
 * it), else `{}`, and tells the listeners what `emit` gives them.
 */
function bridgeOf(answers: Record<string, unknown> = {}) {
  const listeners = new Set<(event: EngineEvent) => void>();
  const call = vi.fn(async (method: string, params?: Record<string, unknown>, _context?: unknown) => {
    const answer = answers[method];
    if (answer === null) return { ok: false as const, error: { code: -32601, message: `there is no method ${method}` } };
    const result = typeof answer === 'function' ? (answer as (given?: Record<string, unknown>) => unknown)(params) : answer ?? {};
    return { ok: true as const, result };
  });
  const onEvent = (listener: (event: EngineEvent) => void) => {
    listeners.add(listener);
    return () => { listeners.delete(listener); };
  };
  const bridge = { call, onEvent } as unknown as AiBridge;
  const emit = (method: string, params: Record<string, unknown>) => act(() => {
    for (const listener of [...listeners]) listener({ kind: 'notification', session: 1, method, params });
  });
  const calls = (method: string) => call.mock.calls.filter(([each]) => each === method).map(([, params]) => params);
  return { bridge, call, emit, calls };
}

/** A video job as the studio follows it. */
const jobOf = (fields: Partial<VideoJob> = {}): VideoJob => ({
  job: 'vj1', kind: 'super_scale', subject: { media: 'm1' }, lane: 'gpu', state: 'running', stage: 'encoding', share: 0.4, own: true,
  outcome: null, cancelling: false, ...fields,
});

/** The AI context of the studio, of the jobs given, which answer what a page asks of its subject. */
function contextOf(given: Project, bridge: AiBridge, jobs: VideoJob[] = []) {
  const handle: VideoJobsHandle = {
    jobs, ask: vi.fn(async (_job: VideoJobAsk) => 'vj9'), cancel: vi.fn(), dismiss: vi.fn(),
    of: query => jobs.filter(each => subjectMatches(each.subject, query)), onFinished: () => () => {},
  };
  const ctx: AiContext = {
    bridge, session: 1, revision: 5, project: given, onProblem: vi.fn(), openWindow: vi.fn(), openSettings: vi.fn(), jobs: handle,
  };
  return ctx;
}

const select = (field: string) => document.querySelector<HTMLSelectElement>(`[data-field="${field}"] select`)!;
const byTest = (test: string) => screen.getByTestId(test);
const none = (test: string) => screen.queryByTestId(test) === null;

describe('what the picture pages work out', () => {
  it('give a clip the motion of the project until it sets its own, and have Speed Warp draw it only by Optical Flow', () => {
    const warped = project({ ai: { frame_interpolation: { motion: 'speed_warp_better' } } });
    const flowing = of('c1', 'm1', 0, { retime_process: 'optical_flow' });
    expect(motionInForce(warped, flowing)).toEqual({ estimation: 'speed_warp_better', range: 'medium' });
    expect(drawnBySpeedWarp(warped, flowing)).toBe(true);
    expect(drawnBySpeedWarp(warped, of('c1', 'm1', 0))).toBe(false);
    expect(drawnBySpeedWarp(warped, { ...flowing, ai: { motion: { estimation: 'enhanced_better' } } })).toBe(false);
    expect(drawnBySpeedWarp(project(), { ...flowing, ai: { motion: { estimation: 'speed_warp_faster', range: 'large' } } })).toBe(true);

    expect(motionWith(undefined, { estimation: 'enhanced_better' })).toEqual({ estimation: 'enhanced_better' });
    expect(motionWith({ estimation: 'enhanced_better' }, { range: 'large' })).toEqual({ estimation: 'enhanced_better', range: 'large' });
    expect(motionWith({ estimation: 'enhanced_better', range: 'large' }, { estimation: null })).toEqual({ range: 'large' });
    expect(motionWith({ estimation: 'enhanced_better' }, { estimation: null })).toBeNull();
    expect(writtenFrameInterpolation({ motion: 'standard_faster', range: 'medium' })).toEqual({});
    expect(writtenFrameInterpolation({ motion: 'speed_warp_faster', range: 'medium' })).toEqual({ motion: 'speed_warp_faster' });
  });

  it('make a Super Scale of Medium levels, keep a share with Enhanced and take the nearest level without it', () => {
    expect(superScaleWith(null, { factor: 2 })).toEqual({ factor: 2, sharpness: 0.5, noise: 0.5 });
    const enhanced = superScaleWith({ factor: 2, sharpness: 0.5, noise: 0.5 }, { enhanced: true, sharpness: 0.333 });
    expect(enhanced).toEqual({ factor: 2, enhanced: true, sharpness: 0.33, noise: 0.5 });
    expect(superScaleWith({ ...enhanced!, noise: 0.2 }, { enhanced: false })).toEqual({ factor: 2, sharpness: 0.5, noise: 0 });
    expect(superScaleWith(enhanced, { factor: null })).toBeNull();
    expect([0, 0.2, 0.25, 0.5, 0.76, 1].map(nearestLevel)).toEqual([0, 0, 0.5, 0.5, 1, 1]);
    expect(outputScaleWith(null, { mode: 'auto' })).toEqual({ mode: 'auto', sharpness: 0.5, noise: 0.5 });
    expect(outputScaleWith({ mode: 'auto', sharpness: 1, noise: 0 }, { mode: 'x3' })).toEqual({ mode: 'x3', sharpness: 1, noise: 0 });
    // Super Scale is of a moving picture of no camera raw.
    expect([interview, still, negative, song].map(scalable)).toEqual([true, false, false, false]);
  });

  it('keep no settings of a Smooth Cut that are those of one that sets none', () => {
    expect(smoothWith(DEFAULT_SMOOTH_CUT, { mode: 'faster' })).toEqual({ mode: 'faster', speed_warp: true });
    expect(smoothWith({ mode: 'faster', speed_warp: true }, { mode: 'better' })).toBeNull();
    expect(smoothWith(DEFAULT_SMOOTH_CUT, { speed_warp: false })).toEqual({ mode: 'better', speed_warp: false });
  });

  it('find the node that the source goes into first, which alone honours UltraNR, where it is on', () => {
    const first = corrector('n1');
    const second = corrector('n2', { motion: { spatial: spatial({ luma: 20 }) } });
    const grade: Grade = {
      nodes: [first, second],
      links: [{ from: 'source', to: 'n2', kind: 'rgb', input: 0 }, { from: 'n2', to: 'n1', kind: 'rgb', input: 0 },
        { from: 'source', to: 'n1', kind: 'key', input: 0 }, { from: 'n1', to: 'output', kind: 'rgb', input: 0 }],
    };
    expect(sourceNodeId(grade)).toBe('n2');
    expect(sourceNodeId(emptyGrade())).toBeNull();
    expect(sourceNr(of('c1', 'm1', 0, { grade }))).toEqual(spatial({ luma: 20 }));
    expect(sourceNr(of('c1', 'm1', 0, { grade: { ...grade, nodes: [first, corrector('n2', second.params as Partial<Corrector>, false)] } }))).toBeNull();
    // UltraNR on a node that the source does not go into first is kept, and honoured nowhere.
    expect(sourceNr(of('c1', 'm1', 0, { grade: serial(corrector('n1'), second) }))).toBeNull();
  });

  it('lay UltraNR\'s patch on the timeline\'s picture where the clip\'s transform places its picture', () => {
    const unmoved = { x: 0, y: 0, scale: 1, rotation: 0 };
    const quarter: [number, number, number, number] = [0.25, 0.25, 0.5, 0.5];
    const box = [[480, 270], [1440, 270], [1440, 810], [480, 810], [480, 270]];
    expect(patchOutline(quarter, [1920, 1080], [1920, 1080], unmoved)).toEqual(box);
    // A smaller picture of the same shape is fitted to the same place.
    expect(patchOutline(quarter, [1920, 1080], [960, 540], unmoved)).toEqual(box);
    // A square picture lies in the middle, as high as the timeline.
    expect(patchOutline([0, 0, 1, 1], [1920, 1080], [1080, 1080], unmoved)).toEqual([[420, 0], [1500, 0], [1500, 1080], [420, 1080], [420, 0]]);
    // Moved by a quarter of the width, and twice as large about its middle.
    expect(patchOutline(quarter, [1920, 1080], [1920, 1080], { ...unmoved, x: 0.25 })[0]).toEqual([960, 270]);
    expect(patchOutline(quarter, [1920, 1080], [1920, 1080], { ...unmoved, scale: 2 }).slice(0, 3)).toEqual([[0, 0], [1920, 0], [1920, 1080]]);
    // Turned a quarter clockwise about its middle: what was right of the middle is below it.
    const [x, y] = patchOutline(quarter, [1920, 1080], [1920, 1080], { ...unmoved, rotation: 90 })[0];
    expect(x).toBeCloseTo(1230, 6);
    expect(y).toBeCloseTo(60, 6);
  });

  it('hold a band where the items of its frames are made, through the clip\'s speed and direction, and Speed Warp by the first picture of its in-betweens', () => {
    const at = of('c1', 'm1', 0);
    const rate = { num: 25, den: 1 };
    expect(bandSpans(at, rate, interview, [[0, 49]], 'ultra_nr')).toEqual([{ from: 0, to: 0.5 }]);
    expect(bandSpans({ ...at, speed: { num: 2, den: 1 } }, rate, interview, [[0, 99]], 'depth')).toEqual([{ from: 0, to: 0.5 }]);
    expect(bandSpans({ ...at, reverse: true }, rate, interview, [[0, 49]], 'magic_mask')).toEqual([{ from: 0.5, to: 1 }]);
    expect(bandSpans(at, rate, interview, [[10 * 1024 + 512, 10 * 1024 + 512], [11 * 1024 + 1, 11 * 1024 + 1023]], 'speed_warp'))
      .toEqual([{ from: 0.1, to: 0.12 }]);
    expect(bandSpans(at, rate, interview, [], 'ultra_nr')).toEqual([]);
    expect([holdsWithin([[3, 5], [9, 12]], 6, 8), holdsWithin([[3, 5], [9, 12]], 6, 9), holdsWithin([[3, 5]], 0, 2)]).toEqual([false, true, false]);
    expect(runsOf({ series: [{ media: 'm2', done: [[0, 3]] }, { media: 'm1', done: [[9, 12], [3, 5], ['x', 1]] }] }, 'm1')).toEqual([[3, 5], [9, 12]]);
    expect(runsOf({ series: [] }, 'm1')).toEqual([]);
  });

  it('ask the bands of Speed Warp, UltraNR and each Depth Map and Magic Mask of a clip, of the jobs that make their series', () => {
    const grade = serial(corrector('n1', { motion: { spatial: spatial() } }), corrector('n2', {
      effect: { kind: 'depth_map', quality: 'better', preview: true, invert: false, far: 0, near: 1, gamma: 1, post_filter: 0, contract: 0, blur: 0,
        blanking: 'automatic', crop: [0, 0, 0, 0] },
      magic_mask: { objects: [{ id: 'o1', clicks: [{ frame: 7, x: 0.5, y: 0.5, add: true }] }], quality: 'faster' },
    }));
    const warped = of('c1', 'm1', 0, { retime_process: 'optical_flow', ai: { motion: { estimation: 'speed_warp_better' } }, grade });
    const target = { grade: { level: 'clip' as const, timeline: 't1', clip: 'c1' } };
    expect(bandAsks(project(), 't1', warped).map(each => [each.id, each.job])).toEqual([
      ['speed_warp', { kind: 'speed_warp', timeline: 't1', clip: 'c1' }],
      ['ultra_nr', { kind: 'ultra_nr', timeline: 't1', clip: 'c1' }],
      ['depth:n2', { kind: 'depth', target: { ...target, node: 'n2' } }],
      ['mask:n2', { kind: 'magic_mask', target: { ...target, node: 'n2' }, direction: 'both', frame: 7 }],
    ]);
    expect(bandAsks(project(), 't1', of('c1', 'm1', 0))).toEqual([]);
  });

  it('tell how a model stands: installed, and on the processor where the runtime or its sessions are there', () => {
    const missing = standingOf(modelsOf('gpu', []) as never, 'rife_425');
    expect(missing).toEqual({ id: 'rife_425', title: 'Title of rife_425', installed: false, onProcessor: false });
    expect(standingOf(modelsOf('cpu', ['scunet_real_psnr']) as never, 'scunet_real_psnr')?.onProcessor).toBe(true);
    expect(standingOf(modelsOf('gpu', ['scunet_real_psnr'], { scunet_real_psnr: 'cpu' }) as never, 'scunet_real_psnr')?.onProcessor).toBe(true);
    expect(standingOf(modelsOf('gpu', []) as never, 'no_such_model')).toBeNull();
    expect(standingOf(null, 'rife_425')).toBeNull();
  });

  it('give the Master Settings of a project that sets none their defaults, and write the Automatic Smart Bins only where they are on', () => {
    expect(masterOf(project())).toEqual({
      interpolation: { motion: 'standard_faster', range: 'medium' }, output: null, speakers: false, bins: { people: false, sound: false },
    });
    expect(writtenAutoBins({ people: true, sound: false })).toEqual({ people: true });
    expect(writtenAutoBins({ people: false, sound: false })).toEqual({});
  });
});

describe('the section of Motion Estimation', () => {
  const mount = (given: Clip, onApply = vi.fn(async (_ops: unknown[]) => true), answers: Record<string, unknown> = {}, ctx: AiContext | null = null) => {
    const { bridge, call } = bridgeOf(answers);
    const shown = project({}, [main([given])]);
    const view = render(<AiContextOf.Provider value={ctx}>
      <MotionSection bridge={bridge} session={1} revision={5} project={shown} timeline={main([given])} clip={given} onApply={onApply} onProblem={vi.fn()} />
    </AiContextOf.Provider>);
    return { view, onApply, call };
  };

  it('sets a mode and a range of the clip\'s own, and gives them back to the project in one step', () => {
    const { onApply } = mount(of('c1', 'm1', 0));
    expect(byTest('motion-section').dataset.clip).toBe('c1');
    expect(select('motion-estimation').value).toBe('project');
    expect([...select('motion-estimation').options].map(option => option.textContent)).toEqual([
      'Project Settings', 'Standard Faster', 'Standard Better', 'Enhanced Faster', 'Enhanced Better', 'Speed Warp Faster', 'Speed Warp Better',
    ]);
    fireEvent.change(select('motion-estimation'), { target: { value: 'speed_warp_better' } });
    expect(onApply).toHaveBeenLastCalledWith([{ op: 'set_clip_ai', timeline: 't1', clip: 'c1', motion: { estimation: 'speed_warp_better' } }]);
    cleanup();
    const set = mount(of('c1', 'm1', 0, { ai: { motion: { estimation: 'speed_warp_better' } } }));
    fireEvent.change(select('motion-range'), { target: { value: 'large' } });
    expect(set.onApply).toHaveBeenLastCalledWith([{ op: 'set_clip_ai', timeline: 't1', clip: 'c1', motion: { estimation: 'speed_warp_better', range: 'large' } }]);
    fireEvent.change(select('motion-estimation'), { target: { value: 'project' } });
    expect(set.onApply).toHaveBeenLastCalledWith([{ op: 'set_clip_ai', timeline: 't1', clip: 'c1', motion: { range: 'large' } }]);
    fireEvent.change(select('motion-range'), { target: { value: 'project' } });
    expect(set.onApply).toHaveBeenLastCalledWith([{ op: 'set_clip_ai', timeline: 't1', clip: 'c1', motion: null }]);
    // Repeating an already applied setting sends nothing.
    set.onApply.mockClear();
    fireEvent.change(select('motion-range'), { target: { value: 'project' } });
    expect(set.onApply).not.toHaveBeenCalled();
  });

  it('says where the Retime Process is not Optical Flow that the two are used by it, and shows nothing of a still', () => {
    mount(of('c1', 'm1', 0));
    expect(none('motion-not-flow')).toBe(false);
    cleanup();
    mount(of('c1', 'm1', 0, { retime_process: 'optical_flow' }));
    expect(none('motion-not-flow')).toBe(true);
    cleanup();
    mount(of('c3', 'm2', 0));
    expect(none('motion-section')).toBe(true);
  });

  it('says of a clip that Speed Warp draws that its model is missing, which Download opens the panel of, and how far its job has come', async () => {
    const warped = of('c1', 'm1', 0, { retime_process: 'optical_flow', ai: { motion: { estimation: 'speed_warp_faster' } } });
    const { bridge } = bridgeOf({ 'ai.models': modelsOf('gpu', []) });
    const ctx = contextOf(project(), bridge, [jobOf({ kind: 'speed_warp', subject: { timeline: 't1', clip: 'c1' }, stage: 'running_model', share: 0.25, eta: 90 })]);
    mount(warped, undefined, { 'ai.models': modelsOf('gpu', []) }, ctx);
    await settle();
    expect(none('motion-speed-warp')).toBe(false);
    expect(byTest('picture-model-missing').textContent).toContain('Title of rife_425');
    fireEvent.click(byTest('picture-model-download'));
    expect(ctx.openSettings).toHaveBeenCalledWith('ai', 'rife_425');
    expect(byTest('picture-job-stage').textContent).toBe('Running the model');
    expect(byTest('picture-job-left').textContent).toBe('About 2 min left');
    fireEvent.click(byTest('picture-job-cancel'));
    expect(ctx.jobs.cancel).toHaveBeenCalledWith('vj1');
  });
});

describe('the section of Super Scale', () => {
  const mount = (media: Media, answers: Record<string, unknown> = {}, ctx: AiContext | null = null) => {
    const onApply = vi.fn(async (_ops: unknown[]) => true);
    const { bridge } = bridgeOf(answers);
    const given = project({ media: [media, still, song] });
    const cut = of('c1', media.id, 0);
    render(<AiContextOf.Provider value={ctx}>
      <SuperScaleSection bridge={bridge} session={1} revision={5} project={given} timeline={main([cut])} clip={cut} onApply={onApply} onProblem={vi.fn()} />
    </AiContextOf.Provider>);
    return { onApply };
  };
  const scaled = (fields: Partial<NonNullable<NonNullable<Media['ai']>['super_scale']>> = {}): Media => ({
    ...interview, ai: { super_scale: { factor: 2, sharpness: 0.5, noise: 0.5, ...fields } },
  });

  it('sets 2x, 3x or 4x of the media at Medium levels, and None takes it away', () => {
    const { onApply } = mount(interview);
    expect(byTest('super-scale-section').dataset.media).toBe('m1');
    expect([...select('super-scale').options].map(option => option.textContent)).toEqual(['None', '2x', '3x', '4x']);
    expect(document.querySelector('[data-field="super-scale-sharpness"]')).toBeNull();
    fireEvent.change(select('super-scale'), { target: { value: '2' } });
    expect(onApply).toHaveBeenLastCalledWith([{ op: 'set_media_ai', id: 'm1', super_scale: { factor: 2, sharpness: 0.5, noise: 0.5 } }]);
    cleanup();
    const set = mount(scaled());
    fireEvent.change(select('super-scale'), { target: { value: 'none' } });
    expect(set.onApply).toHaveBeenLastCalledWith([{ op: 'set_media_ai', id: 'm1', super_scale: null }]);
  });

  it('takes the levels Low, Medium and High without Enhanced, and keeps a share with it', () => {
    const { onApply } = mount(scaled());
    expect([...select('super-scale-sharpness').options].map(option => option.textContent)).toEqual(['Low', 'Medium', 'High']);
    fireEvent.change(select('super-scale-noise'), { target: { value: '1' } });
    expect(onApply).toHaveBeenLastCalledWith([{ op: 'set_media_ai', id: 'm1', super_scale: { factor: 2, sharpness: 0.5, noise: 1 } }]);
    fireEvent.click(byTest('super-scale-enhanced'));
    expect(onApply).toHaveBeenLastCalledWith([{ op: 'set_media_ai', id: 'm1', super_scale: { factor: 2, enhanced: true, sharpness: 0.5, noise: 1 } }]);
    cleanup();
    const enhanced = mount(scaled({ enhanced: true, sharpness: 0.3 }));
    expect(document.querySelector('[data-field="super-scale-sharpness"] input')).not.toBeNull();
    fireEvent.click(byTest('super-scale-enhanced'));
    expect(enhanced.onApply).toHaveBeenLastCalledWith([{ op: 'set_media_ai', id: 'm1', super_scale: { factor: 2, sharpness: 0.5, noise: 0.5 } }]);
  });

  it('says that camera raw is not scaled, in place of its fields', () => {
    mount(negative);
    expect(none('super-scale-raw')).toBe(false);
    expect(document.querySelector('[data-field="super-scale"]')).toBeNull();
  });

  it('warns that it runs on the processor, and shows how far the job of the media has come', async () => {
    const answers = { 'ai.models': modelsOf('cpu', ['realesr_general_x4v3']) };
    const { bridge } = bridgeOf(answers);
    const ctx = contextOf(project(), bridge, [jobOf({ share: 0.4, eta: 30 })]);
    mount(scaled(), answers, ctx);
    await settle();
    expect(none('picture-processor')).toBe(false);
    expect(none('picture-model-missing')).toBe(true);
    expect(byTest('picture-job-stage').textContent).toBe('Encoding');
    expect(byTest('picture-job').textContent).toContain('40%');
    expect(byTest('picture-job-left').textContent).toBe('Less than a minute left');
    expect(none('super-scale-pending')).toBe(false);
  });
});

describe('the section of a Smooth Cut', () => {
  const cut = (smooth?: Transition['smooth']): Transition => ({
    id: 'x1', kind: 'smooth_cut', left: 'c1', right: 'c2', length: 4, align: 'center', ...(smooth === undefined ? {} : { smooth }),
  });
  const mount = (transition: Transition) => {
    const onApply = vi.fn(async (_ops: unknown[]) => true);
    const { bridge } = bridgeOf();
    render(<SmoothCutSection bridge={bridge} session={1} revision={5} timeline={main()} transition={transition} onApply={onApply} onProblem={vi.fn()} />);
    return { onApply };
  };

  it('sets its Mode and Speed Warp, and keeps nothing where they are those of one that sets none', () => {
    const { onApply } = mount(cut());
    expect(byTest('smooth-cut-section').dataset.transition).toBe('x1');
    expect(select('smooth-mode').value).toBe('better');
    fireEvent.change(select('smooth-mode'), { target: { value: 'faster' } });
    expect(onApply).toHaveBeenLastCalledWith([{ op: 'set_transition', timeline: 't1', id: 'x1', smooth: { mode: 'faster', speed_warp: true } }]);
    fireEvent.click(byTest('smooth-speed-warp'));
    expect(onApply).toHaveBeenLastCalledWith([{ op: 'set_transition', timeline: 't1', id: 'x1', smooth: { mode: 'faster', speed_warp: false } }]);
    cleanup();
    const faster = mount(cut({ mode: 'faster', speed_warp: true }));
    fireEvent.change(select('smooth-mode'), { target: { value: 'better' } });
    expect(faster.onApply).toHaveBeenLastCalledWith([{ op: 'set_transition', timeline: 't1', id: 'x1', smooth: null }]);
    expect(none('smooth-by-flow')).toBe(true);
  });

  it('is a transition of picture that the effects library puts on a cut for a second, and that the panel makes another kind without its settings', () => {
    const target = effectTarget(timeline(), 'smooth_cut', 'v1', 100, 100, 1);
    expect(target).toEqual({ kind: 'cut', track: 'v1', left: 'c1', right: 'c2', cut: 100, align: 'center', existing: null });
    expect(effectTransaction(timeline(), 17, 'smooth_cut', target!, '')).toEqual({
      revision: 17, ops: [{ edit: 'add_transition', timeline: 't1', left: 'c1', right: 'c2', kind: 'smooth_cut', length: 25, align: 'center' }],
    });

    const shown = main(undefined, [cut({ mode: 'faster', speed_warp: false })]);
    const lane = shown.tracks[0] as ClipTrack;
    const built: (Change[] | null)[] = [];
    const commit = vi.fn(async (build: (current: Timeline) => Change[] | null) => { built.push(build(shown)); return true; });
    render(<TransitionPanel transition={lane.transitions[0]} track={lane} timeline={shown} commit={commit as unknown as Commit} />);
    expect([...select('kind').options].map(option => option.value)).toEqual(['dissolve', 'dip_black', 'dip_white', 'smooth_cut']);
    fireEvent.change(select('kind'), { target: { value: 'dissolve' } });
    expect(built).toEqual([[
      { op: 'set_transition', timeline: 't1', id: 'x1', smooth: null },
      { edit: 'set_transition', timeline: 't1', id: 'x1', kind: 'dissolve' },
    ]]);
  });
});

describe('the Master Settings', () => {
  const mount = (given: Project = project()) => {
    const onProblem = vi.fn();
    const { bridge, calls } = bridgeOf({ 'transaction.apply': { revision: 8 } });
    render(<MasterPanel bridge={bridge} session={1} revision={5} project={given} onProblem={onProblem} />);
    const sent = () => calls('transaction.apply');
    return { sent, onProblem };
  };

  it('send each change at once as the setting it changes, whole, and nothing that the project sets already', async () => {
    const { sent } = mount();
    expect(byTest('master-panel')).toBeTruthy();
    fireEvent.change(byTest('master-motion'), { target: { value: 'standard_faster' } });
    expect(sent()).toEqual([]);
    fireEvent.change(byTest('master-motion'), { target: { value: 'speed_warp_faster' } });
    fireEvent.change(byTest('master-range'), { target: { value: 'large' } });
    fireEvent.change(byTest('master-output'), { target: { value: 'auto' } });
    fireEvent.click(byTest('master-speaker-detection'));
    fireEvent.click(byTest('master-bins-people'));
    await settle();
    expect(sent()).toEqual([
      { ops: [{ op: 'set_project_ai', frame_interpolation: { motion: 'speed_warp_faster' } }] },
      { ops: [{ op: 'set_project_ai', frame_interpolation: { motion: 'speed_warp_faster', range: 'large' } }] },
      { ops: [{ op: 'set_project_ai', output_super_scale: { mode: 'auto', sharpness: 0.5, noise: 0.5 } }] },
      { ops: [{ op: 'set_project_ai', speaker_detection: true }] },
      { ops: [{ op: 'set_project_ai', auto_bins: { people: true } }] },
    ]);
  });

  it('takes Output Scaling\'s Super Scale away by None, and its levels to shares with Enhanced', async () => {
    const { sent } = mount(project({ ai: { output_super_scale: { mode: 'x2', sharpness: 1, noise: 0 } } }));
    fireEvent.click(byTest('master-output-enhanced'));
    fireEvent.change(byTest('master-output'), { target: { value: 'none' } });
    await settle();
    expect(sent()).toEqual([
      { ops: [{ op: 'set_project_ai', output_super_scale: { mode: 'x2', enhanced: true, sharpness: 1, noise: 0 } }] },
      { ops: [{ op: 'set_project_ai', output_super_scale: null }] },
    ]);
  });

  it('leave Enter and Escape in a share to an input method that is putting a number together', async () => {
    const { sent } = mount(project({ ai: { output_super_scale: { mode: 'x2', enhanced: true, sharpness: 1, noise: 0 } } }));
    const share = byTest('master-output-sharpness') as HTMLInputElement;
    fireEvent.change(share, { target: { value: '0.25' } });
    fireEvent.keyDown(share, composing('Enter'));
    await settle();
    expect(sent()).toEqual([]);
    fireEvent.keyDown(share, composing('Escape'));
    expect(share.value).toBe('0.25');
    fireEvent.keyDown(share, { key: 'Enter' });
    await settle();
    expect(sent()).toEqual([{ ops: [{ op: 'set_project_ai', output_super_scale: { mode: 'x2', enhanced: true, sharpness: 0.25, noise: 0 } }] }]);
  });
});

describe('the bands of what models made of a clip', () => {
  const grade = serial(corrector('n1', { motion: { spatial: spatial() } }), corrector('n2', {
    effect: { kind: 'depth_map', quality: 'better', preview: true, invert: false, far: 0, near: 1, gamma: 1, post_filter: 0, contract: 0, blur: 0,
      blanking: 'automatic', crop: [0, 0, 0, 0] },
  }));
  const warped = of('c1', 'm1', 0, { retime_process: 'optical_flow', ai: { motion: { estimation: 'speed_warp_better' } }, grade });
  const series = (params?: Record<string, unknown>) => {
    const kind = (params?.job as { kind: string }).kind;
    const done = kind === 'speed_warp' ? [[10 * 1024 + 512, 10 * 1024 + 512]] : kind === 'ultra_nr' ? [[0, 49]] : [[50, 99]];
    return { series: [{ media: 'm1', done }] };
  };
  const mount = (shown = warped) => {
    const tools = bridgeOf({ 'video.series': series });
    const ctx = contextOf(project({}, [main([shown])]), tools.bridge);
    const bands = <AiBands clip={shown} media={interview} pixelsPerFrame={0} rate={{ num: 25, den: 1 }} bridge={tools.bridge} session={1} />;
    const view = render(<AiContextOf.Provider value={ctx}>{bands}</AiContextOf.Provider>);
    return { ...tools, changeProject: (fields: Partial<Project>) => {
      view.rerender(<AiContextOf.Provider value={{ ...ctx, project: project(fields, [main([shown])]) }}>{bands}</AiContextOf.Provider>);
    } };
  };
  /** The spans that a band draws, each from and to as shares of the clip. */
  const spans = (band: string) => [...document.querySelectorAll<HTMLElement>(`[data-band="${band}"] .picture-ai-band-run`)]
    .map(each => [Number(each.dataset.from), Number(each.dataset.to)]);

  it('draw over the spans of the clip whose frames the series of each kind hold', async () => {
    const { calls } = mount();
    await settle();
    expect(calls('video.series').map(params => (params?.job as { kind: string }).kind)).toEqual(['speed_warp', 'ultra_nr', 'depth']);
    expect(spans('ultra_nr')).toEqual([[0, 0.5]]);
    expect(spans('depth:n2')).toEqual([[0.5, 1]]);
    expect(spans('speed_warp')).toEqual([[0.1, 0.11]]);
    expect(byTest('ai-bands').getAttribute('aria-hidden')).toBe('true');
  });

  it('follow the project motion setting while the clip and its element stay the same', async () => {
    const { calls, changeProject } = mount({ ...warped, ai: undefined });
    await settle();
    expect(calls('video.series').map(params => (params?.job as { kind: string }).kind)).toEqual(['ultra_nr', 'depth']);
    expect(document.querySelector('[data-band="speed_warp"]')).toBeNull();
    changeProject({ ai: { frame_interpolation: { motion: 'speed_warp_better' } } });
    await settle();
    expect(calls('video.series').slice(-3).map(params => (params?.job as { kind: string }).kind)).toEqual(['speed_warp', 'ultra_nr', 'depth']);
    expect(spans('speed_warp')).toEqual([[0.1, 0.11]]);
    changeProject({});
    await settle();
    expect(document.querySelector('[data-band="speed_warp"]')).toBeNull();
  });

  it('are asked again a second after a job of their kinds tells of itself, and not for a job of another kind', async () => {
    vi.useFakeTimers();
    const { calls, emit } = mount();
    await settle();
    expect(calls('video.series')).toHaveLength(3);
    emit('video.job.progress', { job: 'vj3', kind: 'ultra_nr', subject: { timeline: 't1', clip: 'c1' }, stage: 'running_model', share: 0.5 });
    emit('video.job.progress', { job: 'vj3', kind: 'ultra_nr', subject: { timeline: 't1', clip: 'c1' }, stage: 'running_model', share: 0.6 });
    await act(async () => { vi.advanceTimersByTime(1000); });
    await settle();
    expect(calls('video.series')).toHaveLength(6);
    emit('video.job.progress', { job: 'vj4', kind: 'transcribe', subject: { media: 'm1' }, stage: 'recognising_speech', share: 0.5 });
    await act(async () => { vi.advanceTimersByTime(1000); });
    await settle();
    expect(calls('video.series')).toHaveLength(6);
  });
});

describe('the Motion Effects palette', () => {
  const target = { level: 'clip' as const, timeline: 't1', clip: 'c1' };
  /** The palette on the node `node` of the clip's grade `grade`, as the palettes give it, with the AI context of the project. */
  const mount = (grade: Grade, node: string, answers: Record<string, unknown> = {}, edited: Partial<EditedNode> = {}) => {
    const tools = bridgeOf({ 'transaction.apply': { revision: 11 }, ...answers });
    const cut = of('c1', 'm1', 0, { grade });
    const given = project({}, [main([cut])]);
    const ctx = contextOf(given, tools.bridge);
    const shown = grade.nodes.find(each => each.id === node)!;
    const context: EditedNode = {
      bridge: tools.bridge, session: 1, revision: 10, target, clip: 'c1', clock: 'clock', timelineFrame: 12, playing: false, node: shown, frame: 12,
      onFailure: vi.fn(), ...edited,
    };
    function Palette() {
      const edit = useNodeEdit(context);
      return <MotionEffectsPalette edit={edit} edited={context} bridge={tools.bridge} session={1} />;
    }
    const view = render(<AiContextOf.Provider value={ctx}><Palette /></AiContextOf.Provider>);
    return { ...tools, view, context, given };
  };
  const sentOps = (calls: (method: string) => (Record<string, unknown> | undefined)[]) =>
    calls('transaction.apply').map(params => (params?.ops as { params: unknown }[]).map(op => op.params));

  it('sets UltraNR on the node that the source goes into first, as a Spatial NR of its own', async () => {
    const { calls } = mount(serial(corrector('n1'), corrector('n2')), 'n1');
    expect(byTest('motion-effects-palette').dataset.standing).toBe('source');
    expect(none('motion-effects-why')).toBe(true);
    fireEvent.change(byTest('ultra-nr-mode'), { target: { value: 'ultra' } });
    await settle();
    expect(calls('transaction.apply')).toEqual([{
      revision: 10, ops: [{ op: 'set_node', grade: target, id: 'n1', params: { motion: { spatial: { ...NEW_SPATIAL } } } }],
    }]);
  });

  it('is disabled on any other node, and on a grade that holds no Motion Effects, with a sentence that says why', () => {
    mount(serial(corrector('n1'), corrector('n2')), 'n2');
    expect(byTest('motion-effects-why').textContent).toBe('UltraNR works on the first node that the source goes into. Choose that node to set it.');
    expect((byTest('ultra-nr-mode') as HTMLSelectElement).disabled).toBe(true);
    cleanup();
    mount(serial(corrector('n1')), 'n1', {}, { target: { level: 'timeline', timeline: 't1' } });
    expect(byTest('motion-effects-palette').dataset.standing).toBe('clip_only');
    // The default node 01 of a grade that has none is the one that the source goes into first, once it is made.
    const shown = project({}, [main([of('c1', 'm1', 0)])]);
    const made = { target, node: corrector('n9'), before: [{ edit: 'add_serial', grade: target, node: 'source' }] } as unknown as EditedNode;
    expect(standingOfNode(made, whereOf(shown, made))).toBe('source');
  });

  it('analyses the noise of the clip at the playhead and writes the thresholds and the patch it measured in one step', async () => {
    const analysed = { luma: 12.34567, chroma: 20, patch: [0.1, 0.2, 0.1, 0.1] };
    const { calls } = mount(serial(corrector('n1', { motion: { spatial: spatial() } })), 'n1', { 'video.nr_analyze': analysed });
    fireEvent.click(byTest('ultra-nr-analyze'));
    await settle();
    expect(calls('video.nr_analyze')).toEqual([{ timeline: 't1', clip: 'c1', frame: 12 }]);
    expect(sentOps(calls)).toEqual([[{ motion: { spatial: { luma: 12.346, chroma: 20, patch: [0.1, 0.2, 0.1, 0.1] } } }]]);
  });

  it('moves the thresholds together where they are linked, and Chroma Threshold shows Luma Threshold\'s', async () => {
    const { calls } = mount(serial(corrector('n1', { motion: { spatial: spatial({ luma: 10, chroma: 40 }) } })), 'n1');
    expect(document.querySelector<HTMLInputElement>('[data-field="motion.spatial.chroma"] input')!.value).toBe('10.0');
    fireEvent.click(byTest('ultra-nr-link'));
    await settle();
    expect(sentOps(calls)).toEqual([[{ motion: { spatial: { linked: false } } }]]);
  });

  it('has the view draw the patch where the clip places it until it is hidden', async () => {
    const { calls } = mount(serial(corrector('n1', { motion: { spatial: spatial({ patch: [0.25, 0.25, 0.5, 0.5] }) } })), 'n1');
    fireEvent.click(byTest('ultra-nr-patch'));
    await settle();
    expect(calls('view.overlay')).toEqual([{
      monitor: 'timeline', overlay: { canvas: [1920, 1080], lines: [[[480, 270], [1440, 270], [1440, 810], [480, 810], [480, 270]]], dots: [] },
    }]);
    fireEvent.click(byTest('ultra-nr-patch'));
    await settle();
    expect(calls('view.overlay').at(-1)).toEqual({ monitor: 'timeline', overlay: null });
  });
});

describe('the cache of AI and the stage of an export', () => {
  it('show what the cache of AI holds of its room, and delete it only once asked again', async () => {
    let held = 2 * GIB;
    const { bridge, calls } = bridgeOf({
      'cache.status': null,
      'video.cache': () => ({ bytes: held, room: 64 * GIB, kinds: [] }),
      'video.cache.clear': () => { const bytes = held; held = 0; return { bytes }; },
    });
    render(<CachePanel bridge={bridge} project={null} />);
    await settle();
    expect(byTest('ai-cache-used').textContent).toContain('2.00 GB / 64.0 GB');
    fireEvent.click(byTest('ai-cache-delete'));
    expect(calls('video.cache.clear')).toEqual([]);
    fireEvent.click(byTest('ai-cache-keep'));
    expect(none('ai-cache-ask')).toBe(true);
    fireEvent.click(byTest('ai-cache-delete'));
    fireEvent.click(byTest('ai-cache-confirm'));
    await settle();
    expect(calls('video.cache.clear')).toEqual([{}]);
    expect(byTest('ai-cache-deleted').textContent).toBe('Deleted 2.00 GB.');
    expect(byTest('ai-cache-used').textContent).toContain('0.00 GB / 64.0 GB');
  });

  it('leave Enter and Escape in the room of the cache to an input method that is putting a number together', async () => {
    const { bridge, calls } = bridgeOf({ 'cache.status': null, 'cache.budget': null, 'video.cache': { bytes: 0, room: 64 * GIB, kinds: [] } });
    render(<CachePanel bridge={bridge} project={null} />);
    await settle();
    const room = byTest('cache-room') as HTMLInputElement;
    fireEvent.change(room, { target: { value: '300' } });
    fireEvent.keyDown(room, composing('Enter'));
    await settle();
    expect(calls('cache.budget')).toEqual([]);
    fireEvent.keyDown(room, composing('Escape'));
    expect(room.value).toBe('300');
    fireEvent.keyDown(room, { key: 'Enter' });
    await settle();
    expect(calls('cache.budget').map(params => params?.project_bytes)).toEqual([300 * GIB]);
  });

  it('say what an export waits for before its first frame, and nothing once it writes frames', () => {
    expect([stageOf('super_scale'), stageOf('stems'), stageOf('frames'), stageOf(undefined)]).toEqual(['super_scale', 'stems', null, null]);
    const job: RenderJob = {
      job: 'render-1', session: 1, name: 'Main', codec: null, state: 'running', frame: 0, frames: 200, fps: 0, path: null, encoder: null,
      fallback: false, message: null, stage: 'super_scale',
    };
    const view = render(<RenderProgress job={job} onCancel={() => {}} onReveal={async () => true} onDismiss={() => {}} />);
    expect(byTest('render-stage').textContent).toBe('Super Scale The export waits for Super Scale to make the files that it needs.');
    view.rerender(<RenderProgress job={{ ...job, stage: 'stems' }} onCancel={() => {}} onReveal={async () => true} onDismiss={() => {}} />);
    expect(byTest('render-stage').dataset.stage).toBe('stems');
    view.rerender(<RenderProgress job={{ ...job, stage: null, frame: 20 }} onCancel={() => {}} onReveal={async () => true} onDismiss={() => {}} />);
    expect(none('render-stage')).toBe(true);
  });
});
