// @vitest-environment jsdom
/**
 * The panels of Object Removal and Face Refinement of the Effects palette of the Color page (video spec §3.9, §16.1, §16.2, §17.6):
 * where a point of the viewer lies on the upright picture of a clip and the other way (`effectPage`), the source frames that a clip
 * shows, the faces found and chosen, the points of a face moved by hand and what is drawn over the picture (`faceTools`), and the two
 * panels with the props that the Effects palette gives them (`EffectPanelProps` of `./parts`), on a bridge of the test's: each setting
 * sent by `set_node` at its path under `effect`, Scene Analysis and the tracking buttons asking their jobs, Detect Faces in Frame, a
 * face chosen and a point moved on the viewer through the tool that the panel gives the page, the frames that a series holds and the
 * models that are missing.
 *
 * Bounds that are guesses: none. Every number checked is worked out from the fixture (a picture of 1920 × 1080 on a timeline of the
 * same size, both at 25 frames a second, a clip from frame 0 of its media), and those of floating point are compared to 9 decimals.
 * The series are asked `SERIES_DELAY_MS` after a panel is drawn (`useSeriesRuns` of `./parts`): the tests that read them wait so long.
 */
import { act, cleanup, fireEvent, render, renderHook } from '@testing-library/react';
import { useEffect } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { colorAiHintsEn, colorAiHintsJa, colorAiHintsZh, colorAiLabelsEn, colorAiLabelsJa, colorAiLabelsZh } from '../src/messages/colorAi';
import { videoAiHintsEn } from '../src/messages/videoAi';
import { AiContextOf, type AiContext } from '../src/studio/ai/context';
import { subjectMatches, type VideoJob, type VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import {
  EffectPageContext, canvasOf, fittedSize, framesIn, missingOf, placeOfPage, placedAt, sharesOf, sourceFrameOf, sourceRangeOf, timelineFrameOf,
  uprightSize, useEffectPageOf, viewerTaker, whereOf, type EffectPage, type EffectPageGiven, type EffectWhere,
} from '../src/studio/color/ai/effects/effectPage';
import { FACE_GROUPS, FACE_TRACK_BUTTONS, FaceRefinementPanel, pickEdits, rangeEdits } from '../src/studio/color/ai/effects/FaceRefinementPanel';
import {
  FACE_POINTS, LANDMARKS, MOST_CORRECTIONS, boxesOverlay, chosenAmong, faceAt, faceSeenOf, heldShare, keysAt, keysOverlay, nextKeyFrame, pickOf,
  withKey, withoutKeysAt, type Detected,
} from '../src/studio/color/ai/effects/faceTools';
import { ObjectRemovalPanel, fillSettings, plateEdits, regenerated, unfilledOf } from '../src/studio/color/ai/effects/ObjectRemovalPanel';
import { SERIES_DELAY_MS } from '../src/studio/color/ai/effects/parts';
import {
  effectOf, newFaceRefinement, newObjectRemoval, newSkinIsolation, placeOf, type EffectPlace,
} from '../src/studio/color/ai/effects/settings';
import { fullCorrector } from '../src/studio/color/corrector';
import type { ViewerPicker } from '../src/studio/color/pickers';
import { useNodeEdit, type EditedNode } from '../src/studio/color/useNodeEdit';
import { mergePatch, type Clip, type Corrector, type Media, type Project, type ViewOverlay, type ViewPointer } from '../src/studio/engine';
import type { FaceKey } from '../src/studio/videoAiModel';
import type { ItemRuns, VideoJobAsk, VideoJobFinished } from '../src/studio/videoAiEngine';
import { likeABrowser } from './mounted';
import { clip, media, timeline } from './timeline-fixture';

beforeEach(() => {
  likeABrowser();
  vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });
/** Wait until the panels have asked what the series hold, and the answers have come. */
const seriesAsked = () => act(async () => {
  await new Promise(resolve => setTimeout(resolve, SERIES_DELAY_MS + 30));
  for (let i = 0; i < 20; i++) await Promise.resolve();
});
const byTest = (id: string) => document.querySelector<HTMLElement>(`[data-test="${id}"]`);
const nameOf = (path: string) => document.querySelector<HTMLElement>(`[data-field="${path}"] .color-number-name`)!;
const boxOf = (path: string) => document.querySelector<HTMLInputElement>(`[data-field="${path}"] input`)!;
const switchOf = (test: string) => document.querySelector<HTMLInputElement>(`[data-test="${test}"] input`)!;
const choiceOf = (test: string, value: string) => document.querySelector<HTMLElement>(`[data-test="${test}"] [data-value="${value}"]`)!;
const drag = (element: Element, dx: number) => {
  fireEvent.pointerDown(element, { pointerId: 1, button: 0, clientX: 0, clientY: 0 });
  fireEvent.pointerMove(element, { pointerId: 1, button: 0, clientX: dx, clientY: 0 });
  fireEvent.pointerUp(element, { pointerId: 1, button: 0, clientX: dx, clientY: 0 });
};
const near = (got: readonly number[], wanted: readonly number[]) => {
  expect(got).toHaveLength(wanted.length);
  got.forEach((each, at) => expect(each).toBeCloseTo(wanted[at], 9));
};

// --- The fixture: a clip c1 of media m1 on a timeline t1, its grade's node n1 a corrector with an effect.

const TARGET = { level: 'clip', timeline: 't1', clip: 'c1' } as const;
const NODE = { grade: TARGET, node: 'n1' };
const removalParams = (settings: Record<string, unknown> = {}) => ({ effect: { kind: 'object_removal', ...newObjectRemoval(), ...settings } });
const faceParams = (settings: Record<string, unknown> = {}) => ({ effect: { kind: 'face_refinement', ...newFaceRefinement(), ...settings } });
const pickedFace = { face: { frame: 10, point: [0.5, 0.5] } };

type Sent = { revision: number; ops: { op: string; grade?: unknown; id?: string; params: Record<string, unknown> }[]; gesture?: { id: string; end?: boolean } };
type Answers = Record<string, (params: Record<string, unknown>) => unknown>;

/** A bridge of the test's: each method answered by `answers`, else as an engine of nothing answers it; a transaction at its revision. */
function bridgeOf(answers: Answers = {}) {
  const call = vi.fn(async (method: string, params?: Record<string, unknown>, _context?: unknown): Promise<any> => {
    const given = params ?? {};
    const answer = answers[method];
    if (answer !== undefined) {
      const result = answer(given);
      return result instanceof Error ? { ok: false, error: { code: -32601, message: result.message, data: { reason: 'not_yet' } } } : { ok: true, result };
    }
    if (method === 'transaction.apply') return { ok: true, result: { revision: given.revision, done: [], next_id: 20, names: {}, clamped: [] } };
    if (method === 'video.series') return { ok: true, result: { series: [] } };
    if (method === 'ai.models') return { ok: true, result: { runtimes: [], models: [] } };
    if (method === 'view.overlay') return { ok: true, result: { monitor: 'timeline', lines: 0, dots: 0 } };
    return { ok: true, result: {} };
  });
  const bridge = { call, onEvent: () => () => {} } as unknown as AiContext['bridge'];
  return { bridge, call };
}

/** The jobs of the studio as a test has them: what is asked is kept, nothing runs, and an ending is told when the test says so. */
function jobsOf(jobs: VideoJob[] = []) {
  const asked: VideoJobAsk[] = [];
  const listeners = new Set<(told: VideoJobFinished) => void>();
  const handle: VideoJobsHandle = {
    jobs,
    ask: vi.fn(async (job: VideoJobAsk) => { asked.push(job); return `vj${asked.length}`; }),
    cancel: vi.fn(), dismiss: vi.fn(),
    of: query => jobs.filter(each => subjectMatches(each.subject, query)),
    onFinished: (listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  };
  return { handle, asked, finish: (told: VideoJobFinished) => { for (const listener of [...listeners]) listener(told); } };
}

/** A job of the node that runs, as the studio shows it. */
const running = (kind: string, done?: ItemRuns): VideoJob => ({
  job: 'vj9', kind, subject: { timeline: 't1', clip: 'c1', node: 'n1' }, lane: 'cpu', state: 'running', stage: 'tracking', share: 0.5, own: false,
  outcome: null, cancelling: false, ...(done === undefined ? {} : { done }),
});

/** A pointer of the viewer on the picture of the timeline at a frame, a left press, move or release. */
const pointerAt = (kind: ViewPointer['kind'], x: number, y: number, frame = 10, timelineId = 't1'): ViewPointer => ({
  monitor: 'timeline', kind, button: kind === 'move' ? null : 'left', buttons: kind === 'up' ? [] : ['left'], x, y, inside: true, window: { x, y },
  shift: false, ctrl: false, alt: false,
  snapshot: { revision: 10, timeline: timelineId, frame, canvas: [1920, 1080], ready: true, editable: true, comparison: 'off' },
  presentation: { serial: 1, tag: null, map: { surface: [1920, 1080], picture: [1920, 1080], dest: [0, 0, 1920, 1080] } },
});

function editedOf(call: EditedNode['bridge']['call'], params: unknown, frame: number): EditedNode {
  return {
    bridge: { call }, session: 1, revision: 10, target: TARGET, clip: 'c1', clock: 'clock', timelineFrame: frame, playing: false,
    node: { id: 'n1', kind: 'corrector', label: '', enabled: true, params: fullCorrector(params) }, frame, onFailure: vi.fn(),
  };
}

const NO_PAGE: EffectPageGiven = { edited: null, timeline: null, clip: null, media: null, frame: 0, onSeek: () => {} };

/**
 * The Color page and the Effects palette as they give a panel its props (`EffectsPalette` of V3-10): the page's view made by
 * `useEffectPageOf` (or none), the node's effect, and where it is or none. The panel is drawn anew under another `drawn`, as the
 * palettes draw it anew whenever the playhead moves; the tool that has taken the viewer's pointer is told to `onTool`.
 */
function Harness({ edited, ctx, given, place, bridge, disabled, drawn, onTool }: {
  edited: EditedNode; ctx: AiContext | null; given: EffectPageGiven | null; place: EffectPlace | null; bridge: AiContext['bridge']; disabled: boolean;
  drawn: number; onTool: (tool: ViewerPicker | null) => void;
}) {
  const made = useEffectPageOf(given ?? NO_PAGE);
  const tool = given === null ? null : made.tool;
  useEffect(() => {
    onTool(tool);
    return () => onTool(null);
  }, [tool, onTool]);
  const edit = useNodeEdit(edited);
  const effect = effectOf(edit.corrector);
  const props = { edit, place, bridge, session: 1, ctx, disabled };
  return <AiContextOf.Provider value={ctx}>
    <EffectPageContext.Provider value={given === null ? null : made.page}>
      {effect?.kind === 'object_removal' && <ObjectRemovalPanel key={drawn} {...props} effect={effect} />}
      {effect?.kind === 'face_refinement' && <FaceRefinementPanel key={drawn} {...props} effect={effect} />}
    </EffectPageContext.Provider>
  </AiContextOf.Provider>;
}

/**
 * A panel mounted on the node n1 of the clip c1, the playhead at `frame`, with the AI context and the jobs of the test's; the place
 * that the palette gives (`placeOf`, or none), and the Color page's context (or none).
 */
function mount({ params = {}, frame = 10, jobs = [], answers = {}, page = true, place = true, disabled = false }: {
  params?: unknown; frame?: number; jobs?: VideoJob[]; answers?: Answers; page?: boolean; place?: boolean; disabled?: boolean;
} = {}) {
  const fake = bridgeOf(answers);
  const studio = jobsOf(jobs);
  const seek = vi.fn();
  let taken: ViewerPicker | null = null;
  const onTool = (tool: ViewerPicker | null) => { taken = tool; };
  const shown = clip('c1', 0, 100);
  const shownTimeline = timeline([shown]);
  let edited = editedOf(fake.call, params, frame);
  let drawn = 0;
  const project = { schema: 6, next_id: 20, bins: [], groups: [], media: [media], timelines: [shownTimeline] } as Project;
  const ctx: AiContext = {
    bridge: fake.bridge, session: 1, revision: 10, project, onProblem: vi.fn(), openWindow: vi.fn(), openSettings: vi.fn(), jobs: studio.handle,
  };
  const givenOf = (at: EditedNode): EffectPageGiven => ({ edited: at, timeline: shownTimeline, clip: shown, media, frame: at.timelineFrame ?? 0, onSeek: seek });
  const tree = () => <Harness edited={edited} ctx={ctx} given={page ? givenOf(edited) : null} place={place ? placeOf(edited, project) : null}
    bridge={fake.bridge} disabled={disabled} drawn={drawn} onTool={onTool} />;
  const view = render(tree());
  return {
    call: fake.call, ctx, seek, asked: studio.asked, handle: studio.handle, finish: studio.finish,
    taken: () => taken,
    /** The panel drawn anew, as the palettes draw it whenever the playhead moves. */
    redraw: () => { drawn += 1; view.rerender(tree()); },
    /** What the tool that the panel gave the page is told of the pointer. */
    point: (pointer: ViewPointer) => act(() => { taken?.onPointer(pointer); }),
    sent: () => fake.call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, sent]) => sent as unknown as Sent),
    overlays: () => fake.call.mock.calls.filter(([method]) => method === 'view.overlay').map(([, sent]) => (sent as { overlay: ViewOverlay | null }).overlay),
    calls: (method: string) => fake.call.mock.calls.filter(([each]) => each === method).map(([, sent]) => sent as Record<string, unknown>),
    sync: (revision: number, patch: unknown) => {
      edited = { ...edited, revision, node: { ...edited.node, params: mergePatch(edited.node.params, patch) as Corrector } as EditedNode['node'] };
      view.rerender(tree());
    },
    unmount: () => view.unmount(),
  };
}

