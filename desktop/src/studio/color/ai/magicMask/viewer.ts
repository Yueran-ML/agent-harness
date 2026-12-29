/**
 * The tools of the Magic Mask palette on the viewer (Reference Manual 20, pp. 3203–3207; video spec §17.6): while one is chosen the
 * palette takes the viewer's pointer (`MaskPage.take`, which the page hands to `useViewerInput`), and each press on the picture of the
 * current clip is read in shares of its upright picture at the source frame shown:
 *
 * - a click tool (the plus or the minus eyedropper) adds a click there to the object chosen, blue or red; a press on a click of that
 *   frame takes it instead, and a drag moves it ("clicks are live", p. 3203), a press that does not move chooses it;
 * - a paint tool (plus or minus) draws a stroke of the brush's size, which fixes the matte of that frame alone (p. 3205).
 *
 * What a press makes is sent when it is let go (one step); Escape takes a press back. The clicks and strokes of the frame at the playhead
 * are drawn over the picture (`view.overlay`): a click that adds as a key, one that takes away as a tick, the one chosen or dragged as
 * the active key, and each stroke as a line.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { callEngine, type Clip, type Media, type OverlayPoint, type Timeline, type ViewOverlay, type ViewPointer } from '../../../engine';
import type { AiBridge } from '../../../ai/context';
import type { ViewerPicker } from '../../pickers';
import type { MaskClick, MaskStroke } from '../../../videoAiModel';
import { SHARES, clicksOn, inShares, nearestClick, strokePoints, strokesOn, type Mask, type PlacedClick } from './mask';
import type { MaskPage } from './page';
import { canvasOf, maskable, placedAt, sharesOf, sourceFrameOf, type Placed } from './place';

/** The tools of the palette on the viewer: the two click tools and the two paint tools (p. 3207). */
export type MaskTool = 'click_add' | 'click_subtract' | 'paint_add' | 'paint_subtract';
export const MASK_TOOLS: readonly MaskTool[] = ['click_add', 'click_subtract', 'paint_add', 'paint_subtract'];
export const isPaint = (tool: MaskTool): boolean => tool === 'paint_add' || tool === 'paint_subtract';
const adds = (tool: MaskTool): boolean => tool === 'click_add' || tool === 'paint_add';

/** How near a click the pointer must press to take it, in pixels of the screen. */
export const REACH_PX = 10;
/** How far apart the points of a stroke are kept, at least, in shares of the height of the picture. */
export const STROKE_STEP = 0.002;
/** The size of the brush, in shares of the height of the picture: at first, the least and the most (ours; the manual gives none). */
export const BRUSH = { first: 0.03, low: 0.005, high: 0.25 } as const;

/** Where a pointer is on the current clip: the source frame shown, its place in shares, its point on the canvas, and the clip's place there. */
export interface Seen { frame: number; shares: [number, number]; point: [number, number]; placed: Placed }
/** Why a press was not taken: the picture shown is not of the clip, or the press is beyond the shares that a click may have. */
export type Unseen = 'elsewhere' | 'outside';

/** What the tools are of: the timeline shown, its current clip, the clip's media, and the playhead (a frame of the timeline). */
export interface MaskWhere { timeline: Timeline; clip: Clip; media: Media; frame: number }

/** Where a pointer of the viewer is on the current clip; none where it is on no picture. */
export function seenOf(pointer: ViewPointer, where: MaskWhere): Seen | Unseen | null {
  if (pointer.x === null || pointer.y === null) return null;
  const { timeline, clip, media } = where;
  if (pointer.snapshot && pointer.snapshot.timeline !== timeline.id) return 'elsewhere';
  const frame = pointer.snapshot?.frame ?? where.frame;
  if (frame < clip.start || frame >= clip.start + clip.length || !maskable(clip, media)) return 'elsewhere';
  const canvas = pointer.snapshot?.canvas ?? [timeline.width, timeline.height];
  const placed = placedAt(clip, media, timeline.rate, canvas, frame);
  if (placed === null) return 'elsewhere';
  const shares = sharesOf(placed, [pointer.x, pointer.y]);
  if (!inShares(shares[0], shares[1])) return 'outside';
  return { frame: sourceFrameOf(clip, media, timeline.rate, frame), shares, point: [pointer.x, pointer.y], placed };
}

/** How far from a point of the canvas the pointer may be to take it, in pixels of the canvas, as the picture is shown. */
export function reachOf(pointer: ViewPointer): number {
  const map = pointer.presentation?.map;
  return map && map.dest[2] > 0 ? (REACH_PX * map.picture[0]) / map.dest[2] : REACH_PX;
}

/**
 * A press of a tool on the picture, as it goes. A click pressed on is moved by as much as the pointer has gone from where it pressed
 * (`from`), from where the click was (`origin`), so that it does not jump to the pointer.
 */
