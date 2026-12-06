// @vitest-environment jsdom
/**
 * The Scene Detect window of the Media page and Detect Scene Cuts (spec of the video AI round, §13.1, §17.1 and §17.6; Reference
 * Manual 20, pp. 458–464): what they work out without the page (`scenes/model.ts`: the frames of media, the cut list that the
 * threshold and the user's own changes make, Prune, the steps along the list, the graph, the file of a cut list), the actions of the
 * menus (`ai/actions/scenes.ts`), the window on a bridge of the test's, in an AI context whose jobs the shell's own `useVideoJobs`
 * follows, and the dialog of Detect Scene Cuts. None of these has been run yet.
 *
 * No bound below is a guess: every number that a test expects is one that it gave, or worked out from it. The probabilities travel
 * as `f32`, so 0.9 comes back as 0.8999999762: the graph's lines are written to a hundredth, where each is exact (a line of 0.9 ends
 * at 100 × (1 − 0.9) = 10). The media is 10 s at 25 frames a second (250 frames) from 01:00:00:00, so frame 50 is 01:00:02:00, and
 * a frame's line lies at (frame + 0.5) / 250 × 1000 across the box of the graph (frame 50 at 202, frame 120 at 482). Playing steps a
 * frame every 1000 / 25 = 40 ms.
 */
import { act, cleanup, configure, fireEvent, render, screen } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  scenesHintsEn, scenesHintsJa, scenesHintsZh, scenesLabelsEn, scenesLabelsJa, scenesLabelsZh,
} from '../src/messages/scenes';
import { detectSceneCuts, openSceneDetector } from '../src/studio/ai/actions/scenes';
import type { AiBridge, AiContext } from '../src/studio/ai/context';
import { useVideoJobs, type VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import type { Clip, ClipTrack, EngineEvent, Media, Project, Timeline } from '../src/studio/engine';
import { DetectCutsDialog } from '../src/studio/scenes/DetectCutsDialog';
import {
  clipsToCut, columnsOf, columnsPath, cutFileName, cutFileText, cutList, cutsPath, decisionsOfLoaded, decodeValues, detectCutsJob,
  frameAtShare, frameCount, joinRuns, mediaToDetect, nextCut, pictureTracks, previousCut, pruned, readCutFile, roundThreshold, runsMinus,
  shownSpan, startFor, tracksOnAtFirst, typedThreshold, withCut, withoutCut, type Probabilities,
} from '../src/studio/scenes/model';
import { SceneDetectWindow } from '../src/studio/scenes/SceneDetectWindow';
import type { VideoJobAsk } from '../src/studio/videoAiEngine';
import { likeABrowser } from './mounted';
import { clip, media as interview, timeline } from './timeline-fixture';

// The studio marks what its tests find with `data-test`, as the other tests read it.
configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); localStorage.clear(); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let turn = 0; turn < 50; turn++) await Promise.resolve(); });

// --- A project: a film of 10 s at 25 frames a second from 01:00:00:00, a still, and a timeline of the film's clips.

const COUNT = 250;
const DIGEST = 'f'.repeat(64);
const film: Media = {
  ...interview, id: 'm1', name: 'Interview.mov', identity: { ...interview.identity, digest: DIGEST },
  facts: { ...interview.facts, duration: { ticks: 250, scale: 25 }, timecode: { frame: 90000 } },
};
const poster: Media = { ...interview, id: 'm2', name: 'Poster', facts: { ...interview.facts, video: { ...interview.facts.video!, still: true } } };
const of = (id: string, media: string, start: number, length: number): Clip =>
  clip(id, start, length, { source: { kind: 'media', media, in: { ticks: 0, scale: 25 } } });
const track = (id: string, kind: 'video' | 'audio', clips: Clip[], fields: Partial<ClipTrack> = {}): ClipTrack => ({
  id, kind, name: id, enabled: true, locked: false, clips, transitions: [], ...fields,
});
const main: Timeline = {
  ...timeline(),
  tracks: [
    track('V1', 'video', [of('c1', 'm1', 0, 100), of('c2', 'm1', 100, 100)]),
    track('V2', 'video', [of('c3', 'm1', 0, 50)], { locked: true }),
    track('V3', 'video', [of('c4', 'm2', 0, 50)]),
    track('A1', 'audio', [of('a1', 'm1', 0, 100)]),
  ],
};
const stills: Timeline = { ...timeline(), id: 't2', name: 'Stills', tracks: [track('V1', 'video', [of('s1', 'm2', 0, 50)])] };
const project = (fields: Partial<Project> = {}): Project => ({
  schema: 6, next_id: 10, bins: [], groups: [], media: [film, poster], timelines: [main, stills], ...fields,
});

// --- The probabilities of the film: a cut at 50 with a lesser one beside it at 51, one below the threshold at 120, and a pair at
// 199 and 200. At the threshold of 0.5 the list is 50, 51, 199 and 200.

const PROBABILITIES: Readonly<Record<number, number>> = { 50: 0.9, 51: 0.6, 120: 0.3, 199: 0.7, 200: 0.8 };
const VALUES = Array.from({ length: COUNT }, (_, frame) => PROBABILITIES[frame] ?? 0);

/** Numbers as `scene.probabilities` sends them: the base64 of their `f32`, little endian. */
function encode(values: readonly number[]): string {
  const bytes = new Uint8Array(values.length * 4);
  const view = new DataView(bytes.buffer);
  values.forEach((value, at) => view.setFloat32(at * 4, value, true));
  let text = '';
  for (const byte of bytes) text += String.fromCharCode(byte);
  return btoa(text);
}