const whereOfFixture = (shown: Clip = clip('c1', 0, 100), of: Media = media): EffectWhere => {
  const edited = editedOf(vi.fn(), faceParams(), 10);
  return { edited, timeline: timeline([shown]), clip: shown, media: of };
};

// --- Where a point of the viewer lies on the picture.

describe('a point of the viewer on the upright picture of a clip', () => {
  it('is its share of the picture where the clip is not moved and is of the shape of the canvas', () => {
    const placed = placedAt(clip('c1'), media, { num: 25, den: 1 }, [1920, 1080], 0)!;
    near(sharesOf(placed, [960, 540]), [0.5, 0.5]);
    near(sharesOf(placed, [0, 0]), [0, 0]);
    near(canvasOf(placed, [1, 1]), [1920, 1080]);
  });

  it('lies on a picture of another shape fitted in the middle, with black at its sides', () => {
    const narrow: Media = { ...media, facts: { ...media.facts, video: { ...media.facts.video!, width: 1440, height: 1080 } } };
    expect(fittedSize([1920, 1080], [1440, 1080])).toEqual([1440, 1080]);
    const placed = placedAt(clip('c1'), narrow, { num: 25, den: 1 }, [1920, 1080], 0)!;
    near(sharesOf(placed, [240, 0]), [0, 0]);
    near(sharesOf(placed, [1680, 1080]), [1, 1]);
  });

  it('is of a picture whose sides a quarter turn swaps, whichever way it turns', () => {
    expect(uprightSize({ width: 1920, height: 1080, rotation: 90 })).toEqual([1080, 1920]);
    expect(uprightSize({ width: 1920, height: 1080, rotation: -90 })).toEqual([1080, 1920]);
    expect(uprightSize({ width: 1920, height: 1080, rotation: 180 })).toEqual([1920, 1080]);
    expect(uprightSize({ width: 1920, height: 1080, rotation: 45 })).toEqual([1920, 1080]);
  });

  it('is found again from the canvas where the clip is moved, made larger and turned, its middle where the move puts it', () => {
    const moved = clip('c1', 0, 100, { transform: { x: 0.1, y: -0.05, scale: 1.5, rotation: 30, opacity: 1 } });
    const placed = placedAt(moved, media, { num: 25, den: 1 }, [1920, 1080], 0)!;
    near(canvasOf(placed, [0.5, 0.5]), [1152, 486]);
    for (const shares of [[0.1, 0.2], [0.9, 0.75], [-0.05, 1.05]] as const) near(sharesOf(placed, canvasOf(placed, shares)), shares);
  });

  it('follows a transform with keys at the frame of its keys', () => {
    const keyed = clip('c1', 0, 100, { transform: { x: { keys: [{ frame: 0, value: 0, interp: 'linear' }, { frame: 10, value: 0.5, interp: 'linear' }] },
      y: 0, scale: 1, rotation: 0, opacity: 1 } });
    near(sharesOf(placedAt(keyed, media, { num: 25, den: 1 }, [1920, 1080], 10)!, [1920, 540]), [0.5, 0.5]);
    near(sharesOf(placedAt(keyed, media, { num: 25, den: 1 }, [1920, 1080], 5)!, [1440, 540]), [0.5, 0.5]);
  });

  it('is at the source frame that the clip shows there, which is found again on the timeline', () => {
    const later = clip('c1', 100, 50, { source: { kind: 'media', media: 'm1', in: { ticks: 250, scale: 25 } } });
    expect(sourceFrameOf(later, media, { num: 25, den: 1 }, 110)).toBe(260);
    expect(timelineFrameOf(later, media, { num: 25, den: 1 }, 260)).toBe(110);
    expect(sourceRangeOf(later, media, { num: 25, den: 1 })).toEqual([250, 299]);
    const still: Media = { ...media, facts: { ...media.facts, video: { ...media.facts.video!, still: true } } };
    expect(sourceFrameOf(later, still, { num: 25, den: 1 }, 110)).toBe(0);
    expect(timelineFrameOf(later, still, { num: 25, den: 1 }, 0)).toBeNull();
  });

  it('is of a node of the clip\'s own grade only, of media with a picture, whose place for its jobs is the page\'s', () => {
    const where = whereOfFixture();
    const page = (change: Partial<EffectPage>): EffectPage => ({
      edited: where.edited, timeline: where.timeline, clip: where.clip, media, frame: 10, onSeek: () => {}, take: () => {}, leave: () => {},
      landmark: 1, onLandmark: () => {}, ...change,
    });
    expect(placeOfPage(whereOf(page({}))!)).toEqual({
      target: NODE, timeline: 't1', clip: 'c1', node: 'n1', found: true, media: 'm1', span: [0, 99], frame: 10, composed: false,
    });
    expect(whereOf(page({ edited: { ...where.edited, target: { level: 'timeline', timeline: 't1' } } }))).toBeNull();
    expect(whereOf(page({ edited: { ...where.edited, target: { level: 'pre_clip', group: 'g1' } } }))).toBeNull();
    expect(whereOf(page({ media: { ...media, id: 'm2' } }))).toBeNull();
    expect(whereOf(page({ media: { ...media, facts: { ...media.facts, video: null } } }))).toBeNull();
    expect(whereOf(page({ clip: null }))).toBeNull();
    expect(whereOf(null)).toBeNull();
  });
});

