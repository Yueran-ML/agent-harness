import { onMac } from '../../app/system';
import type { MulticamGrid } from '../engine';

/**
 * The Multicam Viewer as the page works it out (Reference Manual 20, pp. 896–898): which cell of the grid a point of its picture
 * is in, which angle that cell shows, what a choice of an angle sends, and the keys of DaVinci Resolve for it. The engine draws
 * the grid in the view of the source monitor and tells what it shows (`multicam` of the state of the timeline monitor).
 */

/** What a click on an angle switches: the picture and the sound of the clip, its picture alone, or its sound alone (p. 896). */
export type MulticamWhich = 'both' | 'video' | 'audio';

/**
 * The edit that a choice of an angle sends (PROTOCOL.md, Edits: `switch_angle`, `cut_angle`), as `transaction.apply` takes it. The
 * timeline's own type of edits gains these on another branch; this one is the viewer's, to be joined with it there.
 */
export type AngleEdit =
  | { edit: 'switch_angle'; timeline: string; clips: string[]; angle: number; which: MulticamWhich; linked: boolean }
  | { edit: 'cut_angle'; timeline: string; clips: string[]; at: number; angle: number; which: MulticamWhich; linked: boolean };
export const WHICH: readonly MulticamWhich[] = ['both', 'video', 'audio'];

/** The sides of the grid offered: 1 × 1 to 3 × 3, and 4 × 4 only where the setting allows it, until it is measured (Q13). */
export const gridSides = (large: boolean): number[] => (large ? [1, 2, 3, 4] : [1, 2, 3]);

/**
 * The cell of a grid `side` cells a side that the point (x, y) of its picture `width` × `height` is in, in reading order: null
 * outside it. The point is in pixels of the picture, as `view.pointer` tells it.
 */
export function cellAt(side: number, x: number, y: number, width: number, height: number): number | null {
  if (side < 1 || width <= 0 || height <= 0 || x < 0 || y < 0 || x >= width || y >= height) return null;
  const column = Math.min(side - 1, Math.floor((x * side) / width));
  const row = Math.min(side - 1, Math.floor((y * side) / height));
  return row * side + column;
}

/** The angle that cell `cell` of the page shown has, by its place in the table of the multicam clip; null where it has none. */
export const angleOfCell = (grid: MulticamGrid, cell: number): number | null => grid.cells[cell] ?? null;

/**
 * What choosing angle `angle` sends for the clip under the playhead (and those linked to it), `which` of it as the three-state
 * switch says: while playing, a cut at the frame shown and the angle from there on (`cut_angle`), as a click on the viewer does as
 * the timeline plays on (p. 897); paused, or where `switchOnly` (Alt, as Option does in DaVinci Resolve), the angle of the whole
 * clip (`switch_angle`). Nothing where no clip is under the playhead, where the angle is not there, or where it is the one shown
 * already and nothing would change.
 */
export function angleEdit(grid: MulticamGrid, timeline: string, angle: number, how: { which: MulticamWhich; playing: boolean; frame: number; switchOnly: boolean }): AngleEdit | null {
  if (grid.clip === null || angle < 0 || angle >= grid.angles.length) return null;
  const same = how.which === 'video' ? grid.active === angle
    : how.which === 'audio' ? grid.audio === null || grid.audio === angle
      : grid.active === angle && (grid.audio === null || grid.audio === angle);
  if (same) return null;
  if (how.playing && !how.switchOnly) {
    return { edit: 'cut_angle', timeline, clips: [grid.clip], at: how.frame, angle, which: how.which, linked: true };
  }
  return { edit: 'switch_angle', timeline, clips: [grid.clip], angle, which: how.which, linked: true };
}

/** What a key asks of the Multicam Viewer (p. 898, with Ctrl in place of Command and Alt in place of Option). */
export type MulticamKey =
  | { kind: 'angle'; cell: number; switchOnly: boolean }
  | { kind: 'step'; by: -1 | 1 }
  | { kind: 'which'; which: MulticamWhich }
  | { kind: 'page'; by: -1 | 1 };

