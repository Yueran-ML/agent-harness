/**
 * The markers of a timeline and of its clips as the page draws and edits them (PROTOCOL.md,
 * "Markers"; `engine/crates/model/src/marker.rs`; DaVinci Resolve's markers, Reference Manual 20,
 * ch. 41, pp. 865–879).
 *
 * A marker of a timeline is at a frame of the timeline. A marker of a clip is at a place of the
 * source of the clip: ticks of its media, in the scale of the place where the clip begins in it,
 * or, of a title or a colour, a frame of the clip from its first. It is shown at the frame of the
 * timeline that shows that place (`markerFrame`, as `Clip::marker_frame` of the engine), and one
 * whose place the clip does not show is kept and not drawn.
 *
 * Nothing here changes a project: what the page does to a marker is an operation of the engine
 * (`add_marker`, `set_marker`, `remove_marker`, `set_markers`), written here and sent by the
 * timeline as every edit is, so that it is undone as every edit is.
 */
import type { Clip, ClipTrack, Marker, MarkerColor, NewMarker, Op, Rate, Timeline } from '../engine';
import { clipCourse } from '../retime';

/**
 * The colours of the sixteen markers. They are not of the theme: a marker is known by its colour
 * in every theme, as a label of a camera card is, so each is drawn with an outline that the theme
 * gives (`--marker-edge` in `timeline.css`), dark on a light surface and light on a dark one.
 */
export const MARKER_HEX: Readonly<Record<MarkerColor, string>> = {
  blue: '#3b82f6', cyan: '#22d3ee', green: '#22c55e', yellow: '#eab308', red: '#ef4444', pink: '#f472b6', purple: '#a855f7', fuchsia: '#d946ef',
  rose: '#fb7185', lavender: '#a5b4fc', sky: '#7dd3fc', mint: '#6ee7b7', lemon: '#fde047', sand: '#d6c7a1', cocoa: '#8b5e3c', cream: '#f5ecd7',
};

/** The name of a colour of a marker as DaVinci Resolve writes it, which is how the words name it: `Blue`. */
export const colorName = (color: MarkerColor) => `${color[0].toUpperCase()}${color.slice(1)}` as
  'Blue' | 'Cyan' | 'Green' | 'Yellow' | 'Red' | 'Pink' | 'Purple' | 'Fuchsia' | 'Rose' | 'Lavender' | 'Sky' | 'Mint' | 'Lemon' | 'Sand' | 'Cocoa' | 'Cream';

type Placed = Pick<Clip, 'source' | 'start' | 'length' | 'speed' | 'reverse' | 'retime'>;

/**
 * The frame of a clip, counted from its first, in which the place `at` of its source is on show
 * (`Clip::frame_showing`): the first of them where the clip shows the place more than once. Null
 * where the clip does not show the place.
 */
export function frameShowing(clip: Placed, at: number, rate: Rate): number | null {
  if (clip.source.kind !== 'media') return Number.isInteger(at) && at >= 0 && at < clip.length ? at : null;
  if (!Number.isSafeInteger(at)) return null;
  const course = clipCourse(clip);
  if (course === null) return null;
  const frame = course.frameOf(BigInt(at) - BigInt(clip.source.in.ticks), rate, clip.source.in.scale);
  return frame !== null && frame >= 0 && frame < clip.length ? frame : null;
}

/** The frame of the timeline at which a marker of a clip is shown (`Clip::marker_frame`), or null for one that the clip does not show. */
export function markerFrame(clip: Placed, marker: Pick<Marker, 'at'>, rate: Rate): number | null {
  const frame = frameShowing(clip, marker.at, rate);
  return frame === null ? null : clip.start + frame;
}

/**
 * The place of its source that a clip shows at `frame` of the timeline, as the place of a marker
 * of the clip is counted: the tick of its media, or its own frame for a title or a colour. A
 * frame before the clip or after it is counted as its first segment and its last go on, so that
 * a length can be counted to the frame after its last. Null where it cannot be counted.
 */