export type Gesture =
  | { kind: 'click'; frame: number; at: [number, number] }
  | { kind: 'move'; frame: number; object: string; index: number; origin: [number, number]; from: [number, number]; at: [number, number]; moved: boolean }
  | { kind: 'paint'; frame: number; drawn: [number, number][] };

/** What a press made, once it is let go. */
export type Done =
  | { kind: 'click'; click: MaskClick }
  | { kind: 'moved'; object: string; index: number; x: number; y: number }
  | { kind: 'chose'; object: string; index: number }
  | { kind: 'stroke'; stroke: MaskStroke };

/** The press that a tool begins where the pointer is: on a click of the frame, that click; else a new click, or a stroke. */
export function begun(tool: MaskTool, seen: Seen, near: PlacedClick | null): Gesture {
  if (isPaint(tool)) return { kind: 'paint', frame: seen.frame, drawn: [seen.shares] };
  if (near !== null) {
    const origin: [number, number] = [near.click.x, near.click.y];
    return { kind: 'move', frame: seen.frame, object: near.object, index: near.index, origin, from: seen.shares, at: origin, moved: false };
  }
  return { kind: 'click', frame: seen.frame, at: seen.shares };
}

/**
 * A press as the pointer moves on: a click dragged by as much as the pointer went (moved once the pointer is elsewhere than where it
 * pressed), a stroke drawn on; a new click stays where it was pressed.
 */
export function went(gesture: Gesture, seen: Seen): Gesture {
  if (gesture.kind === 'move') {
    const [dx, dy] = [seen.shares[0] - gesture.from[0], seen.shares[1] - gesture.from[1]];
    const moved = gesture.moved || dx !== 0 || dy !== 0;
    // A click dragged beyond the picture stays at the edge of what the engine takes.
    const kept = (value: number) => Math.min(SHARES[1], Math.max(SHARES[0], value));
    return { ...gesture, at: [kept(gesture.origin[0] + dx), kept(gesture.origin[1] + dy)], moved };
  }
  if (gesture.kind === 'paint') return { ...gesture, drawn: [...gesture.drawn, seen.shares] };
  return gesture;
}

/** What a press makes as it is let go, by the tool that began it and the brush's size. */
export function ended(gesture: Gesture, tool: MaskTool, brush: number): Done {
  if (gesture.kind === 'click') return { kind: 'click', click: { frame: gesture.frame, x: gesture.at[0], y: gesture.at[1], add: adds(tool) } };
  if (gesture.kind === 'move') {
    return gesture.moved ? { kind: 'moved', object: gesture.object, index: gesture.index, x: gesture.at[0], y: gesture.at[1] }
      : { kind: 'chose', object: gesture.object, index: gesture.index };
  }
  return { kind: 'stroke', stroke: { frame: gesture.frame, add: adds(tool), size: brush, points: strokePoints(gesture.drawn, STROKE_STEP) } };
}

/** What the tools need of the palette: whether one takes the pointer, which, the mask as it is and the object chosen, and what to do. */
export interface MaskToolGiven {
  page: MaskPage | null;
  where: MaskWhere | null;
  /** Whether a tool takes the viewer's pointer now: the palette is shown, can mask the clip, and a tool is chosen. */
  on: boolean;
  tool: MaskTool;
  mask: Mask | null;
  chosen: string | null;
  brush: number;
  onDone(done: Done): void;
  onUnseen(why: Unseen): void;
}

/**
 * The tool of the palette on the viewer: it takes the pointer while `on`, and reads each press into what it makes (`onDone`). What a
 * press makes as it goes (a click dragged, a stroke drawn) is given back to be drawn.
 */