/**
 * The key that `event` is, as the Multicam Viewer takes it: 1–9 cut and switch to the cell of that number, Alt+1–9 switch only;
 * Ctrl+Shift+←/→ the angle before or after, on a Mac with ⌘ in the place of Ctrl but not besides it (⇧⌘←/→);
 * Alt+Shift+[ ] \ what a click switches; Alt+Shift+←/→ the page. The keys 1–9 are told (`angle`) but not taken by the viewer's
 * listener: the timeline takes them as Multicam Cut and Multicam Switch (another branch).
 */
export function multicamKey(event: { key: string; code?: string; shift: boolean; ctrl: boolean; alt: boolean; meta: boolean }): MulticamKey | null {
  const digit = /^(?:Digit|Numpad)([1-9])$/.exec(event.code ?? '')?.[1] ?? (/^[1-9]$/.test(event.key) ? event.key : null);
  if (digit !== null && !event.ctrl && !event.meta && !event.shift) return { kind: 'angle', cell: Number(digit) - 1, switchOnly: event.alt };
  const arrow = event.key === 'ArrowLeft' ? -1 : event.key === 'ArrowRight' ? 1 : null;
  if (arrow !== null && event.shift && (onMac() ? event.ctrl !== event.meta : event.ctrl && !event.meta) && !event.alt) return { kind: 'step', by: arrow };
  if (arrow !== null && event.shift && event.alt && !event.ctrl && !event.meta) return { kind: 'page', by: arrow };
  if (event.shift && event.alt && !event.ctrl && !event.meta) {
    // By the place of the key, whatever Shift makes it write: [ ] and \ of a US keyboard.
    const which = event.code === 'BracketLeft' ? 'both' : event.code === 'BracketRight' ? 'video' : event.code === 'Backslash' ? 'audio'
      : event.key === '{' || event.key === '[' ? 'both' : event.key === '}' || event.key === ']' ? 'video' : event.key === '|' || event.key === '\\' ? 'audio' : null;
    if (which !== null) return { kind: 'which', which };
  }
  return null;
}

/** The angle before or after the one that the clip shows, going round at the ends; the first where it shows none. */
export function stepAngle(grid: MulticamGrid, by: -1 | 1): number | null {
  const count = grid.angles.length;
  if (count === 0 || grid.clip === null) return null;
  const from = grid.active ?? (by > 0 ? -1 : 0);
  return (((from + by) % count) + count) % count;
}

/** The page `by` pages from the one shown, within the pages there are. */
export const turnPage = (grid: MulticamGrid, by: -1 | 1): number => Math.max(0, Math.min(grid.pages - 1, grid.page + by));

/** What is kept of the viewer between sessions: the side of its grid, what a click switches, and whether 4 × 4 is offered. */
export interface MulticamKept { side: number; which: MulticamWhich; large: boolean }
export const MULTICAM_KEY = 'columbina.multicamViewer';
const KEPT_DEFAULT: MulticamKept = { side: 2, which: 'both', large: false };

/** What was kept, as far as it is whole; the default for the rest. */
export function readKept(raw: string | null): MulticamKept {
  let kept: unknown = null;
  try { kept = JSON.parse(raw ?? 'null'); } catch { kept = null; }
  if (kept === null || typeof kept !== 'object') return KEPT_DEFAULT;
  const { side, which, large } = kept as Partial<Record<keyof MulticamKept, unknown>>;
  const allowed = large === true;
  return {
    large: allowed,
    side: typeof side === 'number' && gridSides(allowed).includes(side) ? side : KEPT_DEFAULT.side,
    which: typeof which === 'string' && (WHICH as readonly string[]).includes(which) ? which as MulticamWhich : KEPT_DEFAULT.which,
  };
}
