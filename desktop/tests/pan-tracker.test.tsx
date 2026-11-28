// @vitest-environment jsdom
/**
 * Audio Panning to Video on the viewer of the Fairlight page (spec of the video AI round, §14.7, §17.1; PROTOCOL.md, "Audio Panning to
 * Video"): what the Tracker Controls work out without the page (the pans of a place, the sample of a frame, the operations of a point
 * written by hand, the job of Auto, the marks of the Tracker Object, what is said as a job ends), and the controls themselves on a bridge
 * of the tests: the Tracker Object drawn and dragged on the picture through the pointer of the view, `audio_pan` asked with its place in
 * shares, points written at the playhead in Manual, and what is said where nothing can be done. None of these has been run yet.
 *
 * No bound below is a guess: every number that a test expects is one that it gave (a place three quarters of the way across is a pan of
 * 0.5; frame 10 of 25 frames a second starts at sample 19 200 of 48 kHz).
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  panAiHintsEn, panAiHintsJa, panAiHintsZh, panAiLabelsEn, panAiLabelsJa, panAiLabelsZh,
} from '../src/messages/panAi';
import type { AiContext } from '../src/studio/ai/context';
import type { VideoJob, VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import type { ClipTrack, EngineEvent, Lane, Project, Timeline, ViewPointer } from '../src/studio/engine';
import {
  ACROSS, FRONT_BACK, PanTracker, endingOf, manualOps, panAcross, panFrontBack, panJob, pointOp, sampleOfFrame, shownPan, soundTrackOf,
  trackerOverlay,
} from '../src/studio/fairlight/ai/PanTracker';
import type { VideoJobFinished } from '../src/studio/videoAiEngine';
import { likeABrowser } from './mounted';
import { media, timeline as fixture } from './timeline-fixture';

beforeEach(() => { likeABrowser(); localStorage.clear(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let turn = 0; turn < 20; turn++) await Promise.resolve(); });

/** The one element of a `data-test`, or a failure where there is none or more. */
const one = (name: string): HTMLElement => {
  const found = [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const none = (name: string) => document.querySelector(`[data-test="${name}"]`) === null;
const button = (name: string) => one(name) as HTMLButtonElement;

// --- A project: a timeline of 1920 × 1080 at 25 frames a second and 48 kHz, its track of picture and a track of sound `a1`.

/** The track of sound `a1`, with the lanes given. */
const soundTrack = (lanes?: ClipTrack['lanes'], fields: Partial<ClipTrack> = {}): ClipTrack => ({
  id: 'a1', kind: 'audio', name: 'A1', enabled: true, locked: false, clips: [], transitions: [], ...(lanes === undefined ? {} : { lanes }), ...fields,
});
/** The timeline of the fixture with `track` beside its track of picture. */
const timelineWith = (track: ClipTrack): Timeline => ({ ...fixture(), tracks: [...fixture().tracks, track] });
const projectOf = (timeline: Timeline): Project => ({ schema: 6, next_id: 10, bins: [], groups: [], media: [media], timelines: [timeline] });
/** A lane of `pan.x` of points at the samples given, of 48 kHz. */
const laneOf = (points: [ticks: number, value: number][]): Lane => ({
  points: points.map(([ticks, value]) => ({ at: { ticks, scale: 48000 }, value })), kind: 'continuous', scale: 'linear',
});

/** A video job of Audio Panning to Video of `t1`, running as the studio follows it. */
const panning = (id: string, share: number): VideoJob => ({
  job: id, kind: 'audio_pan', subject: { timeline: 't1' }, lane: 'cpu', state: 'running', stage: 'tracking', share, own: false,
  outcome: null, cancelling: false,
});

/**
 * The AI context of the studio on a bridge of the tests', which takes every transaction and every call, with the jobs `jobs`, and
 * which tells what the tests tell it (`tell`) to whoever hears its events; and what ends a job (`finish`) to whoever hears the ends.
 */
function contextOf(project: Project, jobs: VideoJob[] = []) {
  const heard = new Set<(event: EngineEvent) => void>();
  const ends = new Set<(finished: VideoJobFinished) => void>();
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>, _context?: unknown) => {
    if (method === 'transaction.apply') return { ok: true as const, result: { revision: 8, done: [], next_id: 10 } };
    if (method === 'view.overlay') return { ok: true as const, result: { monitor: 'timeline', lines: 0, dots: 0 } };
    return { ok: true as const, result: {} };
  });
  const ask = vi.fn(async (_job: unknown, _revision?: number) => 'vj1');
  const cancel = vi.fn();
  const handle: VideoJobsHandle = {
    jobs, ask, cancel, dismiss: vi.fn(), of: () => [],
    onFinished: (listener) => { ends.add(listener); return () => { ends.delete(listener); }; },
  };
  const ctx: AiContext = {
    bridge: {
      call, onEvent: (listener: (event: EngineEvent) => void) => { heard.add(listener); return () => { heard.delete(listener); }; },
    } as unknown as AiContext['bridge'],
    session: 1, revision: 7, project, onProblem: vi.fn(), openWindow: vi.fn(), openSettings: vi.fn(), jobs: handle,
  };
  const tell = (event: EngineEvent) => act(() => { for (const listener of [...heard]) listener(event); });
  const finish = (finished: VideoJobFinished) => act(() => { for (const listener of [...ends]) listener(finished); });
  return { ctx, call, ask, cancel, tell, finish };
}