describe('the pointer of the viewer', () => {
  it('goes to the picker of colour in force first, then to the tools of the palettes in their order', () => {
    const picker: ViewerPicker = { cursor: 'crosshair', onPointer: () => {} };
    const mask: ViewerPicker = { cursor: 'crosshair', onPointer: () => {} };
    const face: ViewerPicker = { cursor: 'crosshair', onPointer: () => {} };
    expect(viewerTaker(picker, mask, face)).toBe(picker);
    expect(viewerTaker(null, mask, face)).toBe(mask);
    expect(viewerTaker(null, null, face)).toBe(face);
    expect(viewerTaker(null, null)).toBeNull();
  });

  it('keeps the point of a face chosen last for the panels drawn anew', () => {
    const { result } = renderHook(() => useEffectPageOf({ edited: null, timeline: null, clip: null, media: null, frame: 0, onSeek: () => {} }));
    expect(result.current.page.landmark).toBe(1);
    act(() => result.current.page.onLandmark(33));
    expect(result.current.page.landmark).toBe(33);
  });

  it('is given to a tool that takes it and taken back from it alone', () => {
    const { result } = renderHook(() => useEffectPageOf({ edited: null, timeline: null, clip: null, media: null, frame: 0, onSeek: () => {} }));
    const tool: ViewerPicker = { cursor: 'crosshair', onPointer: () => {} };
    const other: ViewerPicker = { cursor: 'crosshair', onPointer: () => {} };
    act(() => result.current.page.take(tool));
    expect(result.current.tool).toBe(tool);
    act(() => result.current.page.leave(other));
    expect(result.current.tool).toBe(tool);
    act(() => result.current.page.leave(tool));
    expect(result.current.tool).toBeNull();
  });

  it('is on the picture of the clip in shares at the source frame shown, and on nothing on another timeline or beyond the clip', () => {
    const where = whereOfFixture();
    const seen = faceSeenOf(pointerAt('down', 960, 540, 10), where, 10)!;
    expect(seen.source).toBe(10);
    near(seen.shares, [0.5, 0.5]);
    expect(faceSeenOf(pointerAt('down', 960, 540, 10, 't9'), where, 10)).toBeNull();
    expect(faceSeenOf(pointerAt('down', 960, 540, 150), where, 10)).toBeNull();
    expect(faceSeenOf({ ...pointerAt('down', 0, 0), x: null, y: null }, where, 10)).toBeNull();
  });
});

