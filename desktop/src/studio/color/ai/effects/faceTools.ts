/**
 * What the Face Refinement panel does on the viewer (Reference Manual 20, pp. 3535–3536; video spec §3.9, §16.2): the boxes of the
 * faces that Detect Faces in Frame found, drawn over the picture, and a click in one, which chooses its face; and, with Interpolate
 * (Keyframed) on, the points of the face moved by hand at the source frame shown (the effect's `corrections`: a landmark of the mesh
 * at a source frame, put at a place in shares of the upright picture). A press near a point moved at that frame drags it from where it
 * is; a press elsewhere puts the point chosen in the panel there, and drags it. What a press makes is sent once it is let go, as one
 * step; Escape, or the pointer lost, takes it back.
 *
 * The page has no picture of the mesh itself: the engine keeps it in the series `face` and draws its outlines with Show Overlay. So a
 * point that was not moved by hand is moved by its name (`FACE_POINTS`, the numbers of MediaPipe's Face Mesh of 478 points; right and
 * left are the person's own), put where the user shows it; the points moved already at the frame are drawn as marks and taken again.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { ColorAiLabel } from '../../../../messages/colorAi';
import type { AiBridge } from '../../../ai/context';
import { callEngine, type OverlayPoint, type ViewOverlay, type ViewPointer } from '../../../engine';
import type { ShareRect } from '../../../videoAiEngine';
import type { FaceKey, FacePick } from '../../../videoAiModel';
import type { ViewerPicker } from '../../pickers';
import { canvasOf, placedAt, sharesOf, sourceFrameOf, type EffectPage, type EffectWhere, type Placed, type Point } from './effectPage';

/** The most points of a face that are kept moved by hand, as the engine keeps them (`grade::ai::MOST_CORRECTIONS`). */
export const MOST_CORRECTIONS = 4096;
/** How many points the mesh of a face has: a point moved by hand is one of them, numbered from 0. */
export const LANDMARKS = 478;
/** The least and the most of a place, in shares of the upright picture: a little beyond its edges, as the engine takes them. */
export const SHARES = [-0.1, 1.1] as const;
/** How near a point moved by hand a press must be to take it, in pixels of the screen (ours; the manual gives none). */
export const REACH_PX = 10;

/** The points of the mesh of a face that the panel moves by their names, by their numbers in the mesh. */
export const FACE_POINTS = [
  { landmark: 10, label: 'Forehead Top' },
  { landmark: 152, label: 'Chin Bottom' },
  { landmark: 1, label: 'Nose Tip' },
  { landmark: 168, label: 'Nose Bridge' },
  { landmark: 33, label: 'Right Eye, Outer Corner' },
  { landmark: 133, label: 'Right Eye, Inner Corner' },
  { landmark: 159, label: 'Right Eye, Top' },
  { landmark: 145, label: 'Right Eye, Bottom' },
  { landmark: 468, label: 'Right Pupil' },
  { landmark: 263, label: 'Left Eye, Outer Corner' },
  { landmark: 362, label: 'Left Eye, Inner Corner' },
  { landmark: 386, label: 'Left Eye, Top' },
  { landmark: 374, label: 'Left Eye, Bottom' },
  { landmark: 473, label: 'Left Pupil' },
  { landmark: 107, label: 'Right Brow, Inner End' },
  { landmark: 105, label: 'Right Brow, Middle' },
  { landmark: 70, label: 'Right Brow, Outer End' },
  { landmark: 336, label: 'Left Brow, Inner End' },
  { landmark: 334, label: 'Left Brow, Middle' },
  { landmark: 300, label: 'Left Brow, Outer End' },
  { landmark: 61, label: 'Mouth, Right Corner' },
  { landmark: 291, label: 'Mouth, Left Corner' },
  { landmark: 0, label: 'Upper Lip, Top' },
  { landmark: 13, label: 'Upper Lip, Bottom' },
  { landmark: 14, label: 'Lower Lip, Top' },
  { landmark: 17, label: 'Lower Lip, Bottom' },
  { landmark: 234, label: 'Right Cheek' },
  { landmark: 454, label: 'Left Cheek' },
] as const satisfies readonly { landmark: number; label: ColorAiLabel }[];
/** The point chosen at first: the tip of the nose. */
export const FIRST_POINT = 1;

/** The name of a point of the mesh, where the panel names it. */
export function pointLabel(landmark: number): ColorAiLabel | null {
  return FACE_POINTS.find(each => each.landmark === landmark)?.label ?? null;
}

