/**
 * The coarse drawing of a lane: what a track shows of its clips where they are too many and too
 * narrow to be an element each. A whole film in view is thousands of clips a few pixels wide, or
 * less than one: they are drawn into one canvas for the lane, as blocks in their colours, those
 * narrower than a few pixels run together where they touch.
 *
 * Here is what decides which lanes are drawn so (`drawings`), what is painted (`paintLane`) and
 * what a rubber band takes (`bandClips`). Nothing here knows what a clip shows: a thing on a lane
 * has an id, a start and a length, and whoever asks for a painting says in which colours.
 */
import type { Track } from '../engine';
import { laneIndex, laneRange, type Item } from './clipIndex';

/**
 * When a lane is drawn coarsely. All of them are counts of what the lane has in the window that
 * is drawn (two views wide, see `scrollWindow`), and pixels of the screen.
 *
 * - A lane goes coarse where it has more than `enterCount` things in the window and they have
 *   less than `enterPx` pixels each on average; it comes back where it has fewer than
 *   `leaveCount` or they have more than `leavePx` each. Things that follow one another fill the
 *   window, about 1900 pixels for a view of 956: more than sixty-four of them are under thirty
 *   pixels each, so on a lane as a film has it the count decides, and the width only keeps as
 *   elements a lane whose few things lie far apart. Under thirty-two pixels a clip shows a name of
 *   a letter or two and no gain line (`CLIP_DETAIL`): a block, which the canvas draws as well. A
 *   step of the zoom keys is a quarter: sixty-four things are fifty-one a step in, still more than
 *   forty-eight, and thirty-two pixels are forty, under forty-eight; so one step out and one step
 *   in never go from one drawing to the other and back.
 * - No lane with `enterCount` things or fewer in the window goes coarse of itself, however
 *   narrow they are: that many elements cost little, and a short timeline stays what it was at
 *   every zoom.
 * - Whatever the lanes say of themselves, the lanes that are drawn have no more than `budget`
 *   elements between them: where they would have more, the lanes with the most go coarse until
 *   they do not, and such a lane comes back only where there is room for it under `relief`.
 *
 * The budget is what keeps a draw near a frame of 60 Hz. Measured on the video of 8000 clips
 * (2026-11-21, jsdom, `large-project.perf.test.tsx`), 441 to 597 elements of the weight they had
 * then, 15 to 20 nodes each, drew a scroll or a zoom at 175 to 205 ms at the 95th percentile:
 * about 0.35 ms an element. At the widths of such a zoom, ten to seventy pixels, a clip is now one
 * to six nodes (by reading; eighteen only where it is 64 pixels wide or more, see `CLIP_DETAIL`),
 * and one that the window holds whole is not drawn again by a scroll. Taken at a fifth of the
 * cost, 0.07 ms (an estimate, until the perf test is run), 240 elements are 17 ms, a frame. 240
 * also holds every clip of the video with three minutes in the window (about 210, a hundred to
 * two hundred and thirty pixels each, where names are read), so that zoom stays all elements.
 */
export const COARSE = {
  enterPx: 32, leavePx: 48, enterCount: 64, leaveCount: 48, budget: 240, relief: 180,
  /** How near a press must be to something narrow to be a press on it, in pixels. */
  hitPx: 3,
  /** Things narrower than this many pixels of the canvas are run together where they touch. */
  narrowPx: 3,
} as const;

/** What a lane would cost drawn as elements: how many things it has in the window, and the pixels each has on average. */
export interface LaneLoad { id: string; count: number; each: number }

/** What a lane has in the frames `from`–`to` at `scale` pixels a frame. */
export function laneLoad(id: string, items: readonly Item[], from: number, to: number, scale: number): LaneLoad {
  const { first, end } = laneRange(items, from, to);
  const count = end - first;
  if (count === 0) return { id, count, each: Infinity };
  const index = laneIndex(items);
  const frames = Math.min(to, index.ends[end - 1]) - Math.max(from, index.starts[first]);
  return { id, count, each: frames * scale / count };
}

const NONE: ReadonlySet<string> = new Set();

/**
 * The lanes that are drawn coarsely, of those given: `before` are the ones that were, which is
 * what keeps a lane from going back and forth at a threshold. A lane that is `held` (one that a
 * pointer is pressed on) stays as it was. Where nothing changes, `before` itself is given back.
 */