export function placeAt(clip: Placed, frame: number, rate: Rate): number | null {
  const own = Math.round(frame) - clip.start;
  if (clip.source.kind !== 'media') return own;
  const course = clipCourse(clip);
  if (course === null) return null;
  const tick = Number(course.tick(clip.source.in.ticks, own, rate, clip.source.in.scale));
  return Number.isSafeInteger(tick) ? tick : null;
}

/** A marker as it is drawn: whose it is, and where on the timeline. */
export interface ShownMarker {
  /** What tells it from every other marker that is shown: its clip, or none, and its id. */
  key: string;
  /** The clip that it is of, and the track of that clip; null for a marker of the timeline. */
  clip: string | null;
  track: string | null;
  marker: Marker;
  /** The frame of the timeline that shows the place where it is. */
  frame: number;
  /**
   * The frame of the timeline that it is drawn from, and how many frames it covers from there: none
   * for a point. `from` is `frame`, but for a marker that lasts on a clip that plays backward, which
   * is drawn from the frame that shows where it ends.
   */
  from: number;
  span: number;
}

export const markerKey = (clip: string | null, id: string) => `${clip ?? ''}/${id}`;

/** A marker of a clip as it is drawn, or null for one that the clip does not show. */
export function shownOnClip(clip: Clip, track: string, marker: Marker, rate: Rate): ShownMarker | null {
  const first = frameShowing(clip, marker.at, rate);
  if (first === null) return null;
  // Where it ends: the frame that shows the place where it ends, or the end of what the clip shows on that side.
  let end = first;
  if (marker.length > 0) {
    const shown = frameShowing(clip, marker.at + marker.length, rate);
    const backward = clip.source.kind === 'media' && !clip.retime && clip.reverse;
    end = shown ?? (backward ? 0 : clip.length);
  }
  return { key: markerKey(clip.id, marker.id), clip: clip.id, track, marker, frame: clip.start + first,
    from: clip.start + Math.min(first, end), span: Math.abs(end - first) };
}

/**
 * The markers of a timeline that are drawn, in the order of the frames that they are drawn from:
 * those of the timeline, and with `clips` those of its clips that their clips show, a marker of
 * the timeline before one of a clip at the same frame.
 */
export function shownMarkers(timeline: Timeline, clips = true): ShownMarker[] {
  const all: ShownMarker[] = (timeline.markers ?? []).map(marker => ({
    key: markerKey(null, marker.id), clip: null, track: null, marker, frame: marker.at, from: marker.at, span: marker.length,
  }));
  if (clips) for (const track of timeline.tracks) {
    if (track.kind === 'subtitle') continue;
    for (const clip of (track as ClipTrack).clips) for (const marker of clip.markers ?? []) {
      const shown = shownOnClip(clip, track.id, marker, timeline.rate);
      if (shown !== null) all.push(shown);
    }
  }
  return all.map((each, index) => ({ each, index })).sort((a, b) => a.each.from - b.each.from || a.index - b.index).map(({ each }) => each);
}

/** The frame of the nearest marker before `frame` (`direction` -1) or after it (1), among `frames`; null where there is none. */
export function neighbour(frames: readonly number[], frame: number, direction: -1 | 1): number | null {
  let found: number | null = null;
  for (const each of frames) {
    if (direction < 0 ? each < frame && (found === null || each > found) : each > frame && (found === null || each < found)) found = each;
  }
  return found;
}

/** The clip `id` of a timeline with its track, or null. */
export function clipOf(timeline: Timeline, id: string): { clip: Clip; track: ClipTrack } | null {
  for (const track of timeline.tracks) {
    if (track.kind === 'subtitle') continue;
    const clip = (track as ClipTrack).clips.find(each => each.id === id);
    if (clip) return { clip, track: track as ClipTrack };
  }
  return null;
}

/** The markers of a timeline, or of its clip `clip`. */
export function markersOf(timeline: Timeline, clip: string | null): readonly Marker[] {
  return (clip === null ? timeline.markers : clipOf(timeline, clip)?.clip.markers) ?? [];
}

/**
 * Where a marker that is shown at `frame` of the timeline for `frames` frames is, and how long it
 * lasts, as the engine keeps it: of the timeline, the frame and the frames; of a clip, the place
 * of its source that the clip shows there, and as much of the source as it shows in those frames
 * (a clip that plays backward shows it the other way round: the marker then begins where the
 * stretch ends on the timeline). Null where the clip does not show `frame`.
 */