// --- The faces found in a frame.

/** A face that `face.detect` found: its box in shares of the upright picture, and how surely it is one. */
export interface DetectedFace { rect: ShareRect; score: number }
/** The faces found at a frame of the timeline, which shows the source frame `source`. */
export interface Detected { frame: number; source: number; faces: readonly DetectedFace[] }

/** Whether something that the engine answered is a face: a box of four numbers and a score. */
export function isDetectedFace(value: unknown): value is DetectedFace {
  if (value === null || typeof value !== 'object') return false;
  const { rect, score } = value as { rect?: unknown; score?: unknown };
  return Array.isArray(rect) && rect.length === 4 && rect.every(each => typeof each === 'number' && Number.isFinite(each))
    && typeof score === 'number';
}

/** The face whose box holds a place, by its place in the list; of two, the smaller box; none where no box holds it. */
export function faceAt(faces: readonly DetectedFace[], at: Point): number | null {
  let found: number | null = null;
  let least = Number.POSITIVE_INFINITY;
  for (let index = 0; index < faces.length; index += 1) {
    const [x, y, width, height] = faces[index].rect;
    if (at[0] < x || at[0] > x + width || at[1] < y || at[1] > y + height) continue;
    if (width * height < least) {
      least = width * height;
      found = index;
    }
  }
  return found;
}

/** A share held within `SHARES` and kept to six decimals. */
export function heldShare(value: number): number {
  const kept = Math.min(SHARES[1], Math.max(SHARES[0], value));
  return Math.round(kept * 1e6) / 1e6;
}

/** A place held within `SHARES`. */
export const heldShares = (point: Point): [number, number] => [heldShare(point[0]), heldShare(point[1])];

/** The face chosen in a box: the middle of the box at the source frame where it was found. */
export function pickOf(face: DetectedFace, source: number): FacePick {
  const [x, y, width, height] = face.rect;
  return { frame: source, point: heldShares([x + width / 2, y + height / 2]) };
}

/** The box of the face chosen, among those found, where it was chosen at the source frame that they were found at; none otherwise. */
export function chosenAmong(detected: Detected, face: FacePick | null | undefined): number | null {
  if (face === null || face === undefined || face.frame !== detected.source) return null;
  return faceAt(detected.faces, face.point);
}

// --- The points moved by hand.

/** The points moved by hand at a source frame. */
export function keysAt(corrections: readonly FaceKey[], frame: number): FaceKey[] {
  return corrections.filter(key => key.frame === frame);
}

const byFrameAndPoint = (a: FaceKey, b: FaceKey) => a.frame - b.frame || a.landmark - b.landmark;

/**
 * The points moved by hand with `key` put among them, in place of the same point at the same frame, in the order of their frames and
 * points; none where that would keep more than `MOST_CORRECTIONS`.
 */
export function withKey(corrections: readonly FaceKey[], key: FaceKey): FaceKey[] | null {
  const others = corrections.filter(each => each.frame !== key.frame || each.landmark !== key.landmark);
  if (others.length >= MOST_CORRECTIONS) return null;
  return [...others, { frame: key.frame, landmark: key.landmark, at: [key.at[0], key.at[1]] as [number, number] }].sort(byFrameAndPoint);
}

/** The points moved by hand but those of a source frame. */
export function withoutKeysAt(corrections: readonly FaceKey[], frame: number): FaceKey[] {
  return corrections.filter(key => key.frame !== frame);
}

/** The source frames at which points are moved by hand, each once, in their order. */
export function keyFramesOf(corrections: readonly FaceKey[]): number[] {
  return [...new Set(corrections.map(key => key.frame))].sort((a, b) => a - b);
}

/** The source frame of the next points moved by hand after `frame` (`1`), or before it (`-1`); none where there is none. */
export function nextKeyFrame(corrections: readonly FaceKey[], frame: number, direction: 1 | -1): number | null {
  const frames = keyFramesOf(corrections);
  if (direction === 1) return frames.find(each => each > frame) ?? null;
  for (let at = frames.length - 1; at >= 0; at -= 1) if (frames[at] < frame) return frames[at];
  return null;
}

/** The point moved by hand nearest a point of the canvas, within `reach` pixels of the canvas; none beyond. */
export function nearestKey(keys: readonly FaceKey[], placed: Placed, point: Point, reach: number): FaceKey | null {
  let found: FaceKey | null = null;
  let best = reach;
  for (const key of keys) {
    const [x, y] = canvasOf(placed, key.at);
    const distance = Math.hypot(x - point[0], y - point[1]);
    if (distance <= best) {
      best = distance;
      found = key;
    }
  }
  return found;
}

