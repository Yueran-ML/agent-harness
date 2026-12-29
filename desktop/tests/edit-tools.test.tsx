// @vitest-environment jsdom
/**
 * The edit tools of the AI round of video (spec of the video AI round, §13.5–§13.7 and §17.6): the actions that the menus call,
 * the beats of a clip of sound and the lines drawn of them, snapping to those lines, where the upright picture of a clip lies on its
 * timeline, the Reference Point box of Smart Reframe (dragged, and on the timeline viewer of the Edit page), Smart Reframe in the
 * Inspector, and the dialog of Multicam SmartSwitch.
 *
 * Every number below is worked out by hand from the fixtures, none is measured, and none is a guessed bound:
 *
 * | what | worked out as |
 * |---|---|
 * | beats 0.5 s apart at 25 frames a second, cut 0.5 s in | 12.5 frames apart from the cut: 0, 12.5 → 13, 25, 37.5 → 38 (`Math.round`) |
 * | the same clip backward | a frame `k` plays place `50 − k`: 37.5 → 38, 25, 12.5 → 13; the cut itself is the clip's end, left out |
 * | twice the speed | a beat every 6.25 frames: 0 and 6; 12.5 is past the clip's 10 frames |
 * | the timeline 1920 × 1080, the picture 1920 × 1080 | a share (x, y) lies at (1920 x, 1080 y) |
 * | moved 0.25 right and made twice as large | (x, y) at (3840 x − 480, 2160 y − 540) |
 * | turned 90° clockwise | the top left corner at (960 + 540, 540 − 960) |
 * | turned a quarter by its media | 1080 × 1920 fitted into 607.5 × 1080, its left at 656.25 |
 * | the reach of a corner | 8 pixels of the screen, the picture shown half as large: 16 of the timeline |
 * | the source frame under the playhead | the clip begins at frame 10, cut 2 s in: frame 15 shows picture 55, its first picture 50 |
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import {
  DEFAULT_SMART_SWITCH, beatsJobs, detectBeats, heldSwitchSettings, multicamAngles, presentModels, reframeJob, smartReframe, smartSwitch,
  smartSwitchJob, switchModels,
} from '../src/studio/ai/actions/editTools';
import { AiContextOf, type AiContext } from '../src/studio/ai/context';
import type { VideoJob, VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import { emptyGrade, type Clip, type ClipTrack, type EngineEvent, type Media, type Project, type Timeline, type ViewOverlay, type ViewPointer } from '../src/studio/engine';
import { SmartReframe } from '../src/studio/inspector/ai/SmartReframe';
import {
  FIRST_BOX, LEAST_SIDE, addBoxViewer, boxOverlay, canvasToShare, changeReframeBox, draggedBox, fit, gripAt, hasTimelineShape, pictureAt,
  reframeBoxState, setReframeBox, shareToCanvas, tellBoxView, uprightSize, useReframeBox, type BoxView,
} from '../src/studio/inspector/ai/reframeBox';
import { SmartSwitchDialog } from '../src/studio/multicam/SmartSwitchDialog';
import { BeatLines } from '../src/studio/timeline/ai/BeatLines';
import { beatsShown, clipBeats, densityOf, forgetBeats, withBeats, type ClipBeat } from '../src/studio/timeline/ai/beats';
import { snapCandidates } from '../src/studio/timeline/snap';
import type { MediaBeats, ShareRect, VideoJobAsk } from '../src/studio/videoAiEngine';
import { likeABrowser } from './mounted';
import { clip, media } from './timeline-fixture';

/** A viewer of the box that a test said is there, which is gone after it whatever happened. */
let viewerGone: (() => void) | null = null;

beforeEach(() => { likeABrowser(); });
afterEach(() => {
  cleanup();
  viewerGone?.();
  viewerGone = null;
  act(() => { setReframeBox(null); tellBoxView('hidden'); });
  forgetBeats();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  delete document.body.dataset.overlay;
});

