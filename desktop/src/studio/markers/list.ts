/**
 * What the list of markers shows (DaVinci Resolve's Markers index, Reference Manual 20, p. 871):
 * the markers of a timeline, and with them those of its clips that their clips show, of one
 * colour or of all, with a text in their name or their note or all, in an order that is chosen.
 */
import { MARKER_COLORS, type MarkerColor, type Timeline } from '../engine';
import { markerText, shownMarkers, type ShownMarker } from '../timeline/markers';

/** What the list is sorted by: a column of it. */
export type MarkerSort = 'time' | 'color' | 'duration' | 'name' | 'note' | 'clip';

export interface ListView {
  /** Whether the markers of clips are listed with those of the timeline. */
  clips: boolean;
  /** The one colour that is listed; null for all. */
  color: MarkerColor | null;
  /** What the name or the note of a marker that is listed holds, whatever its case; empty for all. */
  query: string;
  sort: MarkerSort;
  descending: boolean;
}

/** The list as it is first shown: every marker, in the order of the timeline. */
export const WHOLE_LIST: ListView = { clips: true, color: null, query: '', sort: 'time', descending: false };

/** The view after the head of a column is pressed: sorted by it, and the other way round where it was already. */
export function sortedBy(view: ListView, sort: MarkerSort): ListView {
  return view.sort === sort ? { ...view, descending: !view.descending } : { ...view, sort, descending: false };
}

/**
 * The markers that a view lists, in its order. Those that are equal in what they are sorted by
 * stay in the order of the timeline, whichever way round the list is. `clipName` names a clip, for
 * the order by clip: the markers of the timeline come before those of any clip.
 */
export function listed(timeline: Timeline, view: ListView, clipName: (clip: string) => string = clip => clip): ShownMarker[] {
  const query = view.query.trim().toLowerCase();
  const kept = shownMarkers(timeline, view.clips)
    .filter(each => (view.color === null || each.marker.color === view.color) && (query === '' || markerText(each).includes(query)));
  const text = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' });
  const compare: Record<MarkerSort, (a: ShownMarker, b: ShownMarker) => number> = {
    time: (a, b) => a.from - b.from,
    color: (a, b) => MARKER_COLORS.indexOf(a.marker.color) - MARKER_COLORS.indexOf(b.marker.color),
    duration: (a, b) => a.span - b.span,
    name: (a, b) => text(a.marker.name, b.marker.name),
    note: (a, b) => text(a.marker.note, b.marker.note),
    clip: (a, b) => (a.clip === null ? (b.clip === null ? 0 : -1) : b.clip === null ? 1 : text(clipName(a.clip), clipName(b.clip))),
  };
  const by = compare[view.sort];
  return kept.map((each, index) => ({ each, index }))
    .sort((a, b) => (view.descending ? -by(a.each, b.each) : by(a.each, b.each)) || a.index - b.index)
    .map(({ each }) => each);
}