/** How far from a point of the canvas a press may be to take it, in pixels of the canvas, as the picture is shown on the screen. */
export function reachOf(pointer: ViewPointer): number {
  const map = pointer.presentation?.map;
  return map && map.dest[2] > 0 ? (REACH_PX * map.picture[0]) / map.dest[2] : REACH_PX;
}

// --- The pointer on the picture.

/** Where a pointer is on the current clip: the frame of the timeline and the source frame shown, its place in shares, and on the canvas. */
export interface FaceSeen { frame: number; source: number; shares: [number, number]; point: [number, number]; placed: Placed }

/**
 * Where a pointer of the viewer is on the picture of the clip that a panel works on, at the frame of the timeline that the picture
 * shown is of (the playhead where the pointer does not say); none where it is on no picture, or on another timeline or clip.
 */
export function faceSeenOf(pointer: ViewPointer, where: EffectWhere, playhead: number): FaceSeen | null {
  if (pointer.x === null || pointer.y === null) return null;
  const { timeline, clip, media } = where;
  if (pointer.snapshot && pointer.snapshot.timeline !== timeline.id) return null;
  const frame = pointer.snapshot?.frame ?? playhead;
  if (frame < clip.start || frame >= clip.start + clip.length) return null;
  const canvas: Point = pointer.snapshot?.canvas ?? [timeline.width, timeline.height];
  const placed = placedAt(clip, media, timeline.rate, canvas, frame);
  if (placed === null) return null;
  const point: [number, number] = [pointer.x, pointer.y];
  return { frame, source: sourceFrameOf(clip, media, timeline.rate, frame), shares: sharesOf(placed, point), point, placed };
}

// --- What is drawn over the picture (`view.overlay`).

const cornersOf = ([x, y, width, height]: ShareRect): [number, number][] => [[x, y], [x + width, y], [x + width, y + height], [x, y + height]];

/** A place in shares as a point of the canvas of a clip laid on it. */
const onCanvas = (placed: Placed) => (shares: Point): OverlayPoint => {
  const [x, y] = canvasOf(placed, shares);
  return [x, y];
};

/** The boxes of the faces found, each closed, with the corners of the box of the face chosen marked as active and the others as keys. */
export function boxesOverlay(placed: Placed, faces: readonly DetectedFace[], chosen: number | null): ViewOverlay | null {
  if (faces.length === 0) return null;
  const at = onCanvas(placed);
  const lines = faces.map((face) => {
    const corners = cornersOf(face.rect).map(at);
    return [...corners, corners[0]];
  });
  const others = faces.flatMap((face, index) => (index === chosen ? [] : cornersOf(face.rect).map(at)));
  const picked = chosen === null || chosen < 0 || chosen >= faces.length ? [] : cornersOf(faces[chosen].rect).map(at);
  const dots = [{ kind: 'key' as const, at: others }, { kind: 'active' as const, at: picked }].filter(each => each.at.length > 0);
  return { canvas: [placed.canvas[0], placed.canvas[1]], lines, dots };
}

/** The points moved by hand at the frame shown, as keys, and the one being dragged as the active key; none where there is none. */
export function keysOverlay(placed: Placed, keys: readonly FaceKey[], live: FaceKey | null): ViewOverlay | null {
  const at = onCanvas(placed);
  const resting = keys.filter(key => live === null || key.landmark !== live.landmark);
  const dots = [
    { kind: 'key' as const, at: resting.map(key => at(key.at)) },
    { kind: 'active' as const, at: live === null ? [] : [at(live.at)] },
  ].filter(each => each.at.length > 0);
  if (dots.length === 0) return null;
  return { canvas: [placed.canvas[0], placed.canvas[1]], lines: [], dots };
}

/**
 * The marks of a panel over the viewer (`view.overlay`), sent whenever they change, and taken away once the panel draws none or is
 * gone (another part's marks are left as they are where this one drew none).
 */
