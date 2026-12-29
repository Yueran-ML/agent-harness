/**
 * The Tracker Controls of the Fairlight viewer: Audio Panning to Video (Reference Manual 20, pp. 3893, 3900–3903; spec of the video AI
 * round, §14.7, §17.1), where a person or an object followed in the viewer writes the pan automation of the audio track chosen.
 *
 * - **The controls** lie along the lower edge of the viewer, where the page mounts them while Show Tracker Controls of the viewer's
 *   tools menu is on: Auto; L–R and F–B, the pans written (F–B only while Auto is off: Front–Back is written by hand, p. 3902); Track,
 *   in Auto, which gives way to Stop and how far the track has come while it runs; and Show Tracker Coordinates, the Tracker Object's
 *   place as the pans that it gives, from −100 to 100 as the panner shows them.
 * - **The Tracker Object** is drawn on the picture by the engine (`view.overlay`), as the page can draw nothing over the viewer, which
 *   is the engine's own window: a crosshair, in a box while Auto is on (the Auto Tracker Object, p. 3902). While it shows, the view
 *   takes the pointer (`view.pointer`): a press on it, or anywhere with Alt (Option-click, p. 3903), puts it where the pointer is, and a
 *   drag moves it. It shows only while a audio track is chosen (the note of p. 3903); else the controls say why.
 * - **Auto** asks the job `audio_pan` (PROTOCOL.md, "Audio Panning to Video"): the chosen track over the timeline's In to Out, the
 *   Tracker Object's place at In in shares of the picture. Where the playhead is not at In, Track puts it there first, for the object to
 *   be put on what it is to follow at that frame, and asks nothing. Without In and Out nothing is tracked, and the controls say so.
 * - **Manual**: each move of the Tracker Object while the transport is stopped writes a point at the playhead, at the sample where its
 *   frame starts, of `pan.x` where L–R is on (`2x − 1` of its place across) and of `pan.y` where F–B is (`1 − 2y` of its place down, the
 *   top of the picture the front): by `set_lane` where the track has no lane of it, else by a `splice_lane` that puts the point among
 *   the others, in place of the last one at its time. One transaction, one step, a move.
 *
 * What is worked out without the page (the pans, the samples, the operations, the job, the marks drawn) is exported for the tests.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useWords } from '../../../app/locale';
import type { PanAiSentence } from '../../../messages/panAi';
import {
  callEngine, viewPointerOf, type ClipTrack, type Lane, type LanePoint, type Op, type OverlayPoint, type Rate, type Timeline, type ViewOverlay,
  type ViewPointer,
} from '../../engine';
import { applyAi, type AiContext } from '../../ai/context';
import { reasonHint } from '../../ai/reasons';
import type { VideoJob } from '../../ai/useVideoJobs';
import type { VideoJobAsk, VideoJobFinished } from '../../videoAiEngine';

/** What the Fairlight page gives the Tracker Controls of its viewer. */
export interface PanTrackerProps {
  ctx: AiContext;
  /** The timeline that the viewer shows. */
  timeline: string;
  /** The audio track whose pan is written: the one chosen, or null where none of sound is (the controls then say why). */
  track: string | null;
  /** The frame of the timeline at the playhead. */
  frame: number;
  /** The In and Out of the timeline, Out not included (as the marks of a timeline are), or null where either is not set. */
  range: [number, number] | null;
}

/** The lane of the pan across, from left (−1) to right (1). */
export const ACROSS = 'pan.x';
/** The lane of the pan from back (−1) to front (1). */
export const FRONT_BACK = 'pan.y';

/** A place on the picture in shares of it: x right, y down, each from 0 to 1. */
export type Share = [x: number, y: number];

/** Which pans a move of the Tracker Object writes in Manual: L–R (`pan.x`), F–B (`pan.y`). */
export interface Axes { across: boolean; frontBack: boolean }

/** How far from the middle of the Tracker Object a press takes it, in pixels of the screen. */
const REACH_PX = 14;

/** How far the arms of the Tracker Object reach from its middle, as a share of the height of the picture. */
const ARM = 0.04;

/** A pan within −1 and 1; what is no number, the middle. */
function heldPan(pan: number): number {
  return Number.isFinite(pan) ? Math.min(1, Math.max(-1, pan)) : 0;
}

/** A share of the picture within 0 and 1; what is no number, the middle. */
function heldShare(share: number): number {
  return Number.isFinite(share) ? Math.min(1, Math.max(0, share)) : 0.5;
}