/** The probabilities of the film as the window holds them once it read the runs given. */
function foundOf(held: [number, number][] = [[0, COUNT - 1]]): Probabilities {
  return { values: Float32Array.from(VALUES), held };
}

/** What `ai.models` answers: TransNetV2, installed or not. */
const listing = (installed: boolean) => ({
  runtime: { available: true, device: 'cpu' as const, wanted: 'cpu' as const, loaded: null, cpu: null, gpu: { installed: false, version: null }, memory: { models: 0 } },
  runtimes: [],
  models: [{
    id: 'transnetv2', version: '1', title: 'TransNetV2', purpose: [], licence: 'MIT', source: '', memory: 0, files: [],
    state: installed ? 'installed' as const : 'missing' as const, loaded: false,
  }],
});

const ok = (result: unknown) => ({ ok: true as const, result });
const refused = (message: string, reason: string) => ({ ok: false as const, error: { code: -32602, message, data: { reason } } });

/** The runs of `held` within `first..=last`. */
const within = (held: readonly [number, number][], first: number, last: number) =>
  held.flatMap(([from, to]): [number, number][] => (Math.max(from, first) <= Math.min(to, last) ? [[Math.max(from, first), Math.min(to, last)]] : []));

/**
 * The shell of the window and the dialog: a bridge of the test's, whose scene series of the film holds `state.held` (changed by a
 * test as a job makes more of it), which answers `ai.models` with TransNetV2 installed or not, names each job `vj1`, adds five media
 * of the shots, and reads the file `state.chosen` where the shell can choose files; and a way to mount a window as the windows of the
 * studio mount it, in an AI context whose jobs the shell's `useVideoJobs` follows.
 */
function shellOf({ held = [[0, COUNT - 1]], installed = true, files = true, given = project() }: {
  held?: [number, number][]; installed?: boolean; files?: boolean; given?: Project;
} = {}) {
  const state = { held: [...held], chosen: null as { name: string; text: string } | null, addRefused: false };
  const listeners = new Set<(event: EngineEvent) => void>();
  const call = vi.fn(async (method: string, params?: Record<string, unknown>, _context?: unknown) => {
    switch (method) {
      case 'video.jobs': return ok({ jobs: [] });
      case 'video.series': return ok({ series: [{ media: 'm1', done: state.held }] });
      case 'scene.probabilities': {
        const from = typeof params?.from === 'number' ? params.from : 0;
        const to = typeof params?.to === 'number' ? params.to : COUNT;
        const shown = VALUES.slice(from, to).map((value, at) => (state.held.some(([a, b]) => from + at >= a && from + at <= b) ? value : 0));
        return ok({ media: 'm1', method: 'model', from, values: encode(shown), done: within(state.held, from, to - 1) });
      }
      case 'media.thumbnail': return ok({ width: 160, height: Number(params?.height), png: `png${String(params?.frame)}` });
      case 'ai.models': return ok(listing(installed));
      case 'video.job': return ok({ job: 'vj1' });
      case 'scene.add_to_pool':
        return state.addRefused ? refused('a cut lies outside media m1', 'out_of_range') : ok({ revision: 6, added: ['m5', 'm6', 'm7', 'm8', 'm9'] });
      default: return ok({});
    }
  });
  const chooseTextFile = vi.fn(async (_asked: { language: string; kind: string }) => ok(state.chosen));
  const saveTextFile = vi.fn(async (_asked: { language: string; kind: string; name: string; text: string }) => ok({ path: 'C:/cuts/Interview.json' }));
  const onEvent = (listener: (event: EngineEvent) => void) => {
    listeners.add(listener);
    return () => { listeners.delete(listener); };
  };
  const bridge = { call, onEvent, ...(files ? { chooseTextFile, saveTextFile } : {}) } as unknown as AiBridge;
  const onProblem = vi.fn();
  const openWindow = vi.fn();
  const openSettings = vi.fn();
  const mount = (content: (ctx: AiContext) => ReactNode) => {
    function Hosted() {
      const jobs = useVideoJobs({ bridge, session: 1, onFailure: onProblem });
      const ctx: AiContext = { bridge, session: 1, revision: 5, project: given, onProblem, openWindow, openSettings, jobs };
      return <>{content(ctx)}</>;
    }
    return render(<Hosted />);
  };
  const emit = (method: string, params: Record<string, unknown>) => act(() => {
    for (const listener of [...listeners]) listener({ kind: 'notification', session: 1, method, params });
  });
  const calls = (method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params);
  return { state, call, calls, chooseTextFile, saveTextFile, onProblem, openSettings, mount, emit };
}

const byTest = (test: string) => screen.getByTestId(test);
const button = (test: string) => screen.getByTestId(test) as HTMLButtonElement;
/** The frames of the cut list, as its rows show them. */
const listed = () => screen.queryAllByTestId('scene-cut').map(row => Number(row.dataset.frame));
/** The frame of the playhead, as the row chosen shows it. */
const chosenRow = () => screen.queryAllByTestId('scene-cut').find(row => row.getAttribute('aria-selected') === 'true')?.dataset.frame ?? null;
const key = (name: string) => fireEvent.keyDown(byTest('scene-detect-window'), { key: name });

