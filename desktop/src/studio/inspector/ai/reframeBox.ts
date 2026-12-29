/**
 * The Reference Point box of Smart Reframe (spec of the video AI round, §13.6 and §17.6; Reference Manual 20, pp. 811–812: "Drag the
 * Reference Point bounding box around the main subject of interest in the frame"): the box itself, which the Inspector's section and
 * the viewer of the Edit page share; where a clip's upright picture lies on the picture of its timeline, so that a box in shares of
 * that picture is drawn and dragged where the picture shows; and the hook of the Edit page that has the engine draw it on the
 * timeline viewer and takes the pointer there (`useReframeBox`).
 *
 * The box is in shares of the upright picture of the clip's media (x right, y down, 0 to 1 over its width and its height, spec §2),
 * as the job `reframe` takes it, with the source frame of the picture it was placed on. It is the page's, not the project's: one at a
 * time, of the clip whose Smart Reframe is set to Reference Point, and gone once the section leaves the clip.
 *
 * Where the picture lies is worked out as the compositor places a layer (`compose/src/geometry.rs`, `fit` and `placement`): the
 * upright picture fitted into the timeline's picture, its shape kept, then moved by the clip's `transform.x` and `transform.y` of the
 * timeline's width and height, made `transform.scale` times larger and turned `transform.rotation` degrees clockwise about its
 * middle, each at the frame of the keys that the playhead shows.
 */
import { useCallback, useEffect, useMemo, useRef, useSyncExternalStore } from 'react';
import type { EngineBridge } from '../../../bridge';
import { keyClockOf } from '../../color/keyFrames';
import {
  callEngine, viewPointerOf, type Clip, type Media, type Monitor, type OverlayPoint, type Timeline, type ViewOverlay, type ViewPointer,
} from '../../engine';
import { valueAt } from '../../keyframes/value';
import { HIT_PX } from '../../motionPath/motionPath';
import { clipLocations } from '../../timeline/selection';
import type { SharePoint, ShareRect } from '../../videoAiEngine';
import { mediaOf, paramOf } from '../clipKeys';

// --- Where the upright picture of a clip lies on its timeline.

/** The size of the picture of media held upright: its width and height swapped where it is turned a quarter; none without one. */
export function uprightSize(media: Media): [width: number, height: number] | null {
  const video = media.facts.video;
  if (video === undefined || video === null || !(video.width > 0) || !(video.height > 0)) return null;
  // A rotation that is not a multiple of 90 is taken as none, as `geometry::quarter_turns` takes it.
  const turned = ((video.rotation % 360) + 360) % 360;
  return turned === 90 || turned === 270 ? [video.height, video.width] : [video.width, video.height];
}

/** The size of the frame that a picture of `shown` pixels is fitted into on a canvas, as large as it fits, its shape kept (`geometry::fit`). */
export function fit(canvas: readonly [number, number], shown: readonly [number, number]): [number, number] {
  if (canvas[0] <= 0 || canvas[1] <= 0 || shown[0] <= 0 || shown[1] <= 0) return [0, 0];
  return canvas[0] * shown[1] <= canvas[1] * shown[0] ? [canvas[0], (shown[1] * canvas[0]) / shown[0]] : [(shown[0] * canvas[1]) / shown[1], canvas[1]];
}

/** An affine map of the plane: (x, y) is put at (a x + b y + tx, c x + d y + ty). */
export interface Affine { a: number; b: number; c: number; d: number; tx: number; ty: number }
/** Where a layer is put, once it is fitted: moved by shares of the canvas, made larger and turned clockwise in degrees. */
export interface Placed { x: number; y: number; scale: number; rotation: number }

/**
 * How the points of a frame of `frame` pixels, fitted into a canvas, are put on the canvas (`geometry::placement`): the middle of
 * the frame at the middle of the canvas moved by `x` and `y` of its width and height, the frame made `scale` times larger and turned
 * `rotation` degrees clockwise about its middle.
 */
export function placement(canvas: readonly [number, number], frame: readonly [number, number], placed: Placed): Affine {
  const turn = (placed.rotation * Math.PI) / 180;
  const sin = Math.sin(turn);
  const cos = Math.cos(turn);
  // With y down, a clockwise turn takes x towards y.
  const [a, b, c, d] = [placed.scale * cos, -placed.scale * sin, placed.scale * sin, placed.scale * cos];
  const middle = [canvas[0] / 2 + placed.x * canvas[0], canvas[1] / 2 + placed.y * canvas[1]];
  const [halfWidth, halfHeight] = [frame[0] / 2, frame[1] / 2];
  return { a, b, c, d, tx: middle[0] - (a * halfWidth + b * halfHeight), ty: middle[1] - (c * halfWidth + d * halfHeight) };
}