export function placed(timeline: Timeline, clip: string | null, frame: number, frames: number): { at: number; length: number } | null {
  const whole = Math.max(0, Math.round(frame));
  const lasting = Math.max(0, Math.round(frames));
  if (clip === null) return { at: whole, length: lasting };
  const found = clipOf(timeline, clip);
  if (found === null || whole < found.clip.start || whole >= found.clip.start + found.clip.length) return null;
  const from = placeAt(found.clip, whole, timeline.rate);
  if (from === null) return null;
  if (lasting === 0) return { at: from, length: 0 };
  const to = placeAt(found.clip, Math.min(whole + lasting, found.clip.start + found.clip.length), timeline.rate);
  return to === null ? { at: from, length: 0 } : { at: Math.min(from, to), length: Math.abs(to - from) };
}

/** Whether a marker of the timeline, or of the clip, other than `except` is at the place `at`: the engine keeps one marker at a place. */
export function taken(timeline: Timeline, clip: string | null, at: number, except?: string): boolean {
  return markersOf(timeline, clip).some(marker => marker.at === at && marker.id !== except);
}

const of = (clip: string | null) => (clip === null ? {} : { clip });

/** The operations on markers, as the engine reads them. */
export const markerOps = {
  add: (timeline: string, clip: string | null, marker: NewMarker): Op => ({ op: 'add_marker', timeline, ...of(clip), marker }),
  remove: (timeline: string, clip: string | null, id: string): Op => ({ op: 'remove_marker', timeline, ...of(clip), id }),
  set: (timeline: string, clip: string | null, id: string, change: Partial<Pick<Marker, 'at' | 'length' | 'color' | 'name' | 'note'>>): Op =>
    ({ op: 'set_marker', timeline, ...of(clip), id, ...change }),
  setAll: (timeline: string, clip: string | null, markers: NewMarker[]): Op => ({ op: 'set_markers', timeline, ...of(clip), markers }),
};

/**
 * The selected clips that the playhead is on, in the order of the tracks: those that M marks. With
 * none, M marks the timeline (Reference Manual 20, pp. 866–867).
 */
export function markedClips(timeline: Timeline, selected: ReadonlySet<string>, frame: number): Clip[] {
  const found: Clip[] = [];
  for (const track of timeline.tracks) {
    if (track.kind === 'subtitle') continue;
    for (const clip of (track as ClipTrack).clips) if (selected.has(clip.id) && frame >= clip.start && frame < clip.start + clip.length) found.push(clip);
  }
  return found;
}

/** A row of the list of markers as text: the fields that the filter of the list looks in. */
export const markerText = (shown: ShownMarker) => `${shown.marker.name}\n${shown.marker.note}`.toLowerCase();

/** What a key asks of the markers of a timeline. */
export type MarkerAction = 'mark' | 'modify' | 'remove' | 'previous' | 'next';

/**
 * What a key asks of the markers, as DaVinci Resolve has the keys by default (Reference Manual
 * 20, pp. 866–871): M puts a marker at the playhead, or opens the one that is there; Shift+M
 * opens the marker at the playhead; Alt+M takes it away; Shift+Up and Shift+Down go to the
 * marker before the playhead and to the one after it. Ctrl+M is not one of them: it is left to
 * the page. A key held down goes on through the markers, and does nothing else twice.
 */
export function markerAction(key: { key: string; shift: boolean; ctrl: boolean; alt: boolean; meta: boolean; repeat: boolean; composing: boolean; code?: string }): MarkerAction | null {
  if (key.composing || key.ctrl || key.meta) return null;
  if (key.shift && !key.alt && (key.key === 'ArrowUp' || key.key === 'ArrowDown')) return key.key === 'ArrowUp' ? 'previous' : 'next';
  // With Alt the key types another sign on some keyboards: it is then known by where it lies.
  const m = key.key.toLowerCase() === 'm' || (key.alt && key.code === 'KeyM');
  if (!m || key.repeat) return null;
  if (key.alt) return key.shift ? null : 'remove';
  return key.shift ? 'modify' : 'mark';
}