describe('the words of scene cuts', () => {
  it('have the same labels and sentences in every language, labels without a full stop and sentences with one', () => {
    for (const labels of [scenesLabelsZh, scenesLabelsJa]) expect(Object.keys(labels)).toEqual(Object.keys(scenesLabelsEn));
    for (const hints of [scenesHintsZh, scenesHintsJa]) expect(Object.keys(hints)).toEqual(Object.keys(scenesHintsEn));
    for (const labels of [scenesLabelsEn, scenesLabelsZh, scenesLabelsJa]) expect(Object.values(labels).filter(text => /[.。]$/.test(text))).toEqual([]);
    expect(Object.values(scenesHintsEn).filter(text => !text.endsWith('.'))).toEqual([]);
    for (const hints of [scenesHintsZh, scenesHintsJa]) expect(Object.values(hints).filter(text => !text.endsWith('。'))).toEqual([]);
    expect(scenesLabelsEn['{n} cuts']).toBe('{n} cuts');
    expect([scenesLabelsZh['Scene Detect'], scenesLabelsJa['Scene Detect']]).toEqual(['场景检测', 'シーン検出']);
  });
});

describe('what the window works out', () => {
  it('counts the frames of media as the engine does, and none of a still or of sound alone', () => {
    expect(frameCount(film)).toBe(250);
    // 10.02 s at 25 frames a second end in the 251st frame.
    expect(frameCount({ ...film, facts: { ...film.facts, duration: { ticks: 10020, scale: 1000 } } })).toBe(251);
    expect(frameCount(poster)).toBe(0);
    expect(frameCount({ ...film, facts: { ...film.facts, video: null } })).toBe(0);
    expect(mediaToDetect(project(), 'm1', undefined)?.id).toBe('m1');
    expect(mediaToDetect(project(), 'gone', 't1')).toBeNull();
    expect(mediaToDetect(project(), undefined, 't1')?.id).toBe('m1');
    expect(mediaToDetect(project(), undefined, 't2')).toBeNull();
  });

  it('joins runs that touch and takes runs from runs', () => {
    expect(joinRuns([[10, 20], [0, 4], [5, 8], [30, 29]])).toEqual([[0, 8], [10, 20]]);
    expect(runsMinus([[0, 99]], [[10, 19], [50, 200]])).toEqual([[0, 9], [20, 49]]);
    expect(runsMinus([[0, 9]], [])).toEqual([[0, 9]]);
    expect(runsMinus([[0, 9]], [[0, 9]])).toEqual([]);
  });

  it('reads the probabilities that the engine sends, and none of a text that is no base64', () => {
    expect([...decodeValues(encode([0, 0.5, 1]))]).toEqual([0, 0.5, 1]);
    expect(decodeValues('not base64!').length).toBe(0);
  });

  it('lists the frames found at the threshold or above, those deleted left out and those added in, never frame 0 nor one past the end', () => {
    const found = foundOf();
    expect(cutList(found, COUNT, 0.5, new Map())).toEqual([50, 51, 199, 200]);
    expect(cutList(found, COUNT, 0, new Map())).toEqual([50, 51, 120, 199, 200]);
    expect(cutList(found, COUNT, 0.85, new Map())).toEqual([50]);
    const changed = withCut(withoutCut(new Map(), 51), 77);
    expect(cutList(found, COUNT, 0.5, changed)).toEqual([50, 77, 199, 200]);
    expect(cutList(found, COUNT, 0.5, new Map([[0, true], [COUNT, true]]))).toEqual([50, 51, 199, 200]);
    // Frames that were not read are no cuts, whatever they would be.
    expect(cutList(foundOf([[0, 99]]), COUNT, 0.5, new Map())).toEqual([50, 51]);
  });

  it('prunes each group of cuts within one frame of each other to the most likely, within In and Out only', () => {
    const found = foundOf();
    const cuts = cutList(found, COUNT, 0.5, new Map());
    expect(cutList(found, COUNT, 0.5, pruned(new Map(), cuts, found.values, 40, 60))).toEqual([50, 199, 200]);
    expect(cutList(found, COUNT, 0.5, pruned(new Map(), cuts, found.values, 0, COUNT - 1))).toEqual([50, 200]);
    // Of equal ones side by side, the first stays.
    const even: Probabilities = { values: Float32Array.from({ length: 10 }, (_, frame) => (frame === 3 || frame === 4 ? 0.7 : 0)), held: [[0, 9]] };
    expect(cutList(even, 10, 0.5, pruned(new Map(), [3, 4], even.values, 0, 9))).toEqual([3]);
  });

  it('makes the cut list loaded the list at its threshold, whatever is found besides', () => {
    const found = foundOf();
    expect(cutList(found, COUNT, 0.25, decisionsOfLoaded(found, COUNT, 0.25, [50, 120, 222]))).toEqual([50, 120, 222]);
  });

  it('steps to the next and the previous cut', () => {
    const cuts = [50, 51, 199, 200];
    expect([nextCut(cuts, 0), nextCut(cuts, 50), nextCut(cuts, 120), nextCut(cuts, 200)]).toEqual([50, 51, 199, null]);
    expect([previousCut(cuts, 0), previousCut(cuts, 51), previousCut(cuts, 120), previousCut(cuts, 249)]).toEqual([null, 50, 51, 200]);
  });

  it('shows the whole media at the first step of Zoom, 50 frames at the last, and keeps the playhead in what it shows', () => {
    expect([shownSpan(COUNT, 0), shownSpan(COUNT, 1000), shownSpan(30, 500)]).toEqual([250, 50, 30]);
    // Kept where it shows the playhead already; else the playhead in the middle, no later than the last 50 frames.
    expect([startFor(0, 50, COUNT, 20), startFor(0, 50, COUNT, 200), startFor(180, 50, COUNT, 200), startFor(180, 50, COUNT, 240)])
      .toEqual([0, 175, 180, 200]);
    expect([frameAtShare(0.482, 0, COUNT, COUNT), frameAtShare(2, 0, COUNT, COUNT), frameAtShare(0.5, 100, 50, COUNT)]).toEqual([120, 249, 125]);
    expect([roundThreshold(0.4567), roundThreshold(-1), roundThreshold(3)]).toEqual([0.46, 0, 1]);
  });

  it('draws each cut as high as its probability where it lies, and the rest by the highest of each column', () => {
    const found = foundOf();
    const cuts = cutList(found, COUNT, 0.5, new Map());
    expect(cutsPath(cuts, 0, COUNT, frame => found.values[frame])).toBe('M202 100V10M206 100V40M798 100V30M802 100V20');
    expect(columnsPath(columnsOf(found, 0, COUNT, new Set(cuts)))).toBe('M482 100V70');
    // Zoomed in on 50 frames from 175, the cuts at 199 and 200 lie at the middles of their columns.
    expect(cutsPath(cuts, 175, 50, () => 1)).toBe('M490 100V0M510 100V0');
  });

  it('writes the cut list as the JSON of the window and reads it back, of the media and rate it was made of only', () => {
    const text = cutFileText(film, 0.5, [50, 199]);
    expect(JSON.parse(text)).toEqual({ version: 1, kind: 'scene_cuts', media: DIGEST, rate: { num: 25, den: 1 }, threshold: 0.5, cuts: [50, 199] });
    expect(cutFileName(film)).toBe('Interview.json');
    expect(readCutFile(text, film, COUNT)).toEqual({ ok: true, threshold: 0.5, cuts: [50, 199] });
    const file = (fields: Record<string, unknown>) => JSON.stringify({ version: 1, kind: 'scene_cuts', media: DIGEST, rate: { num: 25, den: 1 }, threshold: 0.5, cuts: [], ...fields });
    expect(readCutFile(file({ cuts: [300, 0, 60, 60, 20] }), film, COUNT)).toEqual({ ok: true, threshold: 0.5, cuts: [20, 60] });
    expect(readCutFile(file({ media: 'e'.repeat(64) }), film, COUNT)).toEqual({ ok: false, why: 'other_media' });
    expect(readCutFile(file({ rate: { num: 30000, den: 1001 } }), film, COUNT)).toEqual({ ok: false, why: 'other_rate' });
    for (const wrong of ['{', '[]', file({ version: 2 }), file({ kind: 'cuts' }), file({ threshold: 2 }), file({ cuts: [1.5] }), file({ rate: null })]) {
      expect(readCutFile(wrong, film, COUNT), wrong).toEqual({ ok: false, why: 'not_cuts' });
    }
  });

  it('offers the tracks of picture of a timeline, those not locked on at first, and asks the job of their clips', () => {
    const tracks = pictureTracks(project(), main);
    expect(tracks).toEqual([
      { id: 'V1', name: 'V1', locked: false, clips: 2 }, { id: 'V2', name: 'V2', locked: true, clips: 1 }, { id: 'V3', name: 'V3', locked: false, clips: 0 },
    ]);
    expect(tracksOnAtFirst(tracks)).toEqual(['V1', 'V3']);
    expect([clipsToCut(tracks, new Set(['V1', 'V2'])), clipsToCut(tracks, new Set(['V2', 'V3']))]).toEqual([2, 0]);
    expect(detectCutsJob('t1', { tracks: ['V1'], threshold: 0.4, method: 'classic', range: { from: 10, to: 200 } })).toEqual({
      kind: 'detect_cuts', timeline: 't1', tracks: ['V1'], threshold: 0.4, method: 'classic', from: 10, to: 200,
    });
    expect(detectCutsJob('t1', { tracks: ['V1', 'V3'], threshold: 0.5, method: 'model', range: null })).toEqual({
      kind: 'detect_cuts', timeline: 't1', tracks: ['V1', 'V3'], threshold: 0.5, method: 'model',
    });
    expect([typedThreshold('0,25'), typedThreshold(''), typedThreshold('1.5'), typedThreshold('a')]).toEqual([0.25, null, null, null]);
  });
});