/** The pan of a place `x` of the way across the picture: `2x − 1`, left −1 and right 1. */
export function panAcross(x: number): number {
  return heldPan(2 * x - 1);
}

/** The Front–Back of a place `y` of the way down the picture: `1 − 2y`, the top of the picture the front (1) and its foot the back (−1). */
export function panFrontBack(y: number): number {
  return heldPan(1 - 2 * y);
}

/** A pan as the panner shows it, from −100 to 100. */
export function shownPan(pan: number): string {
  const shown = Math.round(heldPan(pan) * 100);
  return String(shown === 0 ? 0 : shown);
}

/** The sample of a timeline of `rate` that frame `frame` starts at, of a lane of `scale` ticks a second, rounded down, as the engine counts it. */
export function sampleOfFrame(frame: number, rate: Rate, scale: number): number {
  return Math.floor((frame * scale * rate.den) / rate.num);
}

/** The audio track `track` of `timeline`, where it is one. */
export function soundTrackOf(timeline: Timeline, track: string | null): ClipTrack | null {
  if (track === null) return null;
  const found = timeline.tracks.find(each => each.id === track);
  return found !== undefined && found.kind === 'audio' ? found : null;
}

/**
 * The operation that writes a point of `value` at frame `frame` on the lane `path` of the audio track `track` of `timeline`: the lane
 * set where the track has none, a lane of the one point; else a splice that puts the point among the others by its time, in place of the
 * last one at that time. The point is at the sample where the frame starts, of the lane's scale (the timeline's sample rate for a new
 * lane), as the engine's own points are.
 */
export function pointOp(timeline: Timeline, track: ClipTrack, path: string, frame: number, value: number): Op {
  const lane: Lane | undefined = track.lanes?.[path];
  const scale = lane?.points[0]?.at.scale ?? timeline.sample_rate;
  const ticks = sampleOfFrame(frame, timeline.rate, scale);
  const point: LanePoint = { at: { ticks, scale }, value };
  const of = { track: track.id };
  if (lane === undefined || lane.points.length === 0) {
    return { op: 'set_lane', timeline: timeline.id, of, path, lane: { points: [point], kind: 'continuous', scale: 'linear' } };
  }
  const after = lane.points.findIndex(each => each.at.ticks > ticks);
  const at = after < 0 ? lane.points.length : after;
  const there = at > 0 && lane.points[at - 1].at.ticks === ticks;
  return { op: 'splice_lane', timeline: timeline.id, of, path, at: there ? at - 1 : at, remove: there ? 1 : 0, points: [point] };
}

/** What a move of the Tracker Object to `at` writes at frame `frame` in Manual: a point of `pan.x` where L–R is on, and of `pan.y` where F–B is. */
export function manualOps(timeline: Timeline, track: ClipTrack, frame: number, at: Share, axes: Axes): Op[] {
  const ops: Op[] = [];
  if (axes.across) ops.push(pointOp(timeline, track, ACROSS, frame, panAcross(at[0])));
  if (axes.frontBack) ops.push(pointOp(timeline, track, FRONT_BACK, frame, panFrontBack(at[1])));
  return ops;
}

/** The job of Auto: the point at `at`, shares of the picture at In, followed from In to Out (`range`) and written as the pan across of `track`. */
export function panJob(timeline: string, track: string, range: [number, number], at: Share): VideoJobAsk {
  return { kind: 'audio_pan', timeline, track, from: range[0], to: range[1], axis: 'x', point: [at[0], at[1]] };
}

/**
 * What the engine draws of the Tracker Object over a picture of `width` × `height` (`view.overlay`, in its pixels): a crosshair through
 * `at` (shares) and, while Auto is on, a box about it; its middle a dot, `active` while it is dragged.
 */
export function trackerOverlay(width: number, height: number, at: Share, auto: boolean, dragged: boolean): ViewOverlay {
  const x = at[0] * width;
  const y = at[1] * height;
  const arm = ARM * height;
  const lines: OverlayPoint[][] = [[[x - arm, y], [x + arm, y]], [[x, y - arm], [x, y + arm]]];
  if (auto) {
    const half = arm * 0.75;
    lines.push([[x - half, y - half], [x + half, y - half], [x + half, y + half], [x - half, y + half], [x - half, y - half]]);
  }
  return { canvas: [width, height], lines, dots: [{ kind: dragged ? 'active' : 'current', at: [[x, y]] }] };
}

