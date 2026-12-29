import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { Key } from '../../app/keys';
import { overlayOpen } from '../../app/overlay';
import type { MarkerColor, Monitor, Op, Timeline } from '../engine';
import { markedClips, markerAction, markerOps, neighbour, placed, shownMarkers, taken, type ShownMarker } from './markers';
import { useMarkerText } from './markerWords';

interface Options {
  timeline: Timeline | null;
  /** The frame under the playhead, as it is shown. */
  frame: number;
  /** The monitor that the keys of the page go to: the keys of markers are those of the timeline. */
  focus: Monitor;
  /** The selected clips on the timeline: those of them under the playhead are what M marks. */
  selected: ReadonlySet<string>;
  /** Send operations as one edit of the timeline, as every edit goes: one step to undo. */
  edit: (ops: Op[]) => Promise<boolean>;
  onSeek: (frame: number, scrubbing: boolean) => void;
  /** Say why something was not done, where the timeline says such things. */
  setProblem: (problem: string | null) => void;
  /** Whether the markers can be changed here: an overview draws them, and no more. */
  enabled: boolean;
}

/** What the dialog of a marker asks to be changed: where it is shown, and for how long, only where they were written anew. */
export interface MarkerChange { name: string; note: string; color: MarkerColor; from?: number; span?: number }

/**
 * The markers of the timeline that is shown, and what the page does with them (Reference Manual
 * 20, pp. 866–871): M puts one at the playhead, on each clip chosen that the playhead is on or
 * else on the timeline, and where one is there already opens it; Shift+M opens the one at the
 * playhead; Alt+M takes it away, as Delete and Backspace take away one that was clicked;
 * Shift+Up and Shift+Down go to the marker before the playhead and to the one after it. Each
 * change is an edit of the timeline, undone as every edit is.
 *
 * A marker that was clicked is chosen until a clip is chosen or the timeline is another; a new
 * marker takes the colour that a marker was last given in its dialog, blue at first.
 */