/** The params of each call of `method` through the bridge. */
const calls = (call: { mock: { calls: unknown[][] } }, method: string) =>
  call.mock.calls.filter(([name]) => name === method).map(([, params]) => params as Record<string, unknown>);

/** What the view tells of the pointer on the picture of the timeline: a press, a move or a release of the left button at `(x, y)`. */
const pointer = (kind: 'down' | 'move' | 'up', x: number, y: number, fields: Partial<ViewPointer> = {}): EngineEvent => ({
  kind: 'notification', session: 1, method: 'view.pointer',
  params: {
    monitor: 'timeline', kind, button: kind === 'move' ? null : 'left', buttons: kind === 'up' ? [] : ['left'], x, y, inside: true,
    window: { x: 0, y: 0 }, shift: false, ctrl: false, alt: false, ...fields,
  } satisfies ViewPointer,
});
/** The Tracker Object pressed at `from` (pixels of the picture), dragged to `to` and let go of there. */
const drag = async (tell: (event: EngineEvent) => void, from: [number, number], to: [number, number]) => {
  tell(pointer('down', ...from));
  tell(pointer('move', ...to));
  tell(pointer('up', ...to));
  await settle();
};

describe('Audio Panning to Video worked out without the page', () => {
  it('makes a place across the pan across and a place down the pan from back to front, the top of the picture the front', () => {
    expect([panAcross(0), panAcross(0.5), panAcross(0.75), panAcross(1)]).toEqual([-1, 0, 0.5, 1]);
    // A place beyond the picture pans no further than its edge.
    expect([panAcross(-0.2), panAcross(1.3), panAcross(Number.NaN)]).toEqual([-1, 1, 0]);
    expect([panFrontBack(0), panFrontBack(0.25), panFrontBack(0.5), panFrontBack(1)]).toEqual([1, 0.5, 0, -1]);
    expect([shownPan(0.5), shownPan(-0.426), shownPan(-0.001), shownPan(1)]).toEqual(['50', '-43', '0', '100']);
  });

  it('puts a point at the sample where its frame starts, of the scale of the lane, rounded down', () => {
    expect(sampleOfFrame(10, { num: 25, den: 1 }, 48000)).toBe(19200);
    expect(sampleOfFrame(1, { num: 30000, den: 1001 }, 48000)).toBe(1601);
    expect(sampleOfFrame(10, { num: 25, den: 1 }, 44100)).toBe(17640);
  });

  it('sets a lane of one point where the track has none, and else splices the point among the others, in place of one at its time', () => {
    const bare = timelineWith(soundTrack());
    const track = soundTrackOf(bare, 'a1')!;
    expect(pointOp(bare, track, ACROSS, 10, 0.5)).toEqual({
      op: 'set_lane', timeline: 't1', of: { track: 'a1' }, path: 'pan.x',
      lane: { points: [{ at: { ticks: 19200, scale: 48000 }, value: 0.5 }], kind: 'continuous', scale: 'linear' },
    });
    const laned = timelineWith(soundTrack({ 'pan.x': laneOf([[0, -1], [38400, 1]]) }));
    const withLane = soundTrackOf(laned, 'a1')!;
    const splice = (frame: number) => {
      const op = pointOp(laned, withLane, ACROSS, frame, 0.25);
      if (op.op !== 'splice_lane') throw new Error(`not a splice: ${op.op}`);
      return [op.at, op.remove, op.points[0].at.ticks];
    };
    // Between the two, before them both at the time of the first, at the time of the second, after both.
    expect(splice(10)).toEqual([1, 0, 19200]);
    expect(splice(0)).toEqual([0, 1, 0]);
    expect(splice(20)).toEqual([1, 1, 38400]);
    expect(splice(30)).toEqual([2, 0, 57600]);
    // A lane of another scale keeps its own.
    const other = timelineWith(soundTrack({ 'pan.y': { points: [{ at: { ticks: 0, scale: 44100 }, value: 0 }] } }));
    const op = pointOp(other, soundTrackOf(other, 'a1')!, FRONT_BACK, 10, -0.5);
    expect(op).toEqual({ op: 'splice_lane', timeline: 't1', of: { track: 'a1' }, path: 'pan.y', at: 1, remove: 0,
      points: [{ at: { ticks: 17640, scale: 44100 }, value: -0.5 }] });
    // A track of picture is no track of sound.
    expect(soundTrackOf(laned, 'v1')).toBeNull();
    expect(soundTrackOf(laned, null)).toBeNull();
  });

  it('writes in Manual a point of pan.x where L–R is on and of pan.y where F–B is', () => {
    const shown = timelineWith(soundTrack());
    const track = soundTrackOf(shown, 'a1')!;
    const ops = manualOps(shown, track, 10, [0.75, 0.25], { across: true, frontBack: true });
    expect(ops.map(op => (op.op === 'set_lane' ? [op.path, op.lane?.points[0].value] : null))).toEqual([['pan.x', 0.5], ['pan.y', 0.5]]);
    expect(manualOps(shown, track, 10, [0.75, 0.25], { across: false, frontBack: true }).length).toBe(1);
    expect(manualOps(shown, track, 10, [0.75, 0.25], { across: false, frontBack: false })).toEqual([]);
  });

  it('asks audio_pan of the track over In to Out with the place of the Tracker Object in shares and Left–Right alone', () => {
    expect(panJob('t1', 'a1', [10, 60], [0.75, 0.25])).toEqual({
      kind: 'audio_pan', timeline: 't1', track: 'a1', from: 10, to: 60, axis: 'x', point: [0.75, 0.25],
    });
  });

  it('draws the Tracker Object as a crosshair, in a box while Auto is on, its middle the place dragged', () => {
    const manual = trackerOverlay(1920, 1080, [0.5, 0.25], false, false);
    expect(manual.canvas).toEqual([1920, 1080]);
    expect(manual.lines).toEqual([[[916.8, 270], [1003.2, 270]], [[960, 226.8], [960, 313.2]]]);
    expect(manual.dots).toEqual([{ kind: 'current', at: [[960, 270]] }]);
    const auto = trackerOverlay(1920, 1080, [0.5, 0.25], true, true);
    expect(auto.lines.length).toBe(3);
    expect(auto.lines[2].length).toBe(5);
    expect(auto.dots).toEqual([{ kind: 'active', at: [[960, 270]] }]);
  });

  it('says that the pan follows the point or where it was lost as a job ends, and why it failed, and nothing of one cancelled', () => {
    const ended = (fields: Partial<VideoJobFinished>): VideoJobFinished => ({
      job: 'vj1', kind: 'audio_pan', subject: { timeline: 't1' }, outcome: 'done', ...fields,
    });
    expect(endingOf(ended({ result: { points: 3 } }))).toEqual({ pan: 'The pan of the track follows the point over the range.' });
    expect(endingOf(ended({ result: { points: 3, lost: 4 } as VideoJobFinished['result'] }))).toEqual({
      pan: 'The point was lost in some frames, where the pan keeps its last place.',
    });
    expect(endingOf(ended({ outcome: 'failed', reason: 'no_range' }))).toEqual({
      pan: 'Mark In and Out on the timeline: Auto tracks the frames between them.',
    });
    expect(endingOf(ended({ outcome: 'failed', reason: 'locked' }))).toEqual({ pan: 'The track is locked.' });
    expect(endingOf(ended({ outcome: 'failed', reason: 'draw' }))).toEqual({ pan: 'A frame of the timeline could not be drawn for the tracker.' });
    expect(endingOf(ended({ outcome: 'failed', reason: 'stale' }))).toEqual({ reason: 'stale' });
    expect(endingOf(ended({ outcome: 'cancelled' }))).toBeNull();
  });
});