export function useViewOverlay(bridge: AiBridge, session: number, overlay: ViewOverlay | null): void {
  const written = overlay === null ? '' : JSON.stringify(overlay);
  const drew = useRef(false);
  useEffect(() => {
    if (session <= 0) return;
    if (written === '') {
      if (!drew.current) return;
      drew.current = false;
      void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: null }, { expectedSession: session }).catch(() => {});
      return;
    }
    drew.current = true;
    void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: JSON.parse(written) as ViewOverlay }, { expectedSession: session })
      .catch(() => {});
  }, [bridge, session, written]);
  useEffect(() => () => {
    if (!drew.current) return;
    drew.current = false;
    void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: null }, { expectedSession: session }).catch(() => {});
  }, [bridge, session]);
}

// --- The tool on the viewer.

/** What a press on the picture does: choose a face among the boxes found, or move a point of the face chosen. */
export type FaceToolMode = 'pick' | 'keys';

/** What the tool needs of the panel. */
export interface FaceToolGiven {
  page: EffectPage | null;
  where: EffectWhere | null;
  /** What a press does; none, and the tool has not the pointer. */
  mode: FaceToolMode | null;
  detected: Detected | null;
  corrections: readonly FaceKey[];
  /** The point that a press away from the points moved at the frame puts. */
  landmark: number;
  onPick(index: number): void;
  onKey(key: FaceKey): void;
  /** A press that chose no face: outside every box. */
  onMissed(): void;
}

/** A press of the tool as it goes: the frame of the timeline that it is on, the point dragged, and how far it was pressed from it. */
interface Press { frame: number; key: FaceKey; offset: [number, number] }

/**
 * The tool of the Face Refinement panel on the viewer: it takes the pointer while it has a mode, and reads each press into what it
 * makes. The point being dragged is given back, to be drawn.
 */
export function useFaceTool(given: FaceToolGiven): FaceKey | null {
  const [live, setLive] = useState<FaceKey | null>(null);
  const press = useRef<Press | null>(null);
  const now = useRef(given);
  now.current = given;
  const drop = useCallback(() => {
    press.current = null;
    setLive(null);
  }, []);
  const onPointer = useCallback((pointer: ViewPointer) => {
    const at = now.current;
    if (at.where === null || at.mode === null) return;
    if (pointer.kind === 'cancel') {
      drop();
      return;
    }
    const playhead = at.page?.frame ?? at.where.clip.start;
    if (pointer.kind === 'down') {
      if (pointer.button !== 'left') return;
      const seen = faceSeenOf(pointer, at.where, playhead);
      if (seen === null) return;
      if (at.mode === 'pick') {
        const index = at.detected === null || at.detected.frame !== seen.frame ? null : faceAt(at.detected.faces, seen.shares);
        if (index === null) at.onMissed();
        else at.onPick(index);
        return;
      }
      const near = nearestKey(keysAt(at.corrections, seen.source), seen.placed, seen.point, reachOf(pointer));
      const offset: [number, number] = near === null ? [0, 0] : [near.at[0] - seen.shares[0], near.at[1] - seen.shares[1]];
      const key: FaceKey = { frame: seen.source, landmark: near?.landmark ?? at.landmark, at: heldShares(near === null ? seen.shares : near.at) };
      press.current = { frame: seen.frame, key, offset };
      setLive(key);
      return;
    }
    const going = press.current;
    if (going === null) return;
    const seen = faceSeenOf(pointer, at.where, playhead);
    const moved: FaceKey = seen !== null && seen.frame === going.frame
      ? { ...going.key, at: heldShares([seen.shares[0] + going.offset[0], seen.shares[1] + going.offset[1]]) } : going.key;
    if (pointer.kind === 'move') {
      press.current = { ...going, key: moved };
      setLive(moved);
      return;
    }
    if (pointer.kind === 'up' && pointer.button === 'left') {
      drop();
      at.onKey(moved);
    }
  }, [drop]);
  const picker = useMemo<ViewerPicker>(() => ({ cursor: 'crosshair', onPointer }), [onPointer]);
  const take = given.page?.take;
  const leave = given.page?.leave;
  const on = given.mode !== null && given.where !== null;
  useEffect(() => {
    if (!on || !take || !leave) return undefined;
    take(picker);
    return () => leave(picker);
  }, [on, take, leave, picker]);
  // The tool put away takes back a press that goes on.
  useEffect(() => { if (!on) drop(); }, [on, drop]);
  // Escape while a press goes on takes it back.
  useEffect(() => {
    if (live === null) return undefined;
    const escape = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      drop();
    };
    window.addEventListener('keydown', escape, true);
    return () => window.removeEventListener('keydown', escape, true);
  }, [live, drop]);
  return live;
}