const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });
const one = <T extends HTMLElement = HTMLElement>(name: string) => {
  const found = [...document.querySelectorAll<T>(`[data-test="${name}"]`)];
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const none = (name: string) => document.querySelector(`[data-test="${name}"]`) === null;
/** A number to a millionth, with no sign on a zero: what floating arithmetic leaves of an exact number. */
const near = (value: number) => Math.round(value * 1e6) / 1e6 + 0;
const nearAll = (values: readonly number[]) => values.map(near);
/** An overlay with its points to a millionth. */
const nearOverlay = (overlay: ViewOverlay): ViewOverlay => ({
  ...overlay, lines: overlay.lines.map(line => line.map(([x, y]): [number, number] => [near(x), near(y)])),
  dots: overlay.dots.map(dot => ({ ...dot, at: dot.at.map(([x, y]): [number, number] => [near(x), near(y)]) })),
});

// --- The project of the tests: an interview of 1920 × 1080 at 25 frames a second, a still, and a multicam clip of two angles.

const RATE = { num: 25, den: 1 };
const NO_MARKS = { in: null, out: null };
const still: Media = { ...media, id: 'm2', name: 'Poster', facts: { ...media.facts, video: { ...media.facts.video!, still: true } } };
const beaten: Media = { ...media, ai: { beats: { digest: 'b'.repeat(64), bpm: 120, meter: 4, model: 'beat_this/1' } } };
const BEATS: MediaBeats = { beats_us: [0, 500_000, 1_000_000, 1_500_000, 2_000_000], downbeats: [0, 4], bpm: 120, meter: 4 };
const track = (id: string, kind: 'video' | 'audio', clips: Clip[], fields: Partial<ClipTrack> = {}): ClipTrack => ({
  id, kind, name: id, enabled: true, locked: false, clips, transitions: [], ...fields,
});
/** The clip of the interview at frame 10, cut 2 s into it. */
const interview = clip('c1', 10, 20, { source: { kind: 'media', media: 'm1', in: { ticks: 50, scale: 25 } } });
const poster = clip('c2', 30, 20, { source: { kind: 'media', media: 'm2', in: { ticks: 0, scale: 25 } } });
const multicamClip = clip('mc1', 200, 50, { source: { kind: 'nested', timeline: 'mc', track: 'V1', in: { ticks: 0, scale: 25 } } });
const main = (width = 1920, height = 1080, fields: Partial<ClipTrack> = {}): Timeline => ({
  id: 't1', name: 'Main', rate: RATE, width, height, sample_rate: 48000, grade: emptyGrade(),
  tracks: [track('V1', 'video', [interview, poster, multicamClip], fields)],
});
const angles: Timeline = {
  id: 'mc', name: 'Angles', rate: RATE, width: 1920, height: 1080, sample_rate: 48000, grade: emptyGrade(),
  tracks: [track('V1', 'video', [clip('ac1', 0, 300)]), track('V2', 'video', [clip('ac2', 0, 300)])],
  multicam: { angles: [{ name: 'Cam A', video: 'V1' }, { name: 'Cam B', video: 'V2' }], sync: 'timecode', bin: null },
};
const projectOf = (shown: Timeline = main()): Project => ({ schema: 6, next_id: 10, bins: [], groups: [], media: [media, still], timelines: [shown, angles] });
/** The timeline of the shape of a phone's screen, which the interview is reframed onto. */
const upright = () => main(1080, 1920);
const KEY = { session: 1, timeline: 't1', clip: 'c1' };

type Call = ReturnType<typeof vi.fn>;
/** A bridge of the test's: it answers each call as `answer` says (an `Error` is a refusal), and tells what the test tells. */
function bridgeOf(answer: (method: string, params?: Record<string, unknown>) => unknown) {
  const listeners = new Set<(event: EngineEvent) => void>();
  const call: Call = vi.fn(async (method: string, params?: Record<string, unknown>) => {
    const result = answer(method, params);
    return result instanceof Error
      ? { ok: false, error: { code: -32602, message: result.message, data: { reason: result.message } } }
      : { ok: true, result: result ?? {} };
  });
  const bridge = {
    call, onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
  const tell = (event: EngineEvent) => act(() => { for (const listener of [...listeners]) listener(event); });
  return { bridge, call, tell };
}
/** The calls of a method, by their params. */
const sentOf = (call: Call, method: string) => call.mock.calls.filter(([each]) => each === method).map(([, params]) => params);

/** A model as `ai.models` lists it, of what the page reads of it. */
const model = (id: string, state: string) => ({ id, state });

/** The AI context of the studio on a bridge of the test's: the jobs asked are kept, and `ai.models` lists the models given. */
function contextOf(project: Project = projectOf(), jobs: VideoJob[] = [], models = [model('dfine_n', 'installed'), model('silero_vad', 'installed'),
  model('blazeface_full', 'installed'), model('face_mesh', 'imported')]) {
  const asked: VideoJobAsk[] = [];
  const { bridge, call, tell } = bridgeOf(method => (method === 'ai.models' ? { runtimes: [], models } : {}));
  const handle: VideoJobsHandle = {
    jobs,
    ask: vi.fn(async (job: VideoJobAsk) => { asked.push(job); return `vj${asked.length}`; }),
    cancel: vi.fn(), dismiss: vi.fn(), of: () => [], onFinished: () => () => {},
  };
  const ctx: AiContext = {
    bridge, session: 1, revision: 7, project, onProblem: vi.fn(), openWindow: vi.fn(), openSettings: vi.fn(), jobs: handle,
  };
  return { ctx, asked, call, tell };
}
/** The same context with the jobs of the project as given. */
const withJobs = (ctx: AiContext, jobs: VideoJob[]): AiContext => ({ ...ctx, jobs: { ...ctx.jobs, jobs } });
/** A job of the project as the page follows it. */
const jobOf = (fields: Partial<VideoJob>): VideoJob => ({
  job: 'vj1', kind: 'smart_switch', subject: { timeline: 't1', clip: 'mc1' }, lane: 'cpu', state: 'running', stage: 'running_model', share: 0.5,
  own: false, outcome: null, cancelling: false, ...fields,
});

// --- The actions.

describe('the actions of the edit tools', () => {
  it('ask a job of beats of each media chosen, each once, and open SmartSwitch on its clip', async () => {
    const { ctx, asked } = contextOf();
    detectBeats(ctx, ['m1', 'm3', 'm1']);
    smartSwitch(ctx, 't1', 'mc1');
    await settle();
    expect(asked).toEqual([{ kind: 'beats', media: 'm1' }, { kind: 'beats', media: 'm3' }]);
    expect(ctx.jobs.ask).toHaveBeenCalledWith({ kind: 'beats', media: 'm1' });
    expect(ctx.openWindow).toHaveBeenCalledWith('smart_switch', { timeline: 't1', clip: 'mc1' });
    expect(beatsJobs([])).toEqual([]);
  });

  it('ask Smart Reframe of the clips chosen with Auto, each once, and nothing of no clip', async () => {
    const { ctx, asked } = contextOf();
    smartReframe(ctx, 't1', ['c1', 'c2', 'c1']);
    smartReframe(ctx, 't1', []);
    await settle();
    expect(asked).toEqual([{ kind: 'reframe', timeline: 't1', clips: ['c1', 'c2'], object: { auto: {} } }]);
    expect(reframeJob('t1', [], { auto: {} })).toBeNull();
    expect(reframeJob('t1', ['c1'], { box: [0.25, 0.25, 0.5, 0.5], frame: 55 })).toEqual({
      kind: 'reframe', timeline: 't1', clips: ['c1'], object: { box: [0.25, 0.25, 0.5, 0.5], frame: 55 },
    });
  });

  it('hold the settings of SmartSwitch within what the engine takes, and its wide angles among the angles of the clip', () => {
    expect(heldSwitchSettings({ ...DEFAULT_SMART_SWITCH, min_edit_s: 0.01, delay_s: 12, wide: [3, 1, 1, -1, 0.5, 2] }, 3))
      .toEqual({ ...DEFAULT_SMART_SWITCH, min_edit_s: 0.1, delay_s: 10, wide: [1, 2] });
    expect(heldSwitchSettings({ ...DEFAULT_SMART_SWITCH, min_edit_s: Number.NaN, delay_s: -1 }, 2)).toEqual({ ...DEFAULT_SMART_SWITCH, min_edit_s: 2, delay_s: 0 });
    expect(smartSwitchJob('t1', 'mc1', { ...DEFAULT_SMART_SWITCH, wide: [0, 2] }, 2)).toEqual({
      kind: 'smart_switch', timeline: 't1', clip: 'mc1', settings: { ...DEFAULT_SMART_SWITCH, wide: [0] },
    });
    expect(DEFAULT_SMART_SWITCH).toEqual({
      min_edit_s: 2, delay_s: 0.5, auto_wide: true, wide: [], wide_frequency: 'medium', wide_at_ends: true, wide_in_silence: true, switch: 'video', fast: false,
    });
  });

  it('find the angles of the multicam clip that a clip is cut from, and none of another clip', () => {
    const project = projectOf();
    expect(multicamAngles(project, 't1', 'mc1')?.map(angle => angle.name)).toEqual(['Cam A', 'Cam B']);
    expect([multicamAngles(project, 't1', 'c1'), multicamAngles(project, 't9', 'mc1'), multicamAngles(project, 't1', 'c9')]).toEqual([null, null, null]);
  });

  it('take a model as there where it is installed or imported, and name the models that SmartSwitch reads with', () => {
    const listed = { models: [model('dfine_n', 'installed'), model('pose_full', 'missing'), model('yamnet', 'imported'), model('vittrack', 'corrupt')] };
    expect([...presentModels(listed as unknown as Parameters<typeof presentModels>[0])]).toEqual(['dfine_n', 'yamnet']);
    expect([...presentModels(null), ...presentModels({})]).toEqual([]);
    expect([switchModels(false), switchModels(true)]).toEqual([['silero_vad', 'blazeface_full', 'face_mesh'], ['silero_vad']]);
  });
});

// --- The beats of a clip, and their lines.

/** A clip of sound of the interview, cut 0.5 s into it. */
const sound = (id: string, start: number, fields: Partial<Clip> = {}) => clip(id, start, 50, { source: { kind: 'media', media: 'm1', in: { ticks: 1, scale: 2 } }, ...fields });
const soundTimeline = (clips: Clip[]): Timeline => ({ ...main(), tracks: [track('A1', 'audio', clips)] });
const frames = (beats: readonly ClipBeat[]) => beats.map(beat => [beat.frame, beat.down]);

describe('the beats of a clip of sound', () => {
  it('lie on the frames of a clip that plays its media forward from its cut, each on the nearest edge of a frame', () => {
    expect(frames(clipBeats(sound('a1', 100), RATE, BEATS))).toEqual([[100, false], [113, false], [125, false], [138, true]]);
  });

  it('come later first on a clip that plays backward, and are spread by the speed of a clip, what it does not play left out', () => {
    expect(frames(clipBeats(sound('a1', 100, { reverse: true }), RATE, BEATS))).toEqual([[113, true], [125, false], [138, false]]);
    const fast = clip('a1', 0, 10, { speed: { num: 2, den: 1 } });
    expect(frames(clipBeats(fast, RATE, BEATS))).toEqual([[0, true], [6, false]]);
  });

  it('are heard twice on a clip whose speed points play them forward and back, and on no clip of no media', () => {
    const there = clip('a1', 0, 40, { retime: { points: [{ frame: 0, speed: { num: 1, den: 1 } }, { frame: 20, speed: { num: -1, den: 1 } }] } });
    expect(clipBeats(there, RATE, { beats_us: [400_000], downbeats: [], bpm: 120, meter: 0 }).map(beat => beat.frame)).toEqual([10, 30]);
    expect(clipBeats(clip('t', 0, 40, { source: { kind: 'color', color: '#000000' } }), RATE, BEATS)).toEqual([]);
  });

  it('are drawn all where they are a few pixels apart, on their downbeats alone where closer, and not at all where closer still', () => {
    const every = Array.from({ length: 16 }, (_, at): ClipBeat => ({ frame: at * 10, down: at % 4 === 0 }));
    expect([densityOf(every, 0.4), densityOf(every, 0.39), densityOf(every, 0.09)]).toEqual(['all', 'downbeats', 'none']);
    expect(densityOf(every.filter(beat => !beat.down), 0.39)).toBe('none');
    expect([densityOf([], 4), densityOf(every, 0)]).toEqual(['none', 'none']);
    expect(beatsShown(every, 'downbeats').map(beat => beat.frame)).toEqual([0, 40, 80, 120]);
    expect([beatsShown(every, 'all'), beatsShown(every, 'none')]).toEqual([every, []]);
  });

  it('are put among the other frames to snap to in their order, each once', () => {
    expect(withBeats([0, 10, 25, 40], [5, 10, 30, 50])).toEqual([0, 5, 10, 25, 30, 40, 50]);
    expect(withBeats([], [3])).toEqual([3]);
  });
});

describe('the beat lines on a clip of sound', () => {
  it('ask media.beats once for the media, draw a line at each beat and a stronger one at each downbeat, and are targets of snapping while drawn', async () => {
    const { bridge, call } = bridgeOf(method => (method === 'media.beats' ? BEATS : {}));
    const a1 = sound('a1', 100);
    const a2 = sound('a2', 150);
    const lines = (first: Clip, second: Clip) => <>
      <BeatLines clip={first} media={beaten} pixelsPerFrame={4} rate={RATE} bridge={bridge} session={1} />
      <BeatLines clip={second} media={beaten} pixelsPerFrame={4} rate={RATE} bridge={bridge} session={1} />
    </>;
    const view = render(lines(a1, a2));
    await settle();
    expect(sentOf(call, 'media.beats')).toEqual([{ media: 'm1' }]);
    expect(call.mock.calls.find(([method]) => method === 'media.beats')?.[2]).toEqual({ expectedSession: 1 });
    const drawn = [...document.querySelectorAll<SVGSVGElement>('[data-test="beat-lines"]')];
    expect(drawn.map(each => ['data-clip', 'viewBox', 'data-beats'].map(name => each.getAttribute(name))))
      .toEqual([['a1', '0 0 50 1', '4'], ['a2', '0 0 50 1', '4']]);
    expect([drawn[0].querySelector('.timeline-beat')?.getAttribute('d'), drawn[0].querySelector('.timeline-downbeat')?.getAttribute('d')])
      .toEqual(['M0 0V1M13 0V1M25 0V1', 'M38 0V1']);
    // What is dragged snaps to the lines, but to none of its own; the lines of a clip that moved since they were drawn are no target.
    const timeline = soundTimeline([a1, a2]);
    expect(snapCandidates(timeline, [], 0, NO_MARKS)).toEqual([0, 100, 113, 125, 138, 150, 163, 175, 188, 200]);
    expect(snapCandidates(timeline, ['a1'], 0, NO_MARKS)).toEqual([0, 150, 163, 175, 188, 200]);
    expect(snapCandidates(soundTimeline([{ ...a1, start: 90 }, a2]), [], 0, NO_MARKS)).toEqual([0, 90, 140, 150, 163, 175, 188, 200]);
    // Drawn no more, they are no targets.
    view.unmount();
    expect(snapCandidates(timeline, [], 0, NO_MARKS)).toEqual([0, 100, 150, 200]);
  });

  it('show only the downbeats where the beats lie too close at a zoom, and nothing where the engine has no beats of the media', async () => {
    const { bridge } = bridgeOf(method => (method === 'media.beats' ? BEATS : {}));
    const view = render(<BeatLines clip={sound('a1', 100)} media={beaten} pixelsPerFrame={0.1} rate={RATE} bridge={bridge} session={1} />);
    await settle();
    expect(one('beat-lines').getAttribute('data-beats')).toBe('1');
    expect(one('beat-lines').querySelector('.timeline-beat')).toBeNull();
    view.unmount();
    forgetBeats();
    const refusing = bridgeOf(method => (method === 'media.beats' ? new Error('no_beats') : {}));
    render(<BeatLines clip={sound('a1', 100)} media={beaten} pixelsPerFrame={4} rate={RATE} bridge={refusing.bridge} session={1} />);
    await settle();
    expect(none('beat-lines')).toBe(true);
    expect(sentOf(refusing.call, 'media.beats')).toHaveLength(1);
  });
});

// --- Where the picture of a clip lies, and the Reference Point box.

const SHAPE = { width: 1920, height: 1080, rate: RATE };
const placed = (target: Clip, pictures: readonly Media[] = [media]) => pictureAt(target, SHAPE, pictures, target.start)!;

describe('where the upright picture of a clip lies on its timeline', () => {
  it('is fitted as the compositor fits it, and a share is put where the transform of the clip moves it, and taken back', () => {
    expect([fit([1920, 1080], [1920, 1080]), fit([1080, 1920], [1920, 1080]), fit([1920, 1080], [1080, 1920])]).toEqual([[1920, 1080], [1080, 607.5], [607.5, 1080]]);
    const moved = placed(clip('c1', 0, 50, { transform: { x: 0.25, y: 0, scale: 2, rotation: 0, opacity: 1 } }));
    expect([nearAll(shareToCanvas(moved, [0.5, 0.5])), nearAll(shareToCanvas(moved, [0, 0]))]).toEqual([[1440, 540], [-480, -540]]);
    expect(nearAll(canvasToShare(moved, [1440, 540]))).toEqual([0.5, 0.5]);
  });

  it('is turned clockwise about its middle, and held upright as its media is turned', () => {
    const turned = placed(clip('c1', 0, 50, { transform: { x: 0, y: 0, scale: 1, rotation: 90, opacity: 1 } }));
    expect(nearAll(shareToCanvas(turned, [0, 0]))).toEqual([1500, -420]);
    expect(nearAll(canvasToShare(turned, [1500, -420]))).toEqual([0, 0]);
    const phone: Media = { ...media, facts: { ...media.facts, video: { ...media.facts.video!, rotation: 90 } } };
    expect([uprightSize(media), uprightSize(phone), uprightSize({ ...media, facts: { ...media.facts, video: null } })]).toEqual([[1920, 1080], [1080, 1920], null]);
    const standing = placed(clip('c1', 0, 50), [phone]);
    expect([standing.frame, nearAll(shareToCanvas(standing, [0, 0]))]).toEqual([[607.5, 1080], [656.25, 0]]);
  });

  it('is of the shape of a timeline only where reframing it would move nothing', () => {
    expect([hasTimelineShape([1920, 1080], [3840, 2160]), hasTimelineShape([1080, 1920], [1920, 1080]), hasTimelineShape([1920, 1080], [1440, 1080])])
      .toEqual([true, false, false]);
  });
});

describe('the Reference Point box', () => {
  it('moves a corner with the pointer, the opposite one staying, held within the picture and no smaller than its least side', () => {
    expect(draggedBox([0.25, 0.25, 0.5, 0.5], 'bottom_right', [0.75, 0.75], [0.875, 0.5])).toEqual([0.25, 0.25, 0.625, 0.25]);
    // Past the corner that stays, the box turns about it; beyond the picture it is held at its edge.
    expect(draggedBox([0.25, 0.25, 0.5, 0.5], 'bottom_right', [0.75, 0.75], [0.125, 0.125])).toEqual([0.125, 0.125, 0.125, 0.125]);
    expect(draggedBox([0.25, 0.25, 0.5, 0.5], 'top_left', [0.25, 0.25], [-0.5, 2])).toEqual([0, 0.75, 0.75, 0.25]);
    expect(nearAll(draggedBox(FIRST_BOX, 'top_right', [0.75, 0.25], [0.25, 0.75]))).toEqual([0.25, 0.75, LEAST_SIDE, LEAST_SIDE]);
  });

  it('moves whole from its inside, kept within the picture, and is drawn anew from the picture beside it', () => {
    expect(draggedBox(FIRST_BOX, 'inside', [0.5, 0.5], [0.625, 0.375])).toEqual([0.375, 0.125, 0.5, 0.5]);
    expect(draggedBox(FIRST_BOX, 'inside', [0.5, 0.5], [2, 2])).toEqual([0.5, 0.5, 0.5, 0.5]);
    expect(draggedBox(FIRST_BOX, 'outside', [0.875, 0.125], [0.625, 0.375])).toEqual([0.625, 0.125, 0.25, 0.25]);
  });

  it('is pressed at a corner within reach, else at its inside, else beside it, and is drawn through its corners', () => {
    const place = placed(clip('c1', 0, 50));
    expect([gripAt(place, FIRST_BOX, [1450, 815], 16), gripAt(place, FIRST_BOX, [960, 540], 16), gripAt(place, FIRST_BOX, [100, 100], 16)])
      .toEqual(['bottom_right', 'inside', 'outside']);
    expect(boxOverlay(place, FIRST_BOX, 'top_left')).toEqual({
      canvas: [1920, 1080], lines: [[[480, 270], [1440, 270], [1440, 810], [480, 810], [480, 270]]],
      dots: [{ kind: 'key', at: [[1440, 270], [1440, 810], [480, 810]] }, { kind: 'active', at: [[480, 270]] }],
    });
  });
});

// --- The box on the timeline viewer of the Edit page.

type BoxProps = Parameters<typeof useReframeBox>[0];
function BoxViewer(props: BoxProps) {
  const view = useReframeBox(props);
  return <p data-test="box-view">{view}</p>;
}
/** The overlay of a box on the timeline of the tests, its picture not moved. */
const overlayOf = (box: ShareRect) => boxOverlay(placed(clip('c1', 0, 50)), box);

function mountViewer(given: Partial<BoxProps> = {}) {
  const { bridge, call, tell } = bridgeOf(() => ({}));
  const onFocus = vi.fn();
  let props: BoxProps = {
    bridge, session: 1, native: true, loaded: true, covered: false, timeline: main(), media: [media, still], frame: 15, playing: false, onFocus, ...given,
  };
  const view = render(<BoxViewer {...props} />);
  let event = 0;
  /** What the pointer does on the picture, at a place of the timeline: the view shows it half as large. */
  const pointer = (kind: ViewPointer['kind'], x: number, y: number) => {
    const told: ViewPointer = {
      monitor: 'timeline', instance: 1, event: ++event,
      presentation: { serial: 1, tag: 1, map: { surface: [960, 540], picture: [1920, 1080], dest: [0, 0, 960, 540] } },
      snapshot: { revision: 7, timeline: 't1', frame: 15, canvas: [1920, 1080], ready: true, editable: true, comparison: 'off' },
      kind, button: kind === 'down' || kind === 'up' ? 'left' : null, buttons: kind === 'up' ? [] : ['left'], x, y, inside: true,
      window: { x: Math.round(x / 2), y: Math.round(y / 2) }, shift: false, ctrl: false, alt: false,
    };
    tell({ kind: 'notification', session: 1, method: 'view.pointer', params: told });
  };
  const update = (change: Partial<BoxProps>) => { props = { ...props, ...change }; view.rerender(<BoxViewer {...props} />); };
  const sent = (method: string) => sentOf(call, method);
  const overlays = () => sent('view.overlay').map(params => (params as { overlay: ViewOverlay | null }).overlay);
  return { ...view, call, onFocus, pointer, update, sent, overlays };
}

describe('the Reference Point box on the timeline viewer', () => {
  it('is drawn while the section shows it and the playhead is on its clip, the view taking the pointer, and placed on the picture shown', async () => {
    act(() => { setReframeBox({ ...KEY, box: FIRST_BOX, frame: null, shown: true }); });
    const h = mountViewer();
    await settle();
    expect(h.overlays()).toEqual([{
      canvas: [1920, 1080], lines: [[[480, 270], [1440, 270], [1440, 810], [480, 810], [480, 270]]],
      dots: [{ kind: 'key', at: [[480, 270], [1440, 270], [1440, 810], [480, 810]] }],
    }]);
    expect(h.sent('view.pointer')).toEqual([{ monitor: 'timeline', on: true, cursor: 'crosshair' }]);
    expect(h.call.mock.calls.every(([, , context]) => context?.expectedSession === 1)).toBe(true);
    expect(reframeBoxState()).toEqual({ box: { ...KEY, box: FIRST_BOX, frame: 55, shown: true }, view: 'shown', viewers: 1 });
    expect(one('box-view').textContent).toBe('shown');
    h.unmount();
    expect([reframeBoxState().view, reframeBoxState().viewers]).toEqual(['hidden', 0]);
  });

  it('is moved whole from its inside, told to the engine at each move and kept once the button is let go, and Escape takes a drag back', async () => {
    act(() => { setReframeBox({ ...KEY, box: FIRST_BOX, frame: 50, shown: true }); });
    const h = mountViewer();
    await settle();
    h.pointer('down', 960, 540);
    expect(h.onFocus).toHaveBeenCalledWith('timeline');
    h.pointer('move', 1200, 540);
    expect(h.overlays().at(-1)).toEqual(overlayOf([0.375, 0.25, 0.5, 0.5]));
    // Nothing of the page's box changes until the button is let go.
    expect(reframeBoxState().box?.box).toEqual(FIRST_BOX);
    h.pointer('up', 1200, 540);
    await settle();
    expect(reframeBoxState().box).toEqual({ ...KEY, box: [0.375, 0.25, 0.5, 0.5], frame: 55, shown: true });
    // Its bottom right corner, dragged: the box is larger, that corner drawn as the one dragged; Escape puts the box back, and
    // letting go keeps nothing.
    h.pointer('down', 1680, 810);
    h.pointer('move', 1800, 900);
    expect(nearOverlay(h.overlays().at(-1)!).dots).toEqual([
      { kind: 'key', at: [[720, 270], [1800, 270], [720, 900]] }, { kind: 'active', at: [[1800, 900]] },
    ]);
    fireEvent.keyDown(document.body, { key: 'Escape' });
    expect(h.overlays().at(-1)).toEqual(overlayOf([0.375, 0.25, 0.5, 0.5]));
    h.pointer('up', 1800, 900);
    await settle();
    expect(reframeBoxState().box?.box).toEqual([0.375, 0.25, 0.5, 0.5]);
  });

  it('is not drawn while the motion path covers the viewer, while the timeline plays, off its clip or without the timeline, and says why', async () => {
    act(() => { setReframeBox({ ...KEY, box: FIRST_BOX, frame: 50, shown: true }); });
    const h = mountViewer();
    await settle();
    const cases: [Partial<BoxProps>, BoxView][] = [[{ covered: true }, 'covered'], [{ playing: true }, 'playing'], [{ frame: 40 }, 'off_clip'], [{ loaded: false }, 'hidden']];
    for (const [change, view] of cases) {
      h.update(change);
      await settle();
      expect(reframeBoxState().view, view).toBe(view);
      expect(h.overlays().at(-1), view).toBeNull();
      expect(h.sent('view.pointer').at(-1), view).toEqual({ monitor: 'timeline', on: false });
      h.update({ covered: false, playing: false, frame: 15, loaded: true });
      await settle();
      expect([reframeBoxState().view, h.overlays().at(-1)], view).toEqual(['shown', overlayOf(FIRST_BOX)]);
    }
    // Put away by the target of the section, it is drawn no more.
    act(() => { changeReframeBox(KEY, { shown: false }); });
    await settle();
    expect([h.overlays().at(-1), reframeBoxState().view]).toEqual([null, 'hidden']);
  });
});

// --- Smart Reframe in the Inspector.

function section(ctx: AiContext, target: Clip = interview, shown: Timeline = upright()) {
  return <AiContextOf.Provider value={ctx}>
    <SmartReframe bridge={ctx.bridge} session={1} revision={7} project={ctx.project} timeline={shown} clip={target} onApply={async () => true}
      onProblem={() => {}} />
  </AiContextOf.Provider>;
}

describe('Smart Reframe in the Inspector', () => {
  it('asks the job reframe of its clip with Auto, and says so where none of the models that find the subject is installed', async () => {
    const { ctx, asked } = contextOf(projectOf(upright()), [], [model('pose_full', 'missing')]);
    render(section(ctx));
    await settle();
    expect(one('smart-reframe').dataset.clip).toBe('c1');
    expect(one('smart-reframe-models').textContent).toContain('None of the models that find the subject is installed.');
    fireEvent.click(one('smart-reframe-download'));
    expect(ctx.openSettings).toHaveBeenCalledWith('ai', 'dfine_n');
    fireEvent.click(one('smart-reframe-run'));
    await settle();
    expect(asked).toEqual([{ kind: 'reframe', timeline: 't1', clips: ['c1'], object: { auto: {} } }]);
  });

  it('asks it with the box and its source frame with Reference Point, the box shown on the viewer at once and put away by the target', async () => {
    viewerGone = addBoxViewer();
    const { ctx, asked } = contextOf(projectOf(upright()));
    const view = render(section(ctx));
    await settle();
    expect(none('smart-reframe-models')).toBe(true);
    fireEvent.change(one<HTMLSelectElement>('smart-reframe-object'), { target: { value: 'reference' } });
    expect(reframeBoxState().box).toEqual({ ...KEY, box: FIRST_BOX, frame: null, shown: true });
    expect(one('smart-reframe-box').textContent).toBe('The timeline viewer cannot show the box now.');
    act(() => { tellBoxView('shown'); });
    expect(one('smart-reframe-box').textContent).toBe('Drag the box around the subject on the viewer, then choose Reframe.');
    // Placed on no picture, it is asked at the first picture that the clip shows.
    fireEvent.click(one('smart-reframe-run'));
    await settle();
    fireEvent.click(one('smart-reframe-target'));
    expect([one('smart-reframe-target').getAttribute('aria-pressed'), reframeBoxState().box?.shown]).toEqual(['false', false]);
    expect(one('smart-reframe-box').textContent).toBe('Show the box on the viewer to place it around the subject.');
    act(() => { changeReframeBox(KEY, { box: [0.375, 0.25, 0.5, 0.5], frame: 60, shown: true }); });
    fireEvent.click(one('smart-reframe-run'));
    await settle();
    expect(asked).toEqual([
      { kind: 'reframe', timeline: 't1', clips: ['c1'], object: { box: FIRST_BOX, frame: 50 } },
      { kind: 'reframe', timeline: 't1', clips: ['c1'], object: { box: [0.375, 0.25, 0.5, 0.5], frame: 60 } },
    ]);
    // Back to Auto the box goes; so it does once the section leaves the clip.
    fireEvent.change(one<HTMLSelectElement>('smart-reframe-object'), { target: { value: 'auto' } });
    expect(reframeBoxState().box).toBeNull();
    fireEvent.change(one<HTMLSelectElement>('smart-reframe-object'), { target: { value: 'reference' } });
    expect(reframeBoxState().box?.clip).toBe('c1');
    view.unmount();
    expect(reframeBoxState().box).toBeNull();
  });

  it('offers Auto alone without a viewer, and says what a clip of the timeline\'s shape, of a still or with its job failed cannot do', async () => {
    const failed = jobOf({ job: 'vj1', kind: 'reframe', subject: { timeline: 't1' }, state: 'ended', outcome: 'failed', reason: 'no_media' });
    const { ctx } = contextOf(projectOf(main()), [failed]);
    const view = render(section(ctx, interview, main()));
    await settle();
    expect(document.querySelector<HTMLOptionElement>('[data-test="smart-reframe-object"] option[value="reference"]')?.disabled).toBe(true);
    expect(one('smart-reframe-whole')).toBeTruthy();
    expect(one<HTMLButtonElement>('smart-reframe-run').disabled).toBe(true);
    view.rerender(section(ctx, poster, upright()));
    expect(one('smart-reframe-unusable').textContent).toBe('Smart Reframe works on video clips.');
    view.rerender(section(ctx, interview, upright()));
    fireEvent.click(one('smart-reframe-run'));
    await settle();
    expect(one('smart-reframe-failed').textContent).toBe('There is no media to work on.');
    view.rerender(section(withJobs(ctx, [{ ...failed, outcome: 'done', reason: undefined, result: { clips: [] } }]), interview, upright()));
    expect(one('smart-reframe-left').textContent).toBe('This clip has the shape of the timeline already, so it was left as it is.');
  });
});

// --- The dialog of Multicam SmartSwitch.

describe('the dialog of Multicam SmartSwitch', () => {
  it('asks smart_switch of its clip with the settings of the dialog, each held within what the engine takes', async () => {
    const { ctx, asked } = contextOf();
    render(<SmartSwitchDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clip="mc1" />);
    await settle();
    expect(one('smart-switch-dialog').dataset.clip).toBe('mc1');
    expect([...document.querySelectorAll('[data-field="wide"] label')].map(each => each.textContent)).toEqual(['Cam A', 'Cam B']);
    expect(none('smart-switch-models')).toBe(true);
    fireEvent.change(one('smart-switch-min-edit'), { target: { value: '3.5' } });
    fireEvent.change(one('smart-switch-delay'), { target: { value: '20' } });
    fireEvent.click(one('smart-switch-auto-wide'));
    fireEvent.click(one('smart-switch-wide-1'));
    fireEvent.change(one('smart-switch-frequency'), { target: { value: 'high' } });
    fireEvent.click(one('smart-switch-ends'));
    fireEvent.change(one('smart-switch-switch'), { target: { value: 'both' } });
    fireEvent.click(one('smart-switch-fast'));
    fireEvent.click(one('smart-switch-analyze'));
    await settle();
    expect(asked).toEqual([{ kind: 'smart_switch', timeline: 't1', clip: 'mc1', settings: {
      min_edit_s: 3.5, delay_s: 10, auto_wide: false, wide: [1], wide_frequency: 'high', wide_at_ends: false, wide_in_silence: true, switch: 'both', fast: true,
    } }]);
  });

  it('says that models are missing, shows how its job goes, says why it failed, and closes once it is done', async () => {
    const running = jobOf({});
    const { ctx } = contextOf(projectOf(), [running], [model('silero_vad', 'installed')]);
    const onClose = vi.fn();
    const view = render(<SmartSwitchDialog ctx={ctx} onClose={onClose} timeline="t1" clip="mc1" />);
    await settle();
    expect(one('smart-switch-models').textContent).toContain('Some of the models that this needs are not installed.');
    // The analysis of the sound alone needs only the model of speech, which is there.
    fireEvent.click(one('smart-switch-fast'));
    expect(none('smart-switch-models')).toBe(true);
    fireEvent.click(one('smart-switch-fast'));
    fireEvent.click(one('smart-switch-download'));
    expect(ctx.openSettings).toHaveBeenCalledWith('ai', 'blazeface_full');
    fireEvent.click(one('smart-switch-analyze'));
    await settle();
    expect(one('smart-switch-progress').textContent).toContain('Running the model');
    expect(one<HTMLButtonElement>('smart-switch-analyze').disabled).toBe(true);
    fireEvent.click(one('smart-switch-cancel'));
    expect(ctx.jobs.cancel).toHaveBeenCalledWith('vj1');
    view.rerender(<SmartSwitchDialog ctx={withJobs(ctx, [{ ...running, state: 'ended', outcome: 'failed', reason: 'model' }])} onClose={onClose} timeline="t1" clip="mc1" />);
    expect(one('smart-switch-failed').textContent).toBe('A model that this needs is not installed.');
    expect(onClose).not.toHaveBeenCalled();
    view.rerender(<SmartSwitchDialog ctx={withJobs(ctx, [{ ...running, state: 'ended', outcome: 'done', share: 1 }])} onClose={onClose} timeline="t1" clip="mc1" />);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('asks nothing of a clip that is of no multicam clip', async () => {
    const { ctx, asked } = contextOf();
    render(<SmartSwitchDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clip="c1" />);
    await settle();
    expect(one('smart-switch-none').textContent).toBe('Choose a clip of a multicam clip on the timeline.');
    expect(one<HTMLButtonElement>('smart-switch-analyze').disabled).toBe(true);
    fireEvent.click(one('smart-switch-analyze'));
    await settle();
    expect(asked).toEqual([]);
  });
});