/** Where a map puts a point. */
export function applied(map: Affine, [x, y]: readonly [number, number]): [number, number] {
  return [map.a * x + map.b * y + map.tx, map.c * x + map.d * y + map.ty];
}

/** The map that takes the points back where they were; none where it flattens the plane (`Affine::inverse`). */
export function inverse(map: Affine): Affine | null {
  const det = map.a * map.d - map.b * map.c;
  if (!Number.isFinite(det) || Math.abs(det) < 1e-12) return null;
  const [a, b, c, d] = [map.d / det, -map.b / det, -map.c / det, map.a / det];
  return { a, b, c, d, tx: -(a * map.tx + b * map.ty), ty: -(c * map.tx + d * map.ty) };
}

/** Where a clip's upright picture lies on the picture of its timeline at a frame. */
export interface PicturePlace {
  /** The size of the timeline's picture, which the overlay is drawn over and the pointer is told in. */
  canvas: [number, number];
  /** The frame that the upright picture is fitted into, in pixels of the timeline. */
  frame: [number, number];
  /** The map of the frame's points onto the timeline's picture, and the map back. */
  map: Affine;
  back: Affine;
}

/** The settings of the transform that place a picture. */
type PlacedPath = 'transform.x' | 'transform.y' | 'transform.scale' | 'transform.rotation';

/**
 * Where the upright picture of a clip lies on the picture of its timeline at a frame of the timeline, its transform taken at the
 * frame of its keys that the frame shows; none for a clip of no media with a picture, or whose picture is made 0 times larger.
 */
export function pictureAt(clip: Clip, timeline: Pick<Timeline, 'width' | 'height' | 'rate'>, media: readonly Media[], frame: number): PicturePlace | null {
  const source = mediaOf(clip, media);
  const shown = source === undefined ? null : uprightSize(source);
  if (shown === null) return null;
  const canvas: [number, number] = [timeline.width, timeline.height];
  const fitted = fit(canvas, shown);
  if (fitted[0] <= 0 || fitted[1] <= 0) return null;
  const keyFrame = keyClockOf(clip, timeline.rate, source)(Math.floor(frame));
  const value = (path: PlacedPath) => valueAt(paramOf(clip, path), keyFrame);
  const map = placement(canvas, fitted, { x: value('transform.x'), y: value('transform.y'), scale: value('transform.scale'), rotation: value('transform.rotation') });
  const back = inverse(map);
  return back === null ? null : { canvas, frame: fitted, map, back };
}

/** Where a share of the upright picture is on the timeline's picture, in its pixels. */
export function shareToCanvas(place: PicturePlace, [x, y]: SharePoint): OverlayPoint {
  return applied(place.map, [x * place.frame[0], y * place.frame[1]]);
}

/** Which share of the upright picture is at a pixel of the timeline's picture (beyond 0 to 1 off the picture). */
export function canvasToShare(place: PicturePlace, point: OverlayPoint): SharePoint {
  const [x, y] = applied(place.back, point);
  return [x / place.frame[0], y / place.frame[1]];
}

/**
 * Whether a picture of `shown` pixels upright has the shape of a timeline of `canvas` pixels, so that Smart Reframe moves nothing:
 * the window of the timeline's shape that fits in it is all of it, as the engine tells it (`reframe::Window::is_whole`, the picture
 * made at most 16 times larger).
 */
export function hasTimelineShape(canvas: readonly [number, number], shown: readonly [number, number]): boolean {
  const fitted = fit(canvas, shown);
  if (fitted[0] <= 0 || fitted[1] <= 0) return false;
  const scale = Math.min(16, Math.max(canvas[0] / fitted[0], canvas[1] / fitted[1]));
  return canvas[0] / (scale * fitted[0]) >= 1 - 1e-9 && canvas[1] / (scale * fitted[1]) >= 1 - 1e-9;
}

// --- The box, and how it is dragged.