/** How many frames the point was lost at, as the end of a job tells it (`result.lost`); none where it tells nothing. */
function lostOf(result: unknown): number {
  if (result === null || typeof result !== 'object' || !('lost' in result)) return 0;
  const lost = result.lost;
  return typeof lost === 'number' && Number.isFinite(lost) ? lost : 0;
}

/** What is said as a job of Auto ends: the sentence of Audio Panning to Video, or the reason of the video jobs; nothing of one cancelled. */
export type Ending = { pan: PanAiSentence } | { reason: string } | null;

/** What is said as the job `finished` ends: that the pan follows the point (and where it was lost), or why it failed. */
export function endingOf(finished: VideoJobFinished): Ending {
  if (finished.outcome === 'cancelled') return null;
  if (finished.outcome === 'done') {
    return lostOf(finished.result) > 0
      ? { pan: 'The point was lost in some frames, where the pan keeps its last place.' }
      : { pan: 'The pan of the track follows the point over the range.' };
  }
  switch (finished.reason) {
    case 'no_range': return { pan: 'Mark In and Out on the timeline: Auto tracks the frames between them.' };
    case 'locked': return { pan: 'The track is locked.' };
    case 'draw': return { pan: 'A frame of the timeline could not be drawn for the tracker.' };
    default: return { reason: finished.reason ?? 'failed' };
  }
}

/** The timeline that a job is of, where its subject names one. */
function timelineOfJob(job: VideoJob): string | null {
  return job.subject !== null && 'timeline' in job.subject ? job.subject.timeline : null;
}

/** How far from the middle of the Tracker Object a press may be to take it, in pixels of the picture: `REACH_PX` of the screen. */
function reachOf(pointer: ViewPointer): number {
  const map = pointer.presentation?.map;
  return map && map.dest[2] > 0 ? (REACH_PX * map.picture[0]) / map.dest[2] : REACH_PX;
}