export function drawings(before: ReadonlySet<string>, lanes: readonly LaneLoad[], held: ReadonlySet<string> = NONE): ReadonlySet<string> {
  const coarse = new Set<string>();
  // Lanes that were coarse and would come back, if there is room for them.
  const back: LaneLoad[] = [];
  let elements = 0;
  for (const lane of lanes) {
    const was = before.has(lane.id);
    if (held.has(lane.id)) { if (was) coarse.add(lane.id); else elements += lane.count; continue; }
    if (!was) {
      if (lane.count > COARSE.enterCount && lane.each < COARSE.enterPx) coarse.add(lane.id);
      else elements += lane.count;
    } else if (lane.count < COARSE.leaveCount || lane.each > COARSE.leavePx) back.push(lane);
    else coarse.add(lane.id);
  }
  // Over the budget: the lanes with the most go coarse until what is left is within it.
  if (elements > COARSE.budget) {
    const waiting = new Set(back);
    const fine = lanes.filter(lane => !coarse.has(lane.id) && !held.has(lane.id) && !waiting.has(lane)).sort((a, b) => b.count - a.count);
    for (const lane of fine) {
      if (elements <= COARSE.budget) break;
      coarse.add(lane.id);
      elements -= lane.count;
    }
  }
  // Then the lanes that would come back, the smallest first, each only while what is drawn as elements stays well under the
  // budget. In this order what is decided is settled: looked at again with nothing changed, no lane changes.
  back.sort((a, b) => a.count - b.count);
  for (const lane of back) {
    if (elements + lane.count <= COARSE.relief) elements += lane.count;
    else coarse.add(lane.id);
  }
  if (coarse.size === before.size && [...coarse].every(id => before.has(id))) return before;
  return coarse;
}

/** The colours of one kind of thing on a lane: what fills it, and its edge, which is also what a run of narrow ones is drawn in. */
export interface Tone { body: string; edge: string }

/** A mark on a coarse lane: a transition at its cut, or a marker of a clip. */
export interface Tick { at: number; color: string; where: 'middle' | 'top' }

/** The part of a 2D context that a lane is painted with. */
export interface Brush {
  fillStyle: string | CanvasGradient | CanvasPattern;
  globalAlpha: number;
  clearRect(x: number, y: number, width: number, height: number): void;
  fillRect(x: number, y: number, width: number, height: number): void;
}

export interface LanePainting {
  items: readonly Item[];
  /** The frame at the left edge of the canvas, and the pixels of the canvas that a frame takes. */
  from: number; perFrame: number;
  /** The size of the canvas, and how many of its pixels a pixel of the page takes. */
  width: number; height: number; ratio: number;
  /** The colours of a thing, whether it is chosen, and whether it is drawn dimmed (a clip that is off). */
  tone: (item: Item) => Tone;
  chosen: (item: Item) => boolean;
  dimmed?: (item: Item) => boolean;
  /** The colour of what is chosen. */
  chosenColor: string;
  ticks?: readonly Tick[];
}

/** How dim a clip that is off is drawn, as the style sheet draws one. */
const DIMMED = 0.4;

/**
 * Paint a lane: each thing in the canvas as a block in its colours with an edge, those narrower
 * than `COARSE.narrowPx` as a line in the colour of their edge, run together with the next where
 * they touch and are of one colour. What is chosen is outlined, or, where it is narrow, drawn
 * whole in the colour of the choice, over the run that it is in. Marks are drawn last. Returns
 * how many rectangles were filled, which says how much a run saved.
 */