describe('the actions of scene cuts', () => {
  /** A context of the actions of the menus, as the shell gives one. */
  const actionsOf = () => {
    const handle: VideoJobsHandle = { jobs: [], ask: vi.fn(async (_job: VideoJobAsk) => 'vj1'), cancel: vi.fn(), dismiss: vi.fn(), of: () => [], onFinished: () => () => {} };
    const ctx: AiContext = {
      bridge: { call: vi.fn(), onEvent: () => () => {} } as unknown as AiBridge, session: 1, revision: 5, project: project(), onProblem: vi.fn(),
      openWindow: vi.fn(), openSettings: vi.fn(), jobs: handle,
    };
    return ctx;
  };

  it('open the Scene Detect window on media with a moving picture, and say why where it has none or is not there', () => {
    const ctx = actionsOf();
    openSceneDetector(ctx, 'm1');
    expect(ctx.openWindow).toHaveBeenCalledWith('scene_detect', { media: 'm1' });
    openSceneDetector(ctx, 'm2');
    openSceneDetector(ctx, 'gone');
    expect(vi.mocked(ctx.openWindow).mock.calls).toHaveLength(1);
    expect(vi.mocked(ctx.onProblem).mock.calls).toEqual([['Media with moving pictures is needed to find scene cuts.'], ['This media is not in the project.']]);
  });

  it('open Detect Scene Cuts on a timeline with clips of moving pictures, on the In to Out of the page where it gives one', () => {
    const ctx = actionsOf();
    detectSceneCuts(ctx, 't1');
    detectSceneCuts(ctx, 't1', { in: 10, out: 200 });
    detectSceneCuts(ctx, 't1', { in: 10, out: null });
    expect(vi.mocked(ctx.openWindow).mock.calls).toEqual([
      ['detect_cuts', { timeline: 't1' }], ['detect_cuts', { timeline: 't1', from: 10, to: 200 }], ['detect_cuts', { timeline: 't1' }],
    ]);
    detectSceneCuts(ctx, 't2');
    detectSceneCuts(ctx, 't9');
    expect(vi.mocked(ctx.onProblem).mock.calls).toEqual([['This timeline has no clips with moving pictures to cut.'], ['This timeline is not in the project.']]);
  });
});