/** The Tracker Controls of the Fairlight viewer and its Tracker Object (see the head of this file). */
export function PanTracker({ ctx, timeline, track, frame, range }: PanTrackerProps) {
  const words = useWords();
  const labels = words.label.studio.panAi;
  const hints = words.hint.studio.panAi;
  const videoHints = words.hint.studio.videoAi;
  const shown = ctx.project.timelines.find(each => each.id === timeline) ?? null;
  const sound = shown === null ? null : soundTrackOf(shown, track);
  const showing = shown !== null && sound !== null;
  const [auto, setAuto] = useState(true);
  const [axes, setAxes] = useState<Axes>({ across: true, frontBack: false });
  const [object, setObject] = useState<Share>([0.5, 0.5]);
  const [dragged, setDragged] = useState(false);
  const [coordinates, setCoordinates] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [starting, setStarting] = useState(false);
  const [asked, setAsked] = useState<string | null>(null);
  const [ending, setEnding] = useState<Ending>(null);
  /** A sentence said of what was just done (the playhead put at In; a point that could not be written), until the next change. */
  const [said, setSaid] = useState<PanAiSentence | null>(null);
  // Where the object is, as the pointer last put it: what a release writes, whatever has been drawn since.
  const placed = useRef<Share>([0.5, 0.5]);
  const drag = useRef(false);
  const mine = useRef<string | null>(null);
  /** The native window that the pointer was last told of, and its last event: what is older is passed over. */
  const heard = useRef({ instance: -1, event: -1 });
  // What the listeners read: they are made once, and this render's are these.
  const now = useRef({ ctx, shown, sound, auto, axes, frame, playing, showing });
  now.current = { ctx, shown, sound, auto, axes, frame, playing, showing };

  const put = useCallback((share: Share) => {
    const held: Share = [heldShare(share[0]), heldShare(share[1])];
    placed.current = held;
    setObject(held);
  }, []);

  // What the engine draws of the object, told whenever it changes; and nothing once it is not shown.
  const drawn = useMemo(() => (showing && shown !== null ? trackerOverlay(shown.width, shown.height, object, auto, dragged) : null),
    [showing, shown?.width, shown?.height, object, auto, dragged]);
  useEffect(() => {
    if (drawn !== null) void callEngine(ctx.bridge, 'view.overlay', { monitor: 'timeline', overlay: drawn }, { expectedSession: ctx.session }).catch(() => {});
  }, [ctx.bridge, ctx.session, drawn]);
  useEffect(() => {
    if (!showing) return undefined;
    return () => { void callEngine(ctx.bridge, 'view.overlay', { monitor: 'timeline', overlay: null }, { expectedSession: ctx.session }).catch(() => {}); };
  }, [ctx.bridge, ctx.session, showing]);

  // While the object shows the view takes the pointer. A view that is attached later is asked again: one that was not there could not take it.
  useEffect(() => {
    if (!showing) return undefined;
    const take = () => {
      void callEngine(ctx.bridge, 'view.pointer', { monitor: 'timeline', on: true, cursor: 'crosshair' }, { expectedSession: ctx.session }).catch(() => {});
    };
    take();
    const unheard = ctx.bridge.onEvent((event) => { if (event.kind === 'attached' && event.session === ctx.session && event.monitor === 'timeline') take(); });
    return () => {
      unheard();
      void callEngine(ctx.bridge, 'view.pointer', { monitor: 'timeline', on: false }, { expectedSession: ctx.session }).catch(() => {});
    };
  }, [ctx.bridge, ctx.session, showing]);

  // No object shown: nothing is dragged.
  useEffect(() => {
    if (showing) return;
    drag.current = false;
    setDragged(false);
  }, [showing]);

  const press = useCallback((pointer: ViewPointer) => {
    const at = now.current;
    if (pointer.button !== 'left' || pointer.x === null || pointer.y === null || at.shown === null) return;
    // A picture of another timeline than the one whose object is drawn is not the one that it is on.
    if (pointer.snapshot && pointer.snapshot.timeline !== at.shown.id) return;
    const middle: OverlayPoint = [placed.current[0] * at.shown.width, placed.current[1] * at.shown.height];
    const near = Math.hypot(pointer.x - middle[0], pointer.y - middle[1]) <= reachOf(pointer);
    if (!near && !pointer.alt) return;
    drag.current = true;
    setDragged(true);
    setSaid(null);
    setEnding(null);
    put([pointer.x / at.shown.width, pointer.y / at.shown.height]);
  }, [put]);

  const move = useCallback((pointer: ViewPointer) => {
    const at = now.current;
    if (pointer.x === null || pointer.y === null || at.shown === null) return;
    put([pointer.x / at.shown.width, pointer.y / at.shown.height]);
  }, [put]);

  /** The end of a drag: where it is let go of (`up`), in Manual, a point at the playhead; none where the window lost the mouse. */
  const release = useCallback((pointer: ViewPointer) => {
    drag.current = false;
    setDragged(false);
    if (pointer.kind !== 'up') return;
    const at = now.current;
    if (pointer.x !== null && pointer.y !== null && at.shown !== null) put([pointer.x / at.shown.width, pointer.y / at.shown.height]);
    if (at.auto || at.shown === null || at.sound === null) return;
    if (at.playing) { setSaid('Stop the transport to write a point.'); return; }
    if (!at.axes.across && !at.axes.frontBack) { setSaid('Turn L–R or F–B on to write a point.'); return; }
    void applyAi(at.ctx, manualOps(at.shown, at.sound, at.frame, placed.current, at.axes));
  }, [put]);

  // What the engine tells: the pointer on the picture, and whether the timeline monitor plays.
  useEffect(() => ctx.bridge.onEvent((event) => {
    const at = now.current;
    if (event.kind !== 'notification' || event.session !== at.ctx.session) return;
    if (event.method === 'transport.state') {
      const state = event.params as { monitor?: unknown; playing?: unknown } | null;
      if (state !== null && state.monitor === 'timeline' && typeof state.playing === 'boolean') setPlaying(state.playing);
      return;
    }
    const pointer = viewPointerOf(event);
    if (pointer === null || pointer.monitor !== 'timeline') return;
    const seen = heard.current;
    if (pointer.instance !== undefined) {
      if (pointer.instance < seen.instance) return;
      // Another native window: what was pressed in the one before is let go.
      if (pointer.instance > seen.instance) { seen.instance = pointer.instance; seen.event = -1; drag.current = false; setDragged(false); }
    }
    if (pointer.event !== undefined) {
      if (pointer.event <= seen.event) return;
      seen.event = pointer.event;
    }
    if (!at.showing) return;
    if (pointer.kind === 'down') {
      if (!drag.current) press(pointer);
      return;
    }
    if (!drag.current) return;
    if (pointer.kind === 'move') move(pointer);
    else if ((pointer.kind === 'up' && pointer.button === 'left') || pointer.kind === 'cancel') release(pointer);
  }), [ctx.bridge, press, move, release]);

  // The end of the job that these controls asked: what is said of it.
  const { onFinished } = ctx.jobs;
  useEffect(() => onFinished((finished) => {
    if (finished.job !== mine.current) return;
    mine.current = null;
    setAsked(null);
    setEnding(endingOf(finished));
  }), [onFinished]);

  // The job of Audio Panning to Video of this timeline that runs: the one asked here, or another's (the agent's).
  const running = ctx.jobs.jobs.find(each => each.outcome === null
    && (each.job === asked || (each.kind === 'audio_pan' && timelineOfJob(each) === timeline)));

  const trackIt = () => {
    if (starting || running || shown === null || sound === null || range === null) return;
    setStarting(true);
    setEnding(null);
    if (frame !== range[0]) {
      callEngine(ctx.bridge, 'transport.seek', { monitor: 'timeline', frame: range[0] }, { expectedSession: ctx.session })
        .then(() => setSaid('The playhead is at In now: put the Tracker Object on what it is to follow, then press Track.'), () => ctx.onProblem(words.label.studio.panSeekFail)).finally(() => setStarting(false));
      return;
    }
    setSaid(null);
    void ctx.jobs.ask(panJob(shown.id, sound.id, range, placed.current), ctx.revision).then((id) => {
      if (id === null) return;
      mine.current = id;
      setAsked(id);
    }).finally(() => setStarting(false));
  };

  const turnAuto = () => {
    setAuto(on => !on);
    setSaid(null);
    setEnding(null);
  };

  const sentence = ((): string => {
    if (!showing) return hints['Choose an audio track to write its pan.'];
    if (said !== null) return hints[said];
    if (ending !== null) return 'pan' in ending ? hints[ending.pan] : videoHints[reasonHint(ending.reason)];
    if (!auto) return hints['Each move of the Tracker Object writes a point at the playhead.'];
    return range === null
      ? hints['Mark In and Out on the timeline: Auto tracks the frames between them.']
      : hints['Put the Tracker Object on what it is to follow at In, then press Track.'];
  })();
  const fbNote = hints['Front–Back is written by hand only: turn Auto off to write it.'];

  return <div className="pan-tracker" role="toolbar" aria-label={labels['Tracker Controls']} data-test="pan-tracker" data-timeline={timeline}
    data-track={track ?? undefined} data-frame={frame} data-range={range === null ? undefined : range.join(' ')} data-auto={auto}
    style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 'var(--s1)', minWidth: 0 }}>
    <button type="button" aria-pressed={auto} disabled={running !== undefined} onClick={turnAuto} data-test="pan-tracker-auto">{labels.Auto}</button>
    <button type="button" aria-pressed={auto || axes.across} disabled={auto} title={labels['Left–Right pan']}
      onClick={() => { setAxes(old => ({ ...old, across: !old.across })); setSaid(null); }} data-test="pan-tracker-lr">{labels['L–R']}</button>
    <button type="button" aria-pressed={!auto && axes.frontBack} disabled={auto} title={auto ? fbNote : labels['Front–Back pan']}
      onClick={() => { setAxes(old => ({ ...old, frontBack: !old.frontBack })); setSaid(null); }} data-test="pan-tracker-fb">{labels['F–B']}</button>
    {auto && (running === undefined
      ? <button type="button" disabled={starting || !showing || range === null} onClick={trackIt} data-test="pan-tracker-track">{starting ? words.label.studio.jobStarting : labels.Track}</button>
      : <>
        <span className="caption" data-test="pan-tracker-share">{labels.Tracking} {Math.round(running.share * 100)} %</span>
        <button type="button" disabled={running.cancelling} onClick={() => ctx.jobs.cancel(running.job)} data-test="pan-tracker-stop">{labels.Stop}</button>
      </>)}
    <button type="button" aria-pressed={coordinates} onClick={() => setCoordinates(on => !on)} data-test="pan-tracker-coordinates-toggle">
      {labels['Show Tracker Coordinates']}
    </button>
    {coordinates && showing && <span className="caption" aria-label={labels['Tracker Object']} data-test="pan-tracker-coordinates">
      {labels['L–R']} {shownPan(panAcross(object[0]))} · {labels['F–B']} {shownPan(panFrontBack(object[1]))}
    </span>}
    <span className="caption" role="status" data-test="pan-tracker-said" style={{ minWidth: 0 }}>{sentence}</span>
  </div>;
}