export function paintLane(brush: Brush, painting: LanePainting): number {
  const { items, from, perFrame, width, height, ratio, tone, chosen, dimmed, chosenColor } = painting;
  const line = Math.max(1, Math.round(ratio));
  const top = Math.round(4 * ratio);
  const tall = Math.max(line, height - 2 * top);
  const narrow = Math.max(2, Math.round(COARSE.narrowPx * ratio));
  let filled = 0;
  const fill = (color: string, alpha: number, x: number, y: number, wide: number, high: number) => {
    const left = Math.max(0, x);
    const right = Math.min(width, x + wide);
    if (right <= left || high <= 0) return;
    brush.globalAlpha = alpha;
    brush.fillStyle = color;
    brush.fillRect(left, y, right - left, high);
    filled++;
  };
  brush.globalAlpha = 1;
  brush.clearRect(0, 0, width, height);
  const { first, end } = laneRange(items, from, from + width / perFrame);
  const picked: { x: number; wide: number }[] = [];
  let run: { x: number; to: number; color: string; alpha: number } | null = null;
  const flush = () => { if (run) fill(run.color, run.alpha, run.x, top, run.to - run.x, tall); run = null; };
  for (let at = first; at < end; at++) {
    const item = items[at];
    const x = Math.round((item.start - from) * perFrame);
    const wide = Math.round((item.start + item.length - from) * perFrame) - x;
    const colors = tone(item);
    const alpha = dimmed?.(item) ? DIMMED : 1;
    if (chosen(item)) picked.push({ x, wide });
    if (wide >= narrow) {
      flush();
      fill(colors.edge, alpha, x, top, wide, tall);
      if (wide > 2 * line && tall > 2 * line) fill(colors.body, alpha, x + line, top + line, wide - 2 * line, tall - 2 * line);
      continue;
    }
    const to = x + Math.max(1, wide);
    if (run && run.color === colors.edge && run.alpha === alpha && x <= run.to) run.to = Math.max(run.to, to);
    else { flush(); run = { x, to, color: colors.edge, alpha }; }
  }
  flush();
  for (const { x, wide } of picked) {
    if (wide < narrow) { fill(chosenColor, 1, x, top, Math.max(1, wide), tall); continue; }
    fill(chosenColor, 1, x, top, wide, line);
    fill(chosenColor, 1, x, top + tall - line, wide, line);
    fill(chosenColor, 1, x, top, line, tall);
    fill(chosenColor, 1, x + wide - line, top, line, tall);
  }
  for (const tick of painting.ticks ?? []) {
    const x = Math.round((tick.at - from) * perFrame);
    if (x < 0 || x >= width) continue;
    if (tick.where === 'top') fill(tick.color, 1, x - line, 0, 2 * line + 1, Math.round(6 * ratio));
    else fill(tick.color, 1, x - line, top + Math.round(tall / 2) - Math.round(5 * ratio), 2 * line, Math.round(10 * ratio));
  }
  brush.globalAlpha = 1;
  return filled;
}

/** Where the tracks of a timeline lie as they are drawn: in which order, and each from which pixel of the content down for how many. */
export interface TimelineLayout {
  tracks: readonly Track[];
  rows: ReadonlyMap<string, { top: number; height: number }>;
}

/** The track whose row holds the pixel `y` of the content, or undefined where none does (the ruler, or below the last). */
export function trackAtY(layout: TimelineLayout, y: number): string | undefined {
  for (let at = 0; at < layout.tracks.length; at++) {
    const row = layout.rows.get(layout.tracks[at].id);
    if (!row || y < row.top) continue;
    const next = layout.tracks[at + 1];
    const bottom = next ? layout.rows.get(next.id)?.top ?? row.top + row.height : row.top + row.height;
    if (y < Math.max(bottom, row.top + row.height)) return layout.tracks[at].id;
  }
  return undefined;
}

/** A rubber band: the frames it spans (places between frames too) and the pixels of the content from its top to its bottom. */
export interface Band { from: number; to: number; top: number; bottom: number }

/**
 * The clips that a rubber band takes: those of the tracks of picture and sound that it crosses
 * and that are not locked, which lie in its frames wholly or in part, track by track from the
 * top, each track's in their order. A band with no width takes what its line crosses.
 */
export function bandClips(layout: TimelineLayout, band: Band): string[] {
  const ids: string[] = [];
  for (const track of layout.tracks) {
    if (track.kind === 'subtitle' || track.locked) continue;
    const row = layout.rows.get(track.id);
    if (!row || row.top >= band.bottom || row.top + row.height <= band.top) continue;
    const { first, end } = laneRange(track.clips, band.from, Math.max(band.to, band.from + 1e-6));
    for (let at = first; at < end; at++) ids.push(track.clips[at].id);
  }
  return ids;
}