/** The box that a Reference Point begins with: the middle of the picture, half its width and half its height. */
export const FIRST_BOX: ShareRect = [0.25, 0.25, 0.5, 0.5];
/** The least side of a box, as a share of the picture's. */
export const LEAST_SIDE = 0.02;
/** The corners of a box, in the order they are drawn: top left, top right, bottom right, bottom left. */
export const CORNERS = ['top_left', 'top_right', 'bottom_right', 'bottom_left'] as const;
export type Corner = typeof CORNERS[number];
/** What a press takes of the box: a corner, which it moves; the inside, which moves the box; or the picture beside it, where it draws a new box. */
export type Grip = Corner | 'inside' | 'outside';

/** The corners of a box, in the order of `CORNERS`. */
export function boxCorners([x, y, width, height]: ShareRect): SharePoint[] {
  return [[x, y], [x + width, y], [x + width, y + height], [x, y + height]];
}

/** A share held within the picture. */
const held = (share: number) => Math.min(1, Math.max(0, share));

/** One side of a box between a share that stays and one that moves, held within the picture and at least `LEAST_SIDE` long. */
function side(stays: number, moves: number): [number, number] {
  const kept = held(stays);
  let other = held(moves);
  if (Math.abs(other - kept) < LEAST_SIDE) {
    const way = other < kept ? -1 : 1;
    other = kept + way * LEAST_SIDE;
    if (other < 0 || other > 1) other = kept - way * LEAST_SIDE;
  }
  return kept < other ? [kept, other] : [other, kept];
}

/** The box between a corner that stays and one that moves, held within the picture, each side at least `LEAST_SIDE`. */
export function spanned(stays: SharePoint, moves: SharePoint): ShareRect {
  const [left, right] = side(stays[0], moves[0]);
  const [top, bottom] = side(stays[1], moves[1]);
  return [left, top, right - left, bottom - top];
}

/**
 * The box as a drag makes it, from the box at the press, what was pressed, and the shares of the picture where the pointer was
 * pressed and where it is: a corner moved with the pointer, the opposite one staying; the box moved whole, kept within the picture;
 * or, from the picture beside it, a new box from the press to the pointer.
 */
export function draggedBox(start: ShareRect, grip: Grip, from: SharePoint, to: SharePoint): ShareRect {
  if (grip === 'outside') return spanned(from, to);
  const across = to[0] - from[0];
  const down = to[1] - from[1];
  if (grip === 'inside') {
    const width = Math.min(1, start[2]);
    const height = Math.min(1, start[3]);
    return [Math.min(1 - width, Math.max(0, start[0] + across)), Math.min(1 - height, Math.max(0, start[1] + down)), width, height];
  }
  const corners = boxCorners(start);
  const at = CORNERS.indexOf(grip);
  const moved = corners[at];
  return spanned(corners[(at + 2) % 4], [moved[0] + across, moved[1] + down]);
}

/**
 * What a press at a place of the timeline's picture takes of the box: the nearest corner within `reach` pixels of the timeline, the
 * later of two as near; else the inside of the box; else the picture beside it.
 */
export function gripAt(place: PicturePlace, box: ShareRect, point: OverlayPoint, reach: number): Grip {
  const corners = boxCorners(box).map(corner => shareToCanvas(place, corner));
  let found: Corner | null = null;
  let nearest = Infinity;
  for (let at = 0; at < corners.length; at += 1) {
    const distance = Math.hypot(corners[at][0] - point[0], corners[at][1] - point[1]);
    if (distance <= reach && distance <= nearest) {
      found = CORNERS[at];
      nearest = distance;
    }
  }
  if (found !== null) return found;
  const [x, y] = canvasToShare(place, point);
  return x >= box[0] && x <= box[0] + box[2] && y >= box[1] && y <= box[1] + box[3] ? 'inside' : 'outside';
}

/**
 * What the engine is to draw of a box (`view.overlay`): its four sides, through its corners where the picture puts them, and a point
 * at each corner, the one that is dragged (`active`) in its own colour.
 */
export function boxOverlay(place: PicturePlace, box: ShareRect, active: Corner | null = null): ViewOverlay {
  const corners = boxCorners(box).map(corner => shareToCanvas(place, corner));
  const dragged = active === null ? -1 : CORNERS.indexOf(active);
  const dots: ViewOverlay['dots'] = [
    { kind: 'key', at: corners.filter((_, at) => at !== dragged) },
    { kind: 'active', at: dragged < 0 ? [] : [corners[dragged]] },
  ];
  return { canvas: place.canvas, lines: [[...corners, corners[0]]], dots: dots.filter(each => each.at.length > 0) };
}

// --- The box of the page, which the section and the viewer share.