describe('the Scene Detect window', () => {
  it('reads what the series of the job of Auto Scene Detect holds, and lists the cuts at the threshold with their frames and timecodes', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    expect(shell.calls('video.series')).toEqual([{ job: { kind: 'scene_cuts', media: 'm1' } }]);
    expect(shell.calls('scene.probabilities')).toEqual([{ media: 'm1', from: 0, to: 250 }]);
    expect(byTest('scene-detect-window').dataset.media).toBe('m1');
    expect(listed()).toEqual([50, 51, 199, 200]);
    const first = screen.getAllByTestId('scene-cut')[0];
    expect([...first.children].map(cell => cell.textContent)).toEqual(['1', '50', '01:00:02:00']);
    expect(byTest('scene-cut-count').textContent).toBe('4 cuts');
    expect(byTest('scene-detect-method').textContent).toBe('Found by TransNetV2');
    expect(byTest('scene-detect-analysed').textContent).toBe('Analysed 100%');
    expect(byTest('scene-graph-cuts').getAttribute('d')).toBe('M202 100V10M206 100V40M798 100V30M802 100V20');
    expect(byTest('scene-graph-below').getAttribute('d')).toBe('M482 100V70');
    expect(screen.queryByTestId('scene-detect-model')).toBeNull();
  });

  it('shows the frame before the playhead, its own and the one after it in its three viewers', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    fireEvent.click(screen.getAllByTestId('scene-cut')[0]);
    await settle();
    expect(chosenRow()).toBe('50');
    const asked = shell.calls('media.thumbnail');
    expect(asked).toContainEqual({ media: 'm1', frame: 49, height: 90 });
    expect(asked).toContainEqual({ media: 'm1', frame: 50, height: 180 });
    expect(asked).toContainEqual({ media: 'm1', frame: 51, height: 90 });
    expect(['before', 'at', 'after'].map(slot => byTest(`scene-picture-${slot}`).getAttribute('src'))).toEqual([
      'data:image/png;base64,png49', 'data:image/png;base64,png50', 'data:image/png;base64,png51',
    ]);
    // At the first frame there is none before it.
    key('Home');
    await settle();
    expect(screen.queryByTestId('scene-picture-before')).toBeNull();
    expect(byTest('scene-viewer-at').dataset.frame).toBe('0');
  });

  it('goes along the cut list by N, P and the arrows, and to the first and last frames by Home and End', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    key('n');
    expect(chosenRow()).toBe('50');
    key('ArrowDown');
    key('N');
    expect(chosenRow()).toBe('199');
    key('p');
    key('ArrowUp');
    expect(chosenRow()).toBe('50');
    key('End');
    expect(byTest('scene-viewer-at').dataset.frame).toBe('249');
    key('ArrowLeft');
    key('ArrowLeft');
    expect(byTest('scene-viewer-at').dataset.frame).toBe('247');
  });

  it('takes more cuts in as the threshold is lowered by its keys or dragged, and fewer as it is raised', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    const slider = byTest('scene-threshold');
    fireEvent.keyDown(slider, { key: 'Home' });
    expect([slider.getAttribute('aria-valuenow'), listed()]).toEqual(['0', [50, 51, 120, 199, 200]]);
    fireEvent.keyDown(slider, { key: 'PageUp' });
    fireEvent.keyDown(slider, { key: 'PageUp' });
    fireEvent.keyDown(slider, { key: 'ArrowUp' });
    expect([slider.getAttribute('aria-valuenow'), listed()]).toEqual(['0.21', [50, 51, 120, 199, 200]]);
    fireEvent.keyDown(slider, { key: 'End' });
    expect(listed()).toEqual([]);
    // Dragged: the graph is 1000 pixels wide and 100 high, and the line is let go a quarter of the way up.
    const graph = byTest('scene-graph');
    vi.spyOn(graph, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, right: 1000, bottom: 100, width: 1000, height: 100, x: 0, y: 0, toJSON() {} } as DOMRect);
    fireEvent.pointerDown(slider, { clientX: 10, clientY: 10 });
    fireEvent.pointerMove(slider, { clientX: 10, clientY: 75 });
    fireEvent.pointerUp(slider);
    expect([slider.getAttribute('aria-valuenow'), byTest('scene-threshold-value').textContent]).toEqual(['0.25', 'Threshold 0.25']);
    expect(listed()).toEqual([50, 51, 120, 199, 200]);
    // A press on the graph puts the playhead at the frame under it.
    fireEvent.pointerDown(graph, { clientX: 482, clientY: 50 });
    fireEvent.pointerUp(graph);
    expect(chosenRow()).toBe('120');
  });

  it('adds a cut at the playhead and deletes the one there, by the buttons and by Delete', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    fireEvent.click(screen.getAllByTestId('scene-cut')[2]);
    fireEvent.click(button('scene-back'));
    fireEvent.click(button('scene-back'));
    expect([button('scene-add').disabled, button('scene-delete').disabled]).toEqual([false, true]);
    fireEvent.click(button('scene-add'));
    expect(listed()).toEqual([50, 51, 197, 199, 200]);
    expect([button('scene-add').disabled, button('scene-delete').disabled]).toEqual([true, false]);
    fireEvent.click(button('scene-delete'));
    key('n');
    key('Delete');
    expect(listed()).toEqual([50, 51, 200]);
    // Frame 0 begins no cut.
    key('Home');
    expect(button('scene-add').disabled).toBe(true);
  });

  it('tells a reader the key of Delete as the system has it: Backspace on macOS, which deletes the cut as Delete does, and Delete elsewhere', async () => {
    for (const [platform, named] of [['darwin', 'Backspace'], ['win32', 'Delete'], ['linux', 'Delete']]) {
      cleanup();
      vi.stubGlobal('columbina', { platform });
      const shell = shellOf();
      shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
      await settle();
      expect(button('scene-delete').getAttribute('aria-keyshortcuts'), platform).toBe(named);
      fireEvent.click(screen.getAllByTestId('scene-cut')[1]);
      key(named);
      expect(listed(), platform).toEqual([50, 199, 200]);
    }
  });

  it('prunes the cuts between In and Out to the most likely of each group, and all of them without marks', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    fireEvent.click(screen.getAllByTestId('scene-cut')[0]);
    key('ArrowLeft');
    fireEvent.click(button('scene-in'));
    fireEvent.click(screen.getAllByTestId('scene-cut')[1]);
    key('ArrowRight');
    fireEvent.click(button('scene-out'));
    expect(byTest('scene-graph-marked')).toBeTruthy();
    fireEvent.click(button('scene-prune'));
    expect(listed()).toEqual([50, 199, 200]);
    fireEvent.click(button('scene-options'));
    fireEvent.click(button('scene-option-reset-marks'));
    expect(screen.queryByTestId('scene-graph-marked')).toBeNull();
    fireEvent.click(button('scene-options'));
    fireEvent.click(button('scene-option-prune'));
    expect(listed()).toEqual([50, 200]);
  });

  it('zooms in on the playhead and back out by Reset Zoom, and hides and shows the cut list', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    fireEvent.click(screen.getAllByTestId('scene-cut')[3]);
    fireEvent.change(byTest('scene-zoom'), { target: { value: '1000' } });
    expect([byTest('scene-graph').dataset.start, byTest('scene-graph').dataset.span]).toEqual(['175', '50']);
    fireEvent.click(button('scene-options'));
    fireEvent.click(button('scene-option-reset-zoom'));
    expect([byTest('scene-graph').dataset.start, byTest('scene-graph').dataset.span]).toEqual(['0', '250']);
    fireEvent.click(button('scene-show-list'));
    expect(screen.queryByTestId('scene-cut-list')).toBeNull();
    fireEvent.click(button('scene-show-list'));
    expect(listed()).toEqual([50, 51, 199, 200]);
  });

  it('plays forward and backward a frame every 40 ms at 25 frames a second, until it is stopped', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    vi.useFakeTimers();
    fireEvent.click(button('scene-play'));
    act(() => { vi.advanceTimersByTime(400); });
    expect(byTest('scene-viewer-at').dataset.frame).toBe('10');
    fireEvent.click(button('scene-stop'));
    act(() => { vi.advanceTimersByTime(400); });
    expect(byTest('scene-viewer-at').dataset.frame).toBe('10');
    fireEvent.click(button('scene-reverse'));
    act(() => { vi.advanceTimersByTime(200); });
    expect(byTest('scene-viewer-at').dataset.frame).toBe('5');
    fireEvent.click(button('scene-stop'));
  });

  it('runs Auto Scene Detect as the job scene_cuts, reads each run as it is told, and goes to the cuts found as they come', async () => {
    const shell = shellOf({ held: [] });
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    expect(shell.calls('scene.probabilities')).toEqual([]);
    expect(byTest('scene-detect-not-analysed').textContent).toBe('This media has not been analysed yet. Press Auto Scene Detect to find its cuts.');
    fireEvent.click(button('scene-auto-detect'));
    await settle();
    expect(shell.calls('video.job')).toEqual([{ job: { kind: 'scene_cuts', media: 'm1' } }]);
    expect(byTest('scene-detect-job-stage').textContent).toBe('Queued');
    shell.state.held = [[0, 99]];
    shell.emit('video.job.progress', { job: 'vj1', kind: 'scene_cuts', subject: { media: 'm1' }, stage: 'running_model', share: 0.4, done: [[0, 99]] });
    await settle();
    expect(shell.calls('scene.probabilities')).toEqual([{ media: 'm1', from: 0, to: 100 }]);
    expect([byTest('scene-detect-job-stage').textContent, byTest('scene-detect-job-percent').textContent]).toEqual(['Running the model', '40%']);
    expect(listed()).toEqual([50, 51]);
    expect(chosenRow()).toBe('51');
    shell.state.held = [[0, 249]];
    shell.emit('video.job.progress', { job: 'vj1', kind: 'scene_cuts', subject: { media: 'm1' }, stage: 'running_model', share: 1, done: [[0, 249]] });
    await settle();
    expect(shell.calls('scene.probabilities').at(-1)).toEqual({ media: 'm1', from: 100, to: 250 });
    expect([listed(), chosenRow()]).toEqual([[50, 51, 199, 200], '200']);
    shell.emit('video.job.finished', { job: 'vj1', kind: 'scene_cuts', subject: { media: 'm1' }, outcome: 'done', result: { done: [[0, 249]], method: 'model' } });
    await settle();
    expect(shell.calls('scene.probabilities')).toHaveLength(2);
    expect(button('scene-auto-detect').disabled).toBe(false);
  });

  it('stays at the playhead as cuts are found where Auto Cue is off, and cancels the job it runs', async () => {
    const shell = shellOf({ held: [] });
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    fireEvent.click(button('scene-options'));
    expect(button('scene-option-auto-cue').getAttribute('aria-checked')).toBe('true');
    fireEvent.click(button('scene-option-auto-cue'));
    fireEvent.click(button('scene-auto-detect'));
    await settle();
    shell.state.held = [[0, 249]];
    shell.emit('video.job.progress', { job: 'vj1', kind: 'scene_cuts', subject: { media: 'm1' }, stage: 'running_model', share: 1, done: [[0, 249]] });
    await settle();
    expect([listed(), chosenRow(), byTest('scene-viewer-at').dataset.frame]).toEqual([[50, 51, 199, 200], null, '0']);
    fireEvent.click(button('scene-detect-job-cancel'));
    await settle();
    expect(shell.calls('video.job.cancel')).toEqual([{ job: 'vj1' }]);
  });

  it('adds a media of each shot to the media pool, and says how many', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    fireEvent.click(button('scene-add-to-pool'));
    await settle();
    expect(shell.call).toHaveBeenCalledWith('scene.add_to_pool', { media: 'm1', cuts: [50, 51, 199, 200] }, { expectedSession: 1 });
    expect(byTest('scene-detect-notice').textContent).toBe('5 clips were added to the media pool.');
    shell.state.addRefused = true;
    fireEvent.click(button('scene-add-to-pool'));
    await settle();
    expect(byTest('scene-detect-notice').textContent).toBe('a cut lies outside media m1');
  });

  it('saves the cut list as the JSON of the window and loads one back, a list of other media refused', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    fireEvent.click(button('scene-options'));
    fireEvent.click(button('scene-option-save'));
    await settle();
    const saved = shell.saveTextFile.mock.calls[0][0];
    expect([saved.language, saved.kind, saved.name]).toEqual(['en', 'scene_cuts', 'Interview.json']);
    expect(JSON.parse(saved.text)).toEqual({ version: 1, kind: 'scene_cuts', media: DIGEST, rate: { num: 25, den: 1 }, threshold: 0.5, cuts: [50, 51, 199, 200] });
    expect(byTest('scene-detect-notice').textContent).toBe('The cut list was saved.');

    shell.state.chosen = { name: 'cuts.json', text: JSON.stringify({ version: 1, kind: 'scene_cuts', media: DIGEST, rate: { num: 25, den: 1 }, threshold: 0.25, cuts: [50, 120, 200] }) };
    fireEvent.click(button('scene-options'));
    fireEvent.click(button('scene-option-load'));
    await settle();
    expect(shell.chooseTextFile).toHaveBeenCalledWith({ language: 'en', kind: 'scene_cuts' });
    expect([listed(), chosenRow(), byTest('scene-threshold-value').textContent]).toEqual([[50, 120, 200], '50', 'Threshold 0.25']);
    expect(byTest('scene-detect-notice').textContent).toBe('The cut list was loaded.');

    shell.state.chosen = { name: 'other.json', text: JSON.stringify({ version: 1, kind: 'scene_cuts', media: 'e'.repeat(64), rate: { num: 25, den: 1 }, threshold: 0.5, cuts: [10] }) };
    fireEvent.click(button('scene-options'));
    fireEvent.click(button('scene-option-load'));
    await settle();
    expect(byTest('scene-detect-notice').textContent).toBe('This cut list is of another media.');
    expect(listed()).toEqual([50, 120, 200]);
  });

  it('offers no Save or Load where the shell cannot choose files', async () => {
    const shell = shellOf({ files: false });
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    fireEvent.click(button('scene-options'));
    expect([button('scene-option-save').disabled, button('scene-option-load').disabled]).toEqual([true, true]);
  });

  it('says that the classic method finds the cuts where TransNetV2 is not installed, with Download', async () => {
    const shell = shellOf({ installed: false });
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m1" />);
    await settle();
    expect(byTest('scene-detect-model').textContent).toContain('TransNetV2 is not installed, so the cuts are found by the classic method, which needs no model.');
    fireEvent.click(button('scene-detect-model-download'));
    expect(shell.openSettings).toHaveBeenCalledWith('ai');
  });

  it('says that media without a moving picture has no scene cuts to find', async () => {
    const shell = shellOf();
    shell.mount(ctx => <SceneDetectWindow ctx={ctx} onClose={() => {}} media="m2" />);
    await settle();
    expect(byTest('scene-detect-none').textContent).toBe('Media with moving pictures is needed to find scene cuts.');
    expect(byTest('scene-detect-window').dataset.media).toBe('m2');
    expect(shell.calls('video.series')).toEqual([]);
  });
});