export function useMarkers(options: Options) {
  const t = useMarkerText();
  const { timeline, enabled } = options;
  const shown = useMemo(() => (timeline ? shownMarkers(timeline) : []), [timeline]);
  const [chosen, setChosen] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const color = useRef<MarkerColor>('blue');
  const now = useRef({ ...options, shown, chosen, t });
  now.current = { ...options, shown, chosen, t };
  // One that is no longer shown is neither chosen nor open.
  useEffect(() => {
    const there = (key: string | null) => (key !== null && shown.some(each => each.key === key) ? key : null);
    setChosen(there); setOpen(there);
  }, [shown]);
  useEffect(() => { setChosen(null); setOpen(null); }, [timeline?.id]);
  // A clip chosen leaves the marker, as only one kind of thing is chosen at a time.
  // Which they are is written out only where the set of them is another, not at every draw: thousands may be chosen.
  const clips = useMemo(() => [...options.selected].join(' '), [options.selected]);
  useEffect(() => { setChosen(null); }, [clips]);

  /** The markers at the playhead that a key means: the one chosen, else those of the selected clips that the playhead is on, else that of the timeline. */
  const atPlayhead = (): ShownMarker[] => {
    const { timeline, frame, selected, shown, chosen } = now.current;
    if (!timeline) return [];
    const here = shown.filter(each => each.from === frame);
    const one = here.find(each => each.key === chosen);
    if (one) return [one];
    const on = new Set(markedClips(timeline, selected, frame).map(clip => clip.id));
    return on.size > 0 ? here.filter(each => each.clip !== null && on.has(each.clip)) : here.filter(each => each.clip === null);
  };
  const mark = () => {
    const { timeline, frame, selected, shown, edit, setProblem, t } = now.current;
    if (!timeline) return;
    const on = markedClips(timeline, selected, frame).map(clip => clip.id);
    const owners: (string | null)[] = on.length > 0 ? on : [null];
    const ops: Op[] = [];
    let there: string | null = null;
    let full = false;
    for (const owner of owners) {
      const already = shown.find(each => each.clip === owner && each.from === frame);
      if (already) { there ??= already.key; continue; }
      const place = placed(timeline, owner, frame, 0);
      if (place === null) continue;
      if (taken(timeline, owner, place.at)) { full = true; continue; }
      ops.push(markerOps.add(timeline.id, owner, { id: '', at: place.at, color: color.current }));
    }
    if (ops.length > 0) void edit(ops);
    // M on a marker opens it, as in DaVinci Resolve.
    else if (there !== null) setOpen(there);
    else if (full) setProblem(t('A marker is at this place already'));
  };
  const remove = useCallback((keys: readonly string[]) => {
    const { timeline, shown, edit } = now.current;
    const gone = shown.filter(each => keys.includes(each.key));
    if (!timeline || gone.length === 0) return Promise.resolve(true);
    return edit(gone.map(each => markerOps.remove(timeline.id, each.clip, each.marker.id)));
  }, []);
  const keyDown = (key: Key): boolean => {
    const { timeline, frame, shown, chosen, focus, onSeek } = now.current;
    if (!enabled || !timeline || focus !== 'timeline' || overlayOpen() || document.querySelector('dialog[open]')) return false;
    const action = markerAction(key);
    if (action === null) {
      const bare = !key.shift && !key.ctrl && !key.alt && !key.meta && !key.composing;
      if (chosen !== null && bare && !key.repeat && (key.key === 'Delete' || key.key === 'Backspace')) { remove([chosen]); return true; }
      // Escape leaves the marker, and whatever else it leaves.
      if (chosen !== null && bare && key.key === 'Escape') setChosen(null);
      return false;
    }
    switch (action) {
      case 'mark': mark(); break;
      case 'modify': { const one = atPlayhead()[0] ?? shown.find(each => each.from === frame); if (one) setOpen(one.key); break; }
      case 'remove': remove(chosen !== null ? [chosen] : atPlayhead().map(each => each.key)); break;
      case 'previous': case 'next': {
        const to = neighbour(shown.map(each => each.from), frame, action === 'previous' ? -1 : 1);
        if (to !== null) onSeek(to, false);
        break;
      }
    }
    return true;
  };
  /**
   * Put a marker where it is asked to be: shown from `from` of the timeline for `span` frames,
   * with a name, a note and a colour where they are given. What is said where it cannot be there
   * is given back, and nothing is sent; null where it was sent, or nothing of it changes.
   */
  const place = useCallback(async (key: string, from: number, span: number, more: Partial<Pick<MarkerChange, 'name' | 'note' | 'color'>> = {}): Promise<string | null | false> => {
    const { timeline, shown, edit, t } = now.current;
    const moved = shown.find(each => each.key === key);
    if (!timeline || !moved) return null;
    const change: Parameters<typeof markerOps.set>[3] = {};
    if (more.name !== undefined && more.name !== moved.marker.name) change.name = more.name;
    if (more.note !== undefined && more.note !== moved.marker.note) change.note = more.note;
    if (more.color !== undefined && more.color !== moved.marker.color) change.color = more.color;
    if (from !== moved.from || span !== moved.span) {
      const to = placed(timeline, moved.clip, from, span);
      if (to === null) return t('The clip does not show this place');
      if (taken(timeline, moved.clip, to.at, moved.marker.id)) return t('A marker is at this place already');
      if (to.at !== moved.marker.at) change.at = to.at;
      if (to.length !== moved.marker.length) change.length = to.length;
    }
    if (Object.keys(change).length > 0 && !await edit([markerOps.set(timeline.id, moved.clip, moved.marker.id, change)])) return false;
    return null;
  }, []);
  /** A marker dragged on the timeline: what cannot be is said where the timeline says such things. */
  const move = useCallback((key: string, from: number, span: number) => {
    void place(key, from, span).then(problem => { if (problem) now.current.setProblem(problem); });
  }, [place]);
  /** What the dialog of a marker asks for, as one edit; its colour is that of the next new marker. */
  const change = useCallback(async (key: string, asked: MarkerChange): Promise<string | null | false> => {
    const moved = now.current.shown.find(each => each.key === key);
    if (!moved) return null;
    color.current = asked.color;
    return place(key, asked.from ?? moved.from, asked.span ?? moved.span, asked);
  }, [place]);
  const choose = useCallback((key: string | null) => setChosen(key), []);
  const show = useCallback((key: string | null) => setOpen(key), []);
  return { shown, chosen, choose, open, show, keyDown, move, change, remove, mark };
}