/** What a box is of: a clip of a timeline, in a session of the engine. */
export interface BoxKey { session: number; timeline: string; clip: string }
/** The Reference Point box of a clip. */
export interface ReframeBox extends BoxKey {
  /** In shares of the clip's upright picture: left, top, width, height. */
  box: ShareRect;
  /** The source frame of the picture that it was placed on; none before the viewer showed it. */
  frame: number | null;
  /** Whether the viewer is to show it (Resolve's Smart Reframe mode of the viewer, which the target button turns). */
  shown: boolean;
}
/**
 * What the viewer of the Edit page tells of the box: that it shows it; that the playhead is off the clip; that the motion path of
 * the Transform controls is drawn there and takes the pointer; that the timeline plays; or that it cannot show it (no view of the
 * engine, the timeline not loaded, no picture to put it on).
 */
export type BoxView = 'shown' | 'off_clip' | 'covered' | 'playing' | 'hidden';
/** The box of the page, what the viewer tells of it, and how many viewers can show it (the Edit page's one, where it is open). */
export interface ReframeBoxState { box: ReframeBox | null; view: BoxView; viewers: number }

let state: ReframeBoxState = { box: null, view: 'hidden', viewers: 0 };
const listeners = new Set<() => void>();

/** The state made `next`, and those who listen told, where it changed. */
function become(next: ReframeBoxState): void {
  if (next.box === state.box && next.view === state.view && next.viewers === state.viewers) return;
  state = next;
  for (const listener of [...listeners]) listener();
}