// --- The faces found and the points moved by hand.

describe('the faces found in a frame', () => {
  const faces = [{ rect: [0.1, 0.1, 0.5, 0.5] as [number, number, number, number], score: 0.9 }, { rect: [0.2, 0.2, 0.1, 0.1] as [number, number, number, number], score: 0.8 }];

  it('are chosen by the box that holds a press, the smaller of two', () => {
    expect(faceAt(faces, [0.25, 0.25])).toBe(1);
    expect(faceAt(faces, [0.15, 0.15])).toBe(0);
    expect(faceAt(faces, [0.9, 0.9])).toBeNull();
  });

  it('give the middle of the box chosen at the source frame where they were found, and know it again only there', () => {
    const pick = pickOf({ rect: [0.2, 0.3, 0.2, 0.4], score: 1 }, 7);
    expect(pick.frame).toBe(7);
    near(pick.point, [0.3, 0.5]);
    const detected: Detected = { frame: 7, source: 7, faces };
    expect(chosenAmong(detected, { frame: 7, point: [0.4, 0.4] })).toBe(0);
    expect(chosenAmong(detected, { frame: 7, point: [0.25, 0.25] })).toBe(1);
    expect(chosenAmong(detected, { frame: 8, point: [0.4, 0.4] })).toBeNull();
    expect(chosenAmong(detected, null)).toBeNull();
  });

  it('are drawn as closed boxes over the picture, the corners of the one chosen as active and the others as keys', () => {
    const placed = placedAt(clip('c1'), media, { num: 25, den: 1 }, [1920, 1080], 0)!;
    const drawn = boxesOverlay(placed, faces, 1)!;
    expect(drawn.canvas).toEqual([1920, 1080]);
    expect(drawn.lines).toHaveLength(2);
    expect(drawn.lines[0]).toHaveLength(5);
    near(drawn.lines[0].flat(), [192, 108, 1152, 108, 1152, 648, 192, 648, 192, 108]);
    expect(drawn.dots.map(each => [each.kind, each.at.length])).toEqual([['key', 4], ['active', 4]]);
    near(drawn.dots[1].at[0], [384, 216]);
    expect(boxesOverlay(placed, [], null)).toBeNull();
  });

  it('take away the points moved by hand of another face as one is chosen, and choosing the same one again changes nothing', () => {
    const detected: Detected = { frame: 10, source: 10, faces };
    const keyed = { ...newFaceRefinement(), generation: 2, corrections: [{ frame: 10, landmark: 1, at: [0.5, 0.5] as [number, number] }] };
    expect(pickEdits(keyed, detected, 1)).toEqual([
      ['effect.face', { whole: { frame: 10, point: [0.25, 0.25] } }], ['effect.generation', { whole: 3 }], ['effect.corrections', { whole: [] }],
    ]);
    expect(pickEdits({ ...keyed, face: { frame: 10, point: [0.25, 0.25] } }, detected, 1)).toBeNull();
    expect(pickEdits(newFaceRefinement(), detected, 5)).toBeNull();
  });
});