describe('the Tracker Controls of the Fairlight viewer', () => {
  it('draw the Tracker Object, take the pointer, and ask audio_pan of the chosen track with the place it was dragged to, in shares', async () => {
    const { ctx, call, ask, tell } = contextOf(projectOf(timelineWith(soundTrack())));
    render(<PanTracker ctx={ctx} timeline="t1" track="a1" frame={10} range={[10, 60]} />);
    await settle();
    expect(calls(call, 'view.pointer')).toContainEqual({ monitor: 'timeline', on: true, cursor: 'crosshair' });
    expect(calls(call, 'view.overlay').at(-1)).toEqual({ monitor: 'timeline', overlay: trackerOverlay(1920, 1080, [0.5, 0.5], true, false) });
    // Pressed on its middle, dragged three quarters of the way across and a quarter down.
    await drag(tell, [960, 540], [1440, 270]);
    expect(calls(call, 'view.overlay').at(-1)).toEqual({ monitor: 'timeline', overlay: trackerOverlay(1920, 1080, [0.75, 0.25], true, false) });
    // Auto writes nothing by hand.
    expect(calls(call, 'transaction.apply')).toEqual([]);
    fireEvent.click(button('pan-tracker-track'));
    await settle();
    expect(ask).toHaveBeenCalledWith(
      { kind: 'audio_pan', timeline: 't1', track: 'a1', from: 10, to: 60, axis: 'x', point: [0.75, 0.25] }, 7,
    );
  });

  it('leave the Tracker Object where it is for a press away from it, and put it where Alt is pressed', async () => {
    const { ctx, call, tell } = contextOf(projectOf(timelineWith(soundTrack())));
    render(<PanTracker ctx={ctx} timeline="t1" track="a1" frame={10} range={[10, 60]} />);
    await settle();
    await drag(tell, [200, 200], [300, 300]);
    expect(calls(call, 'view.overlay').at(-1)).toEqual({ monitor: 'timeline', overlay: trackerOverlay(1920, 1080, [0.5, 0.5], true, false) });
    tell(pointer('down', 480, 810, { alt: true }));
    tell(pointer('up', 480, 810, { alt: true }));
    await settle();
    expect(calls(call, 'view.overlay').at(-1)).toEqual({ monitor: 'timeline', overlay: trackerOverlay(1920, 1080, [0.25, 0.75], true, false) });
  });

  it('put the playhead at In first where it is elsewhere, and ask nothing until it is there', async () => {
    const { ctx, call, ask } = contextOf(projectOf(timelineWith(soundTrack())));
    render(<PanTracker ctx={ctx} timeline="t1" track="a1" frame={30} range={[10, 60]} />);
    await settle();
    fireEvent.click(button('pan-tracker-track'));
    await settle();
    expect(calls(call, 'transport.seek')).toEqual([{ monitor: 'timeline', frame: 10 }]);
    expect(ask).not.toHaveBeenCalled();
    expect(one('pan-tracker-said').textContent).toBe(panAiHintsEn['The playhead is at In now: put the Tracker Object on what it is to follow, then press Track.']);
  });

  it('say why nothing is tracked without In and Out, and why nothing is shown without a track of sound', async () => {
    const { ctx, call } = contextOf(projectOf(timelineWith(soundTrack())));
    const { unmount } = render(<PanTracker ctx={ctx} timeline="t1" track="a1" frame={10} range={null} />);
    await settle();
    expect(button('pan-tracker-track').disabled).toBe(true);
    expect(one('pan-tracker-said').textContent).toBe(panAiHintsEn['Mark In and Out on the timeline: Auto tracks the frames between them.']);
    unmount();
    await settle();
    // Gone, it draws nothing and lets the pointer go.
    expect(calls(call, 'view.overlay').at(-1)).toEqual({ monitor: 'timeline', overlay: null });
    expect(calls(call, 'view.pointer').at(-1)).toEqual({ monitor: 'timeline', on: false });
    const quiet = contextOf(projectOf(timelineWith(soundTrack())));
    render(<PanTracker ctx={quiet.ctx} timeline="t1" track={null} frame={10} range={[10, 60]} />);
    await settle();
    expect(one('pan-tracker-said').textContent).toBe(panAiHintsEn['Choose a track of sound to write its pan.']);
    expect(button('pan-tracker-track').disabled).toBe(true);
    expect(calls(quiet.call, 'view.overlay')).toEqual([]);
    expect(calls(quiet.call, 'view.pointer')).toEqual([]);
  });

  it('turn F–B on only while Auto is off, and write a point of pan.x and of pan.y at the playhead for each move, one transaction a move', async () => {
    const { ctx, call, tell } = contextOf(projectOf(timelineWith(soundTrack())));
    render(<PanTracker ctx={ctx} timeline="t1" track="a1" frame={10} range={null} />);
    await settle();
    expect(button('pan-tracker-fb').disabled).toBe(true);
    fireEvent.click(button('pan-tracker-auto'));
    expect(button('pan-tracker-fb').disabled).toBe(false);
    expect(none('pan-tracker-track')).toBe(true);
    fireEvent.click(button('pan-tracker-fb'));
    expect(button('pan-tracker-fb').getAttribute('aria-pressed')).toBe('true');
    // The Manual Tracker Object is a crosshair alone.
    expect(calls(call, 'view.overlay').at(-1)).toEqual({ monitor: 'timeline', overlay: trackerOverlay(1920, 1080, [0.5, 0.5], false, false) });
    await drag(tell, [960, 540], [480, 270]);
    const sent = calls(call, 'transaction.apply');
    expect(sent.length).toBe(1);
    expect(sent[0].revision).toBe(7);
    expect(sent[0].ops).toEqual([
      { op: 'set_lane', timeline: 't1', of: { track: 'a1' }, path: 'pan.x',
        lane: { points: [{ at: { ticks: 19200, scale: 48000 }, value: -0.5 }], kind: 'continuous', scale: 'linear' } },
      { op: 'set_lane', timeline: 't1', of: { track: 'a1' }, path: 'pan.y',
        lane: { points: [{ at: { ticks: 19200, scale: 48000 }, value: 0.5 }], kind: 'continuous', scale: 'linear' } },
    ]);
    // Another move, another step: with L–R off, Front–Back alone.
    fireEvent.click(button('pan-tracker-lr'));
    await drag(tell, [480, 270], [960, 1080]);
    const again = calls(call, 'transaction.apply');
    expect(again.length).toBe(2);
    expect(again[1].ops).toEqual([
      { op: 'set_lane', timeline: 't1', of: { track: 'a1' }, path: 'pan.y',
        lane: { points: [{ at: { ticks: 19200, scale: 48000 }, value: -1 }], kind: 'continuous', scale: 'linear' } },
    ]);
  });

  it('splice a point written by hand into a lane that the track has, at the playhead', async () => {
    const laned = timelineWith(soundTrack({ 'pan.x': laneOf([[0, -1], [96000, 1]]) }));
    const { ctx, call, tell } = contextOf(projectOf(laned));
    render(<PanTracker ctx={ctx} timeline="t1" track="a1" frame={25} range={null} />);
    await settle();
    fireEvent.click(button('pan-tracker-auto'));
    await drag(tell, [960, 540], [1440, 540]);
    expect(calls(call, 'transaction.apply')[0].ops).toEqual([
      { op: 'splice_lane', timeline: 't1', of: { track: 'a1' }, path: 'pan.x', at: 1, remove: 0,
        points: [{ at: { ticks: 48000, scale: 48000 }, value: 0.5 }] },
    ]);
  });

  it('write nothing while the transport plays, and say to stop it, nor with L–R and F–B both off', async () => {
    const { ctx, call, tell } = contextOf(projectOf(timelineWith(soundTrack())));
    render(<PanTracker ctx={ctx} timeline="t1" track="a1" frame={10} range={null} />);
    await settle();
    fireEvent.click(button('pan-tracker-auto'));
    tell({ kind: 'notification', session: 1, method: 'transport.state', params: { monitor: 'timeline', playing: true } });
    await drag(tell, [960, 540], [480, 270]);
    expect(calls(call, 'transaction.apply')).toEqual([]);
    expect(one('pan-tracker-said').textContent).toBe(panAiHintsEn['Stop the transport to write a point.']);
    tell({ kind: 'notification', session: 1, method: 'transport.state', params: { monitor: 'timeline', playing: false } });
    fireEvent.click(button('pan-tracker-lr'));
    await drag(tell, [480, 270], [960, 540]);
    expect(calls(call, 'transaction.apply')).toEqual([]);
    expect(one('pan-tracker-said').textContent).toBe(panAiHintsEn['Turn L–R or F–B on to write a point.']);
  });

  it('show the place of the Tracker Object as the pans it gives, with Show Tracker Coordinates', async () => {
    const { ctx, tell } = contextOf(projectOf(timelineWith(soundTrack())));
    render(<PanTracker ctx={ctx} timeline="t1" track="a1" frame={10} range={[10, 60]} />);
    await settle();
    expect(none('pan-tracker-coordinates')).toBe(true);
    fireEvent.click(button('pan-tracker-coordinates-toggle'));
    expect(one('pan-tracker-coordinates').textContent).toBe(`${panAiLabelsEn['L–R']} 0 · ${panAiLabelsEn['F–B']} 0`);
    await drag(tell, [960, 540], [1440, 270]);
    expect(one('pan-tracker-coordinates').textContent).toBe(`${panAiLabelsEn['L–R']} 50 · ${panAiLabelsEn['F–B']} 50`);
  });

  it('show how far a job of the timeline has come and stop it, and say how the one that they asked ended', async () => {
    const running = contextOf(projectOf(timelineWith(soundTrack())), [panning('vj3', 0.42)]);
    const { unmount } = render(<PanTracker ctx={running.ctx} timeline="t1" track="a1" frame={10} range={[10, 60]} />);
    await settle();
    expect(none('pan-tracker-track')).toBe(true);
    expect(one('pan-tracker-share').textContent).toBe(`${panAiLabelsEn.Tracking} 42 %`);
    expect(button('pan-tracker-auto').disabled).toBe(true);
    fireEvent.click(button('pan-tracker-stop'));
    expect(running.cancel).toHaveBeenCalledWith('vj3');
    unmount();
    const { ctx, finish } = contextOf(projectOf(timelineWith(soundTrack())));
    render(<PanTracker ctx={ctx} timeline="t1" track="a1" frame={10} range={[10, 60]} />);
    await settle();
    fireEvent.click(button('pan-tracker-track'));
    await settle();
    // The end of another's job says nothing here; that of the one asked here does.
    finish({ job: 'vj9', kind: 'audio_pan', subject: { timeline: 't1' }, outcome: 'done', result: { points: 2 } });
    expect(one('pan-tracker-said').textContent).toBe(panAiHintsEn['Put the Tracker Object on what it is to follow at In, then press Track.']);
    finish({ job: 'vj1', kind: 'audio_pan', subject: { timeline: 't1' }, outcome: 'done', result: { points: 2 } });
    expect(one('pan-tracker-said').textContent).toBe(panAiHintsEn['The pan of the track follows the point over the range.']);
  });
});

describe('the words of Audio Panning to Video', () => {
  it('are in English, Chinese and Japanese, the labels without a full stop and the sentences with one', () => {
    for (const table of [panAiLabelsZh, panAiLabelsJa]) expect(Object.keys(table)).toEqual(Object.keys(panAiLabelsEn));
    for (const table of [panAiHintsZh, panAiHintsJa]) expect(Object.keys(table)).toEqual(Object.keys(panAiHintsEn));
    for (const table of [panAiLabelsEn, panAiLabelsZh, panAiLabelsJa]) expect(Object.values(table).filter(text => /[.。]$/.test(text))).toEqual([]);
    expect(Object.values(panAiHintsEn).filter(text => !text.endsWith('.'))).toEqual([]);
    for (const table of [panAiHintsZh, panAiHintsJa]) expect(Object.values(table).filter(text => !text.endsWith('。'))).toEqual([]);
    // Every word the controls name is there.
    expect(Object.keys(panAiLabelsEn)).toEqual(expect.arrayContaining(['Tracker Controls', 'Auto', 'L–R', 'F–B', 'Track', 'Show Tracker Coordinates']));
  });
});