/** Hear every change of the box of the page; what is given back stops hearing. */
export function subscribeReframeBox(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

/** The box of the page as it is now, with what the viewer tells of it. */
export function reframeBoxState(): ReframeBoxState {
  return state;
}

/** The box alone. */
const currentBox = (): ReframeBox | null => state.box;

/** The box of the page, with what the viewer tells of it, drawn again as either changes. */
export function useReframeBoxState(): ReframeBoxState {
  return useSyncExternalStore(subscribeReframeBox, reframeBoxState, reframeBoxState);
}

/** Whether a box is of a clip. */
export function isBoxOf(box: ReframeBox | null, key: BoxKey): box is ReframeBox {
  return box !== null && box.session === key.session && box.timeline === key.timeline && box.clip === key.clip;
}

/** The box of the page made another, or none. */
export function setReframeBox(box: ReframeBox | null): void {
  become({ ...state, box });
}

/** The box of a clip changed, where the box of the page is of that clip. */
export function changeReframeBox(key: BoxKey, change: Partial<Pick<ReframeBox, 'box' | 'frame' | 'shown'>>): void {
  const now = state.box;
  if (isBoxOf(now, key)) become({ ...state, box: { ...now, ...change } });
}

/** What the viewer tells of the box. */
export function tellBoxView(view: BoxView): void {
  become({ ...state, view });
}

/** Say that a viewer that can show the box is there; what is given back says that it is gone. */
export function addBoxViewer(): () => void {
  become({ ...state, viewers: state.viewers + 1 });
  let gone = false;
  return () => {
    if (gone) return;
    gone = true;
    become({ ...state, viewers: Math.max(0, state.viewers - 1) });
  };
}

// --- The box on the timeline viewer of the Edit page.

/** What is pressed of the box, and the box as it was then, from which every move is worked out. */
interface BoxDrag {
  key: BoxKey;
  grip: Grip;
  place: PicturePlace;
  start: ShareRect;
  /** The share of the picture where the pointer was pressed. */
  from: SharePoint;
  /** Where the drag has put the box. */
  box: ShareRect;
  /** Whether Escape took it back: the moves until the button is let go do nothing. */
  cancelled: boolean;
}

/** How far from a corner the pointer may be to press it, in pixels of the timeline, as the picture is shown: `HIT_PX` pixels of the screen. */
function reachOf(pointer: ViewPointer): number {
  const map = pointer.presentation?.map;
  return map && map.dest[2] > 0 ? (HIT_PX * (globalThis.devicePixelRatio || 1) * map.picture[0]) / map.dest[2] : HIT_PX;
}

/** The corner that a grip moves, or none. */
const cornerOf = (grip: Grip): Corner | null => (grip === 'inside' || grip === 'outside' ? null : grip);

/**
 * The Reference Point box on the picture of the timeline viewer of the Edit page, while the Inspector's Smart Reframe shows it (the
 * box of the page is of a clip of the timeline shown, and `shown`) and the playhead is on that clip: as the motion path is drawn, the
 * page has the engine draw it (`view.overlay`) and the view take the pointer (`view.pointer`), and finds what is pressed.
 *
 * - A corner dragged with the left button moves with the pointer, the opposite one staying; the inside moves the box whole; a drag
 *   on the picture beside it draws a new box. The box is held within the picture, each side at least `LEAST_SIDE`. While it is
 *   dragged the engine is told each move, and the box of the page is changed once, as the button is let go, with the source frame
 *   of the picture that it was placed on; Escape takes the drag back.
 * - It is not drawn while the motion path of the Transform controls is (`covered`), while the timeline plays, nor where the playhead
 *   is off the clip; what the viewer can do of it is told to the section (`tellBoxView`), which says it under its controls.
 * - The box that the viewer first shows is placed on the picture shown, where it was placed on none.
 *
 * Nothing of the project changes: the box is the page's, and the job `reframe` is asked with it by the section.
 */
export function useReframeBox({ bridge, session, native, loaded, covered, timeline, media, frame, playing, onFocus }: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>; session: number;
  /** Whether the shell lays the engine's view over the viewer: in a browser nothing is drawn. */
  native: boolean;
  /** Whether the timeline monitor has the timeline loaded, and is shown. */
  loaded: boolean;
  /** Whether something else is drawn on the viewer and takes its pointer: the motion path. */
  covered: boolean;
  timeline: Timeline | null; media: readonly Media[];
  /** The playhead, in frames of the timeline. */
  frame: number;
  playing: boolean;
  onFocus?: (monitor: Monitor) => void;
}): BoxView {
  const box = useSyncExternalStore(subscribeReframeBox, currentBox, currentBox);
  useEffect(() => addBoxViewer(), []);
  const ours = box !== null && timeline !== null && box.session === session && box.timeline === timeline.id && box.shown ? box : null;
  const located = ours === null || timeline === null ? undefined : clipLocations(timeline).get(ours.clip);
  const clip = located !== undefined && located.track.kind === 'video' ? located.clip : null;
  const at = Math.floor(frame);
  const onClip = clip !== null && at >= clip.start && at < clip.start + clip.length;
  const wanted = native && loaded && clip !== null && !covered && !playing && onClip;
  const place = useMemo(() => (wanted && clip !== null && timeline !== null ? pictureAt(clip, timeline, media, at) : null), [wanted, clip, timeline, media, at]);
  const view: BoxView = !native || !loaded || clip === null ? 'hidden'
    : covered ? 'covered' : playing ? 'playing' : !onClip ? 'off_clip' : place === null ? 'hidden' : 'shown';
  const showing = view === 'shown' && place !== null && ours !== null;
  // The source frame of the picture under the playhead, which a box placed now is placed on.
  const shownFrame = showing && clip !== null && timeline !== null ? keyClockOf(clip, timeline.rate, mediaOf(clip, media))(at) : null;

  useEffect(() => { tellBoxView(view); }, [view]);
  useEffect(() => () => { tellBoxView('hidden'); }, []);
  // The box that is shown first is placed on the picture shown, where it was placed on none.
  useEffect(() => {
    if (ours !== null && ours.frame === null && shownFrame !== null) changeReframeBox(ours, { frame: shownFrame });
  }, [ours, shownFrame]);

  /** What the engine was told to draw last, so that the same is not told again. */
  const told = useRef<string | null>(null);
  const send = useCallback((overlay: ViewOverlay) => {
    const said = JSON.stringify(overlay);
    if (said === told.current) return;
    told.current = said;
    void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay }, { expectedSession: session }).catch(() => {});
  }, [bridge, session]);
  const drag = useRef<BoxDrag | null>(null);
  const drawn = useMemo(() => (showing && place !== null && ours !== null ? boxOverlay(place, ours.box) : null), [showing, place, ours]);
  useEffect(() => { if (drawn !== null && drag.current === null) send(drawn); }, [drawn, send]);
  // Once the box is not shown, the engine draws nothing; told as what showed it goes, so that what is shown next (the motion path) stays.
  useEffect(() => {
    if (!showing) return undefined;
    return () => {
      told.current = null;
      void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: null }, { expectedSession: session }).catch(() => {});
    };
  }, [bridge, session, showing]);
  // While the box is shown the view takes the pointer. A view that is attached later is asked again: one that was not there could not take it.
  useEffect(() => {
    if (!showing) return undefined;
    const take = () => { void callEngine(bridge, 'view.pointer', { monitor: 'timeline', on: true, cursor: 'crosshair' }, { expectedSession: session }).catch(() => {}); };
    take();
    const unheard = bridge.onEvent((event) => { if (event.kind === 'attached' && event.session === session && event.monitor === 'timeline') take(); });
    return () => {
      unheard();
      void callEngine(bridge, 'view.pointer', { monitor: 'timeline', on: false }, { expectedSession: session }).catch(() => {});
    };
  }, [bridge, session, showing]);
  // Another clip, another timeline, or the box not shown any more: nothing is dragged.
  useEffect(() => { drag.current = null; }, [session, timeline?.id, ours?.clip, showing]);

  /** The native window that the pointer was last told of, and its last event: what is older is passed over. */
  const heard = useRef({ instance: -1, event: -1 });
  const now = useRef({ session, showing, place, ours, timeline, onFocus, shownFrame, send });
  now.current = { session, showing, place, ours, timeline, onFocus, shownFrame, send };

  const press = useCallback((pointer: ViewPointer) => {
    const at = now.current;
    if (pointer.button !== 'left' || pointer.x === null || pointer.y === null || at.place === null || at.ours === null || at.timeline === null) return;
    // A picture of another timeline than the one whose box is drawn is not the one that the box is on.
    if (pointer.snapshot && pointer.snapshot.timeline !== at.timeline.id) return;
    const key: BoxKey = { session: at.ours.session, timeline: at.ours.timeline, clip: at.ours.clip };
    // The box as it is now: a drag let go a moment ago has changed it before the page is drawn again.
    const current = reframeBoxState().box;
    if (!isBoxOf(current, key)) return;
    const point: OverlayPoint = [pointer.x, pointer.y];
    drag.current = {
      key, grip: gripAt(at.place, current.box, point, reachOf(pointer)), place: at.place, start: current.box,
      from: canvasToShare(at.place, point), box: current.box, cancelled: false,
    };
  }, []);

  const move = useCallback((pointer: ViewPointer, dragged: BoxDrag) => {
    if (dragged.cancelled || pointer.x === null || pointer.y === null) return;
    dragged.box = draggedBox(dragged.start, dragged.grip, dragged.from, canvasToShare(dragged.place, [pointer.x, pointer.y]));
    now.current.send(boxOverlay(dragged.place, dragged.box, cornerOf(dragged.grip)));
  }, []);

  const release = useCallback(() => {
    const dragged = drag.current;
    if (!dragged) return;
    drag.current = null;
    // A press that moved nothing leaves the box where it was, placed where it was.
    if (dragged.cancelled || dragged.box === dragged.start) return;
    const placed = now.current.shownFrame;
    changeReframeBox(dragged.key, placed === null ? { box: dragged.box } : { box: dragged.box, frame: placed });
  }, []);

  useEffect(() => bridge.onEvent((event) => {
    const pointer = viewPointerOf(event);
    const at = now.current;
    if (!pointer || event.session !== at.session || pointer.monitor !== 'timeline') return;
    const seen = heard.current;
    if (pointer.instance !== undefined) {
      if (pointer.instance < seen.instance) return;
      // Another native window: what was pressed in the one before is let go, keeping what it did.
      if (pointer.instance > seen.instance) { seen.instance = pointer.instance; seen.event = -1; release(); }
    }
    if (pointer.event !== undefined) {
      if (pointer.event <= seen.event) return;
      seen.event = pointer.event;
    }
    if (!at.showing) return;
    if (pointer.kind === 'down') {
      // The page beneath the view does not hear this press: the monitor is made the one that the keys go to here.
      at.onFocus?.('timeline');
      if (drag.current === null) press(pointer);
      return;
    }
    const dragged = drag.current;
    if (!dragged) return;
    if (pointer.kind === 'move') move(pointer, dragged);
    // The window lost the mouse: the drag ends where it is, as when the button is let go. Only Escape takes it back.
    else if ((pointer.kind === 'up' && pointer.button === 'left') || pointer.kind === 'cancel') release();
  }), [bridge, press, move, release]);

  useEffect(() => {
    const escape = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      const dragged = drag.current;
      if (event.key !== 'Escape' || !dragged || dragged.cancelled) return;
      event.preventDefault();
      event.stopPropagation();
      dragged.cancelled = true;
      dragged.box = dragged.start;
      now.current.send(boxOverlay(dragged.place, dragged.start));
    };
    window.addEventListener('keydown', escape, true);
    return () => window.removeEventListener('keydown', escape, true);
  }, []);

  return view;
}