describe('the points of a face moved by hand', () => {
  const key = (frame: number, landmark: number, x = 0.5, y = 0.5): FaceKey => ({ frame, landmark, at: [x, y] });

  it('take the place of the same point at the same frame, in the order of frames and points', () => {
    expect(withKey([], key(5, 1))).toEqual([key(5, 1)]);
    expect(withKey([key(5, 1)], key(3, 33))).toEqual([key(3, 33), key(5, 1)]);
    expect(withKey([key(5, 1), key(5, 33)], key(5, 1, 0.6, 0.4))).toEqual([key(5, 1, 0.6, 0.4), key(5, 33)]);
  });

  it('are kept no more than 4096, but one put again in its own place', () => {
    const full = Array.from({ length: MOST_CORRECTIONS }, (_, at) => key(Math.floor(at / LANDMARKS), at % LANDMARKS));
    expect(withKey(full, key(1000, 1))).toBeNull();
    expect(withKey(full, key(0, 1, 0.1, 0.1))).toHaveLength(MOST_CORRECTIONS);
  });

  it('are deleted at a frame alone, and the frames before and after with points are found', () => {
    const keys = [key(5, 1), key(10, 1), key(10, 33), key(20, 61)];
    expect(keysAt(keys, 10)).toEqual([key(10, 1), key(10, 33)]);
    expect(withoutKeysAt(keys, 10)).toEqual([key(5, 1), key(20, 61)]);
    expect(nextKeyFrame(keys, 10, 1)).toBe(20);
    expect(nextKeyFrame(keys, 10, -1)).toBe(5);
    expect(nextKeyFrame(keys, 20, 1)).toBeNull();
    expect(nextKeyFrame(keys, 5, -1)).toBeNull();
  });

  it('lie within a little beyond the picture, kept to six decimals', () => {
    expect(heldShare(1.5)).toBe(1.1);
    expect(heldShare(-0.3)).toBe(-0.1);
    expect(heldShare(0.1234567)).toBe(0.123457);
  });

  it('are drawn at the frame shown as keys, the one being dragged as the active key', () => {
    const placed = placedAt(clip('c1'), media, { num: 25, den: 1 }, [1920, 1080], 0)!;
    const drawn = keysOverlay(placed, [key(10, 1), key(10, 33, 0.25, 0.75)], key(10, 33, 0.75, 0.25))!;
    expect(drawn.lines).toEqual([]);
    expect(drawn.dots.map(each => each.kind)).toEqual(['key', 'active']);
    near(drawn.dots[0].at.flat(), [960, 540]);
    near(drawn.dots[1].at.flat(), [1440, 270]);
    expect(keysOverlay(placed, [], null)).toBeNull();
  });

  it('are named by points of the mesh that it has, each once', () => {
    expect(FACE_POINTS.every(each => each.landmark >= 0 && each.landmark < LANDMARKS)).toBe(true);
    expect(new Set(FACE_POINTS.map(each => each.landmark)).size).toBe(FACE_POINTS.length);
    expect(new Set(FACE_POINTS.map(each => each.label)).size).toBe(FACE_POINTS.length);
  });
});

describe('what the panels share', () => {
  it('count the frames of runs', () => {
    expect(framesIn([[0, 9], [20, 20]])).toBe(11);
    expect(framesIn([])).toBe(0);
  });

  it('say missing the models that the list says are not installed, and none that it does not name', () => {
    const listed = { models: [{ id: 'migan', title: 'MI-GAN', state: 'missing' }, { id: 'face_mesh', title: 'Face Mesh', state: 'installed' }] };
    expect(missingOf(listed as never, ['migan', 'face_mesh', 'blazeface_full'])).toEqual([{ id: 'migan', title: 'MI-GAN' }]);
    expect(missingOf(null, ['migan'])).toEqual([]);
  });

  it('have their words in three languages, the labels without a full stop and the sentences with one', () => {
    for (const labels of [colorAiLabelsEn, colorAiLabelsZh, colorAiLabelsJa]) expect(Object.values(labels).filter(each => /[.。]$/.test(each))).toEqual([]);
    expect(Object.values(colorAiHintsEn).filter(each => !each.endsWith('.'))).toEqual([]);
    for (const hints of [colorAiHintsZh, colorAiHintsJa]) expect(Object.values(hints).filter(each => !each.endsWith('。'))).toEqual([]);
    expect(Object.keys(colorAiLabelsZh)).toEqual(Object.keys(colorAiLabelsEn));
  });
});

// --- The Object Removal panel.