export function useMaskTool(given: MaskToolGiven): Gesture | null {
  const [live, setLive] = useState<Gesture | null>(null);
  const gesture = useRef<Gesture | null>(null);
  const now = useRef(given);
  now.current = given;
  const drop = useCallback(() => { gesture.current = null; setLive(null); }, []);
  const onPointer = useCallback((pointer: ViewPointer) => {
    const at = now.current;
    if (at.where === null || !at.on) return;
    if (pointer.kind === 'cancel') { drop(); return; }
    const going = gesture.current;
    if (pointer.kind === 'down') {
      if (pointer.button !== 'left') return;
      const seen = seenOf(pointer, at.where);
      if (seen === null) return;
      if (typeof seen === 'string') { at.onUnseen(seen); return; }
      const reach = reachOf(pointer);
      const near = isPaint(at.tool) ? null : nearestClick(at.mask, seen.frame, (click) => {
        const [x, y] = canvasOf(seen.placed, [click.x, click.y]);
        return Math.hypot(x - seen.point[0], y - seen.point[1]);
      }, reach, at.chosen);
      gesture.current = begun(at.tool, seen, near);
      setLive(gesture.current);
      return;
    }
    if (going === null) return;
    const seen = seenOf(pointer, at.where);
    if (pointer.kind === 'move') {
      if (seen === null || typeof seen === 'string' || seen.frame !== going.frame) return;
      gesture.current = went(going, seen);
      setLive(gesture.current);
      return;
    }
    if (pointer.kind === 'up' && pointer.button === 'left') {
      const last = seen !== null && typeof seen !== 'string' && seen.frame === going.frame ? went(going, seen) : going;
      drop();
      at.onDone(ended(last, at.tool, at.brush));
    }
  }, [drop]);
  const picker = useMemo<ViewerPicker>(() => ({ cursor: 'crosshair', onPointer }), [onPointer]);
  const take = given.page?.take;
  const leave = given.page?.leave;
  useEffect(() => {
    if (!given.on || !take || !leave) return undefined;
    take(picker);
    return () => leave(picker);
  }, [given.on, take, leave, picker]);
  // A tool put away or another one chosen (another palette, a clip that cannot be masked) takes the press back.
  useEffect(() => { drop(); }, [given.on, given.tool, drop]);
  // Escape while a press goes on takes it back.
  useEffect(() => {
    if (live === null) return undefined;
    const escape = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      if (event.key !== 'Escape') return;
      event.preventDefault(); event.stopPropagation();
      drop();
    };
    window.addEventListener('keydown', escape, true);
    return () => window.removeEventListener('keydown', escape, true);
  }, [live, drop]);
  return live;
}

/** The marks of a mask over the picture at a source frame (`view.overlay`): none where there is nothing to draw. */
export function overlayOf(placed: Placed, mask: Mask | null, frame: number, live: Gesture | null, chosen: PlacedClick | null): ViewOverlay | null {
  const at = (x: number, y: number): OverlayPoint => {
    const [cx, cy] = canvasOf(placed, [x, y]);
    return [cx, cy];
  };
  const moving = live?.kind === 'move' && live.frame === frame ? live : null;
  const isActive = (click: PlacedClick) => (moving !== null ? moving.object === click.object && moving.index === click.index
    : chosen !== null && chosen.object === click.object && chosen.index === click.index);
  const clicks = clicksOn(mask, frame);
  const keys = clicks.filter(each => each.click.add && !isActive(each)).map(each => at(each.click.x, each.click.y));
  const ticks = clicks.filter(each => !each.click.add && !isActive(each)).map(each => at(each.click.x, each.click.y));
  const active = clicks.filter(isActive).map(each => (moving !== null ? at(moving.at[0], moving.at[1]) : at(each.click.x, each.click.y)));
  const lines = strokesOn(mask, frame).filter(stroke => stroke.points.length > 1).map(stroke => stroke.points.map(([x, y]) => at(x, y)));
  if (live?.kind === 'paint' && live.frame === frame && live.drawn.length > 1) lines.push(live.drawn.map(([x, y]) => at(x, y)));
  const dots = [{ kind: 'tick' as const, at: ticks }, { kind: 'key' as const, at: keys }, { kind: 'active' as const, at: active }].filter(each => each.at.length > 0);
  if (dots.length === 0 && lines.length === 0) return null;
  return { canvas: [placed.canvas[0], placed.canvas[1]], lines, dots };
}

/**
 * The marks of the mask over the viewer, sent whenever they change while the palette can mask the clip, and taken away once they are
 * not drawn any more (another page's marks are left as they are where this one drew none).
 */
export function useMaskOverlay({ bridge, session, where, mask, frame, live, chosen, suspended }: {
  suspended?: boolean;
  bridge: AiBridge; session: number; where: MaskWhere | null; mask: Mask | null; frame: number | null; live: Gesture | null; chosen: PlacedClick | null;
}): void {
  const placed = where === null ? null : placedAt(where.clip, where.media, where.timeline.rate, [where.timeline.width, where.timeline.height], where.frame);
  const drawn = placed === null || frame === null ? null : overlayOf(placed, mask, frame, live, chosen);
  const written = drawn === null ? '' : JSON.stringify(drawn);
  const drew = useRef(false);
  useEffect(() => {
    if (session <= 0) return;
    if (suspended) { drew.current = false; return; }
    if (written === '') {
      if (!drew.current) return;
      drew.current = false;
      void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: null }, { expectedSession: session }).catch(() => {});
      return;
    }
    drew.current = true;
    void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: JSON.parse(written) as ViewOverlay }, { expectedSession: session }).catch(() => {});
  }, [bridge, session, written, suspended]);
  useEffect(() => () => {
    if (!drew.current) return;
    drew.current = false;
    void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: null }, { expectedSession: session }).catch(() => {});
  }, [bridge, session]);
}