describe('the dialog of Detect Scene Cuts', () => {
  it('asks detect_cuts of the tracks chosen, not locked, with the threshold, the method and the In to Out given', async () => {
    const shell = shellOf();
    shell.mount(ctx => <DetectCutsDialog ctx={ctx} onClose={() => {}} timeline="t1" from={10} to={200} />);
    await settle();
    const tracks = screen.getAllByTestId('detect-cuts-track') as HTMLInputElement[];
    expect(tracks.map(each => [each.dataset.track, each.checked, each.disabled])).toEqual([['V1', true, false], ['V2', false, true], ['V3', true, false]]);
    expect(byTest('detect-cuts-locked').textContent).toBe('Locked');
    fireEvent.change(byTest('detect-cuts-threshold'), { target: { value: '0.4' } });
    fireEvent.change(byTest('detect-cuts-method'), { target: { value: 'classic' } });
    fireEvent.click(tracks[2]);
    fireEvent.click(button('detect-cuts-detect'));
    await settle();
    expect(shell.calls('video.job')).toEqual([{ job: { kind: 'detect_cuts', timeline: 't1', tracks: ['V1'], threshold: 0.4, method: 'classic', from: 10, to: 200 } }]);
    expect(byTest('detect-cuts-job-stage').textContent).toBe('Queued');
    shell.emit('video.job.progress', { job: 'vj1', kind: 'detect_cuts', subject: { timeline: 't1' }, stage: 'reading_frames', share: 0.5 });
    expect([byTest('detect-cuts-job-stage').textContent, byTest('detect-cuts-job-percent').textContent]).toEqual(['Reading frames', '50%']);
    shell.emit('video.job.finished', { job: 'vj1', kind: 'detect_cuts', subject: { timeline: 't1' }, outcome: 'done', revision: 6, result: { cuts: [20, 60, 140], unread: ['m3'] } });
    await settle();
    expect(byTest('detect-cuts-made').textContent)
      .toBe('3 cuts were made. The files of some media could not be read, so their clips were left as they are.');
  });

  it('cuts the whole timeline where the page gives no In and Out, and asks nothing without a track to cut', async () => {
    const shell = shellOf();
    shell.mount(ctx => <DetectCutsDialog ctx={ctx} onClose={() => {}} timeline="t1" />);
    await settle();
    expect((byTest('detect-cuts-in-out') as HTMLInputElement).disabled).toBe(true);
    expect(byTest('detect-cuts-whole').textContent).toBe('The timeline has no In and Out points, so the whole timeline is used.');
    const tracks = screen.getAllByTestId('detect-cuts-track') as HTMLInputElement[];
    fireEvent.click(tracks[0]);
    expect([button('detect-cuts-detect').disabled, byTest('detect-cuts-no-track').textContent]).toEqual([true, 'Choose at least one track of picture.']);
    fireEvent.click(tracks[0]);
    fireEvent.change(byTest('detect-cuts-threshold'), { target: { value: '2' } });
    expect(button('detect-cuts-detect').disabled).toBe(true);
    fireEvent.change(byTest('detect-cuts-threshold'), { target: { value: '0.5' } });
    fireEvent.click(button('detect-cuts-detect'));
    await settle();
    expect(shell.calls('video.job')).toEqual([{ job: { kind: 'detect_cuts', timeline: 't1', tracks: ['V1', 'V3'], threshold: 0.5, method: 'model' } }]);
    shell.emit('video.job.finished', { job: 'vj1', kind: 'detect_cuts', subject: { timeline: 't1' }, outcome: 'done', revision: 6, result: { cuts: [] } });
    await settle();
    expect(byTest('detect-cuts-made').textContent).toBe('No cuts were made.');
  });

  it('says that a timeline of stills has nothing to cut, and how a job that failed ended', async () => {
    const shell = shellOf({ installed: false });
    shell.mount(ctx => <DetectCutsDialog ctx={ctx} onClose={() => {}} timeline="t2" />);
    await settle();
    expect(byTest('detect-cuts-nothing').textContent).toBe('This timeline has no clips with moving pictures to cut.');
    expect(button('detect-cuts-detect').disabled).toBe(true);
    expect(byTest('detect-cuts-model')).toBeTruthy();
    fireEvent.change(byTest('detect-cuts-method'), { target: { value: 'classic' } });
    expect(screen.queryByTestId('detect-cuts-model')).toBeNull();
    const other = shellOf();
    cleanup();
    other.mount(ctx => <DetectCutsDialog ctx={ctx} onClose={() => {}} timeline="t1" />);
    await settle();
    fireEvent.click(button('detect-cuts-detect'));
    await settle();
    other.emit('video.job.finished', { job: 'vj1', kind: 'detect_cuts', subject: { timeline: 't1' }, outcome: 'failed', reason: 'stale', message: 'the timeline changed' });
    await settle();
    expect(byTest('detect-cuts-job-ended-text').textContent).toBe('Failed · The project changed while this ran, so nothing was applied.');
  });
});