describe('the Object Removal panel (pp. 3567–3569)', () => {
  it('shows the settings of its effect, those that an older node leaves out as a new one has them', async () => {
    mount({ params: { effect: { kind: 'object_removal', search: 20 } } });
    await settle();
    expect(boxOf('effect.grow').value).toBe('4.0');
    expect(boxOf('effect.search').value).toBe('20');
    expect(choiceOf('removal-scene', 'background').getAttribute('aria-checked')).toBe('true');
    expect(choiceOf('removal-blend', 'linear').getAttribute('aria-checked')).toBe('true');
    expect(choiceOf('removal-plate', 'internal').getAttribute('aria-checked')).toBe('true');
    expect(byTest('removal-hint')!.textContent).toBe(colorAiHintsEn['The hole is the key of this node: isolate the object with a window, the qualifier or Magic Mask, then press Scene Analysis.']);
  });

  it('sets each switch and choice as one step at its path under the effect', async () => {
    const panel = mount({ params: removalParams() });
    await settle();
    fireEvent.click(switchOf('removal-no-motion'));
    await settle();
    fireEvent.click(choiceOf('removal-scene', 'boundary'));
    await settle();
    fireEvent.click(choiceOf('removal-blend', 'adaptive'));
    await settle();
    fireEvent.click(switchOf('removal-show-mask'));
    await settle();
    expect(panel.sent().map(each => each.ops.map(op => [op.op, op.id, op.params]))).toEqual([
      [['set_node', 'n1', { effect: { assume_no_motion: true } }]],
      [['set_node', 'n1', { effect: { scene: 'boundary' } }]],
      [['set_node', 'n1', { effect: { blend: 'adaptive' } }]],
      [['set_node', 'n1', { effect: { show_mask: true } }]],
    ]);
    expect(panel.sent().every(each => each.gesture === undefined && each.revision === 10)).toBe(true);
  });

  it('drags the Search Range as one gesture and sends it in whole frames', async () => {
    const panel = mount({ params: removalParams() });
    await settle();
    drag(nameOf('effect.search'), 11);
    await settle();
    const sent = panel.sent();
    expect(sent.length).toBeGreaterThan(0);
    expect(sent[0].ops[0].params).toEqual({ effect: { search: 12 } });
    expect(sent[0].gesture?.id).toMatch(/^palette-/);
    expect(sent[sent.length - 1].gesture).toEqual({ id: sent[0].gesture!.id, end: true });
  });

  it('raises the generation as one step at Scene Analysis, then asks the job of the node', async () => {
    const panel = mount({ params: removalParams({ generation: 4 }) });
    await settle();
    fireEvent.click(byTest('removal-analyse')!);
    await settle();
    expect(panel.sent()).toEqual([{ revision: 10, ops: [{ op: 'set_node', grade: TARGET, id: 'n1', params: { effect: { generation: 5 } } }] }]);
    expect(panel.asked).toEqual([{ kind: 'object_removal', target: NODE }]);
  });

  it('raises the generation of a composition node with its Fusion operation and settings', () => {
    const place: EffectPlace = {
      target: { fusion: { timeline: 't1', clip: 'c1', node: 'n1' } }, timeline: 't1', clip: 'c1', node: 'n1',
      found: true, media: 'm1', span: [0, 99], frame: 10, composed: true,
    };
    expect(regenerated(place, { ...newObjectRemoval(), generation: 4 })).toEqual({
      op: 'set_fusion_node', timeline: 't1', clip: 'c1', id: 'n1', params: { generation: 5 },
    });
  });

  it('asks it of the page\'s clip where the palette does not say where the node is, and nothing outside the page', async () => {
    const panel = mount({ params: removalParams(), place: false });
    await settle();
    fireEvent.click(byTest('removal-analyse')!);
    await settle();
    expect(panel.asked).toEqual([{ kind: 'object_removal', target: NODE }]);
    panel.unmount();
    mount({ params: removalParams(), place: false, page: false });
    await settle();
    expect((byTest('removal-analyse') as HTMLButtonElement).disabled).toBe(true);
    expect(byTest('removal-no-clip')!.textContent).toBe(colorAiHintsEn['Choose a clip of the timeline to work on its picture.']);
  });

  it('asks nothing while a job of the node runs, shows how far it has come, and stops it', async () => {
    const panel = mount({ params: removalParams(), jobs: [running('object_removal', [[0, 4]])] });
    await settle();
    expect((byTest('removal-analyse') as HTMLButtonElement).disabled).toBe(true);
    expect(byTest('removal-filled-job-share')!.textContent).toBe('50%');
    expect(byTest('removal-filled')!.dataset.frames).toBe('5');
    fireEvent.click(byTest('removal-filled-cancel')!);
    expect(panel.handle.cancel).toHaveBeenCalledWith('vj9');
  });

  it('takes the frame shown for an external clean plate where none is chosen, and the frame shown again at Use Current Frame', async () => {
    const panel = mount({ params: removalParams(), frame: 30 });
    await settle();
    fireEvent.click(choiceOf('removal-plate', 'external'));
    await settle();
    expect(panel.sent()[0].ops[0].params).toEqual({ effect: { clean_plate: 'external', plate_frame: 30 } });
    expect(plateEdits({ ...newObjectRemoval(), plate_frame: 12 }, 'external', 30)).toEqual([['effect.clean_plate', { whole: 'external' }]]);
    // The engine's copy comes back at the next revision, with the plate as another client set it.
    panel.sync(11, { effect: { clean_plate: 'external', plate_frame: 12 } });
    await settle();
    expect(boxOf('effect.plate_frame').value).toBe('12');
    fireEvent.click(byTest('removal-plate-go')!);
    expect(panel.seek).toHaveBeenCalledWith(12);
    panel.seek.mockClear();
    fireEvent.click(byTest('removal-plate-current')!);
    await settle();
    expect(panel.sent()[1].ops[0].params).toEqual({ effect: { plate_frame: 30 } });
    expect(boxOf('effect.plate_frame').value).toBe('30');
    expect((byTest('removal-plate-go') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(byTest('removal-plate-go')!);
    expect(panel.seek).not.toHaveBeenCalled();
  });

  it('shows the frames filled of the series, and what the last analysis could not fill', async () => {
    const panel = mount({ params: removalParams(), answers: { 'video.series': () => ({ series: [{ media: 'm1', done: [[0, 49]] }] }) } });
    await seriesAsked();
    expect(panel.calls('video.series')[0]).toEqual({ job: { kind: 'object_removal', target: NODE } });
    expect(byTest('removal-filled')!.dataset.frames).toBe('50');
    expect(byTest('removal-filled-share')!.textContent).toBe(`${colorAiLabelsEn.Analyzed} 50%`);
    await act(async () => panel.finish({
      job: 'vj1', kind: 'object_removal', subject: { timeline: 't1', clip: 'c1', node: 'n1' }, outcome: 'done', result: { done: [[0, 49]], unfilled: [[3, 5]] },
    }));
    expect(byTest('removal-unfilled')!.textContent).toBe(colorAiHintsEn['{n} frames could not be filled: they are shown gray.'].replace('{n}', '3'));
    // The palettes draw the panel anew as the playhead moves: what the analysis could not fill is still said.
    panel.redraw();
    await settle();
    expect(byTest('removal-unfilled')).not.toBeNull();
    // An analysis of another generation has said nothing yet.
    panel.sync(11, { effect: { generation: 1 } });
    await settle();
    expect(byTest('removal-unfilled')).toBeNull();
    expect(unfilledOf(7)).toBe(7);
    expect(unfilledOf([[0, 1], [5, 5]])).toBe(3);
    expect(unfilledOf('none')).toBeNull();
  });

  it('says that the settings are not analysed yet where the series holds nothing, and asks of other settings anew', async () => {
    const panel = mount({ params: removalParams() });
    await seriesAsked();
    expect(byTest('removal-filled-empty')!.textContent).toBe(colorAiHintsEn['These settings have not been analyzed yet.']);
    expect(fillSettings({ ...newObjectRemoval(), show_mask: true })).toBe(fillSettings(newObjectRemoval()));
    expect(fillSettings({ ...newObjectRemoval(), search: 20 })).not.toBe(fillSettings(newObjectRemoval()));
    const asked = panel.calls('video.series').length;
    panel.sync(11, { effect: { search: 30 } });
    await seriesAsked();
    expect(panel.calls('video.series').length).toBe(asked + 1);
  });

  it('says the models that it lacks, and Download opens the AI models panel', async () => {
    const panel = mount({
      params: removalParams(), answers: { 'ai.models': () => ({ runtimes: [], models: [{ id: 'migan', title: 'MI-GAN', state: 'missing' }] }) },
    });
    await settle();
    expect(byTest('effects-models-names')!.textContent).toBe('MI-GAN');
    fireEvent.click(byTest('effects-models-download')!);
    expect(panel.ctx.openSettings).toHaveBeenCalledWith('ai', 'migan');
  });

  it('takes no change on a node of a grade that is not a clip\'s', async () => {
    mount({ params: removalParams(), disabled: true });
    await settle();
    expect(switchOf('removal-no-motion').disabled).toBe(true);
    expect((byTest('removal-analyse') as HTMLButtonElement).disabled).toBe(true);
  });
});

// --- The Face Refinement panel.

describe('the Face Refinement panel (pp. 3535–3542)', () => {
  const found = { faces: [{ rect: [0.1, 0.1, 0.3, 0.4], score: 0.9 }, { rect: [0.6, 0.2, 0.2, 0.3], score: 0.8 }] };

  it('asks the faces of the clip at the playhead and draws their boxes over the picture', async () => {
    const panel = mount({ params: faceParams(), answers: { 'face.detect': () => found } });
    await settle();
    fireEvent.click(byTest('face-detect')!);
    await settle();
    expect(panel.calls('face.detect')).toEqual([{ timeline: 't1', clip: 'c1', frame: 10 }]);
    expect(byTest('face-found-0')!.textContent).toBe(colorAiLabelsEn['Face {n}'].replace('{n}', '1'));
    expect(byTest('face-found-1')).not.toBeNull();
    const drawn = panel.overlays().at(-1)!;
    expect(drawn.lines).toHaveLength(2);
    near(drawn.lines[1].flat(), [1152, 216, 1536, 216, 1536, 540, 1152, 540, 1152, 216]);
    expect(panel.taken()).not.toBeNull();
  });

  it('chooses the face whose box is clicked on the viewer at the source frame shown, and tracks it anew', async () => {
    const panel = mount({ params: faceParams({ generation: 1 }), answers: { 'face.detect': () => found } });
    await settle();
    fireEvent.click(byTest('face-detect')!);
    await settle();
    await panel.point(pointerAt('down', 1344, 378));
    await settle();
    expect(panel.sent()).toHaveLength(1);
    const params = panel.sent()[0].ops[0].params as { effect: { face: { frame: number; point: number[] }; generation: number } };
    expect(params.effect.face.frame).toBe(10);
    near(params.effect.face.point, [0.7, 0.35]);
    expect(params.effect.generation).toBe(2);
  });

  it('chooses a face by its button too, and a click outside every box chooses none and says where to click', async () => {
    const panel = mount({ params: faceParams(), answers: { 'face.detect': () => found } });
    await settle();
    fireEvent.click(byTest('face-detect')!);
    await settle();
    await panel.point(pointerAt('down', 1824, 1026));
    await settle();
    expect(panel.sent()).toEqual([]);
    expect(byTest('face-said')!.textContent).toBe(colorAiHintsEn['Click inside a box on the viewer, or choose a face here, to refine it.']);
    fireEvent.click(byTest('face-found-0')!);
    await settle();
    const params = panel.sent()[0].ops[0].params as { effect: { face: { frame: number; point: number[] } } };
    near(params.effect.face.point, [0.25, 0.3]);
  });

  it('says that no face was found, and why the engine did not look', async () => {
    const empty = mount({ params: faceParams(), answers: { 'face.detect': () => ({ faces: [] }) } });
    await settle();
    fireEvent.click(byTest('face-detect')!);
    await settle();
    expect(byTest('face-said')!.textContent).toBe(colorAiHintsEn['No face was found in this frame.']);
    empty.unmount();
    mount({ params: faceParams(), answers: { 'face.detect': () => new Error('face.detect is not built yet') } });
    await settle();
    fireEvent.click(byTest('face-detect')!);
    await settle();
    expect(byTest('face-failed')!.textContent).toBe(videoAiHintsEn['This feature is unavailable in this version.']);
  });

  it('asks face_track from the source frame shown in each direction of its buttons, and Stop cancels the job', async () => {
    const panel = mount({ params: faceParams(pickedFace), frame: 30 });
    await settle();
    for (const each of FACE_TRACK_BUTTONS) fireEvent.click(byTest(`face-track-${each.direction}`)!);
    expect(panel.asked).toEqual(FACE_TRACK_BUTTONS.map(each => ({ kind: 'face_track', target: NODE, direction: each.direction, frame: 30 })));
    expect(FACE_TRACK_BUTTONS.map(each => each.direction)).toEqual(['reverse', 'one_reverse', 'frame', 'both', 'one_forward', 'forward']);
    panel.unmount();
    const busy = mount({ params: faceParams(pickedFace), jobs: [running('face_track', [[0, 30]])] });
    await settle();
    expect((byTest('face-track-forward') as HTMLButtonElement).disabled).toBe(true);
    expect(byTest('face-tracked')!.dataset.frames).toBe('31');
    fireEvent.click(byTest('face-track-stop')!);
    expect(busy.handle.cancel).toHaveBeenCalledWith('vj9');
  });

  it('asks the series of the track of the face from the frame it was chosen at', async () => {
    const panel = mount({ params: faceParams(pickedFace), frame: 40 });
    await seriesAsked();
    expect(panel.calls('video.series')[0]).toEqual({ job: { kind: 'face_track', target: NODE, direction: 'forward', frame: 10 } });
  });

  it('tracks from the frame that the palette says where the page is not there, and finds no face without it', async () => {
    const panel = mount({ params: faceParams(pickedFace), page: false });
    await settle();
    fireEvent.click(byTest('face-track-forward')!);
    expect(panel.asked).toEqual([{ kind: 'face_track', target: NODE, direction: 'forward', frame: 10 }]);
    expect((byTest('face-detect') as HTMLButtonElement).disabled).toBe(true);
    expect(byTest('face-no-clip')).not.toBeNull();
  });

  it('tracks nothing before a face is chosen', async () => {
    const panel = mount({ params: faceParams() });
    await settle();
    expect((byTest('face-track-forward') as HTMLButtonElement).disabled).toBe(true);
    expect(byTest('face-hint')!.textContent).toBe(colorAiHintsEn['Detect the faces in the frame, then click the box of the face to refine.']);
    expect(panel.taken()).toBeNull();
  });

  it('puts the point chosen where a press and a drag on the viewer leave it, at the source frame shown, as one step', async () => {
    const panel = mount({ params: faceParams({ ...pickedFace, interpolate: true }) });
    await settle();
    fireEvent.change(byTest('face-point')!, { target: { value: '33' } });
    // The palettes draw the panel anew as the playhead moves: the point chosen stays chosen.
    panel.redraw();
    await settle();
    expect((byTest('face-point') as HTMLSelectElement).value).toBe('33');
    await panel.point(pointerAt('down', 960, 540));
    await panel.point(pointerAt('move', 1056, 594));
    const live = panel.overlays().at(-1)!;
    expect(live.dots.map(each => each.kind)).toEqual(['active']);
    near(live.dots[0].at.flat(), [1056, 594]);
    await panel.point(pointerAt('up', 1056, 594));
    await settle();
    const params = panel.sent()[0].ops[0].params as { effect: { corrections: FaceKey[] } };
    expect(params.effect.corrections.map(each => [each.frame, each.landmark])).toEqual([[10, 33]]);
    near(params.effect.corrections[0].at, [0.55, 0.55]);
  });

  it('drags a point moved at the frame from where it is, and Escape takes a press back', async () => {
    const panel = mount({ params: faceParams({ ...pickedFace, interpolate: true, corrections: [{ frame: 10, landmark: 1, at: [0.5, 0.5] }] }) });
    await settle();
    await panel.point(pointerAt('down', 965, 540));
    await panel.point(pointerAt('move', 1061, 594));
    await panel.point(pointerAt('up', 1061, 594));
    await settle();
    const params = panel.sent()[0].ops[0].params as { effect: { corrections: FaceKey[] } };
    expect(params.effect.corrections.map(each => [each.frame, each.landmark])).toEqual([[10, 1]]);
    near(params.effect.corrections[0].at, [0.55, 0.55]);
    await panel.point(pointerAt('down', 300, 300));
    await act(async () => { window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); });
    await panel.point(pointerAt('up', 400, 400));
    await settle();
    expect(panel.sent()).toHaveLength(1);
  });

  it('goes to the frames before and after with points, and deletes those of the frame or all of them', async () => {
    const corrections = [{ frame: 5, landmark: 1, at: [0.5, 0.5] }, { frame: 10, landmark: 1, at: [0.5, 0.5] }, { frame: 20, landmark: 33, at: [0.4, 0.4] }];
    const panel = mount({ params: faceParams({ ...pickedFace, interpolate: true, corrections }) });
    await settle();
    expect(byTest('face-keys-here')!.textContent).toBe(colorAiLabelsEn['Keys at this frame: {n}'].replace('{n}', '1'));
    fireEvent.click(byTest('face-key-next')!);
    fireEvent.click(byTest('face-key-previous')!);
    expect(panel.seek.mock.calls).toEqual([[20], [5]]);
    fireEvent.click(byTest('face-keys-delete-here')!);
    await settle();
    expect(panel.sent()[0].ops[0].params).toEqual({ effect: { corrections: [corrections[0], corrections[2]] } });
    fireEvent.click(byTest('face-keys-delete-all')!);
    await settle();
    expect(panel.sent()[1].ops[0].params).toEqual({ effect: { corrections: [] } });
  });

  it('gives the viewer back once Interpolate is off, and when it is gone', async () => {
    const panel = mount({ params: faceParams({ ...pickedFace, interpolate: true }) });
    await settle();
    expect(panel.taken()).not.toBeNull();
    panel.sync(11, { effect: { interpolate: false } });
    await settle();
    expect(panel.taken()).toBeNull();
    panel.sync(12, { effect: { interpolate: true } });
    await settle();
    expect(panel.taken()).not.toBeNull();
    panel.unmount();
    expect(panel.taken()).toBeNull();
  });

  it('sends a number of a group with its group\'s list whole, dragged as one gesture', async () => {
    const panel = mount({ params: faceParams({ eyes: [0, 0.3, 0, 0] }) });
    await settle();
    drag(nameOf('effect.eyes.0'), 100);
    await settle();
    const sent = panel.sent();
    expect(sent[0].ops[0].params).toEqual({ effect: { eyes: [0.2, 0.3, 0, 0] } });
    expect(sent[sent.length - 1].gesture?.end).toBe(true);
  });

  it('keeps the low end of a range of Skin Isolation below its high end', () => {
    const skin = { ...newSkinIsolation(), shadow: [0, 0.6] as [number, number] };
    expect(rangeEdits(skin, 'shadow', 0, 0.8)).toEqual([['effect.skin.shadow', { whole: [0.6, 0.6] }]]);
    expect(rangeEdits(skin, 'shadow', 1, 0.2)).toEqual([['effect.skin.shadow', { whole: [0, 0.2] }]]);
    expect(rangeEdits(skin, 'tint', 1, 0.9)).toEqual([['effect.skin.tint', { whole: [0, 0.9] }]]);
  });

  it('has a control for every number of every group of the effect, and reads an older node as a new one', async () => {
    const made = newFaceRefinement();
    for (const group of FACE_GROUPS) expect(group.items).toHaveLength(made[group.field].length);
    mount({ params: { effect: { kind: 'face_refinement', strength: 0.5 } } });
    await settle();
    for (const group of FACE_GROUPS) {
      expect(document.querySelectorAll(`[data-test="face-${group.field}"] [data-field^="effect.${group.field}."]`)).toHaveLength(group.items.length);
    }
    expect(boxOf('effect.strength').value).toBe('0.500');
    expect(boxOf('effect.skin.region_size').value).toBe('0.500');
    expect(choiceOf('face-skin-source', 'internal').getAttribute('aria-checked')).toBe('true');
    expect(switchOf('face-limit').checked).toBe(true);
  });

  it('sets the source of the skin mask and its switches as one step each', async () => {
    const panel = mount({ params: faceParams() });
    await settle();
    fireEvent.click(choiceOf('face-skin-source', 'input_alpha'));
    await settle();
    fireEvent.click(switchOf('face-exclude-mouth'));
    await settle();
    fireEvent.click(switchOf('face-show-overlay'));
    await settle();
    expect(panel.sent().map(each => each.ops[0].params)).toEqual([
      { effect: { skin: { source: 'input_alpha' } } }, { effect: { skin: { exclude_mouth: true } } }, { effect: { show_overlay: true } },
    ]);
  });

  it('takes no change and finds no face on a node of a grade that is not a clip\'s', async () => {
    const panel = mount({ params: faceParams({ ...pickedFace, interpolate: true }), disabled: true });
    await settle();
    expect((byTest('face-detect') as HTMLButtonElement).disabled).toBe(true);
    expect((byTest('face-track-forward') as HTMLButtonElement).disabled).toBe(true);
    expect(switchOf('face-interpolate').disabled).toBe(true);
    expect(panel.taken()).toBeNull();
  });
});
