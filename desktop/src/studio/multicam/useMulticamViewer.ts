import { useCallback, useEffect, useRef, useState } from 'react';
import { keyOf } from '../../app/keys';
import type { EngineBridge } from '../../bridge';
import { callEngine, viewPointerOf, type MulticamGrid, type Timeline, type TimelineTransportState } from '../engine';
import { editingAllowed, inStudio } from '../keys';
import {
  angleEdit, angleOfCell, cellAt, gridSides, MULTICAM_KEY, multicamKey, readKept, stepAngle, turnPage, type MulticamKept, type MulticamWhich,
} from './grid';

/** What the Multicam Viewer of a page needs of it. */
export interface MulticamViewerProps {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  /** The timeline that the timeline monitor plays, while it is loaded there. */
  timeline: Timeline | null;
  /** The state of the timeline monitor, while it plays that timeline. */
  state: TimelineTransportState | null;
  /** The frame that the timeline monitor shows. */
  frame: number;
  onFailure: (failure: unknown) => void;
}

/** The Multicam Viewer, as a page has it. */
export interface MulticamViewer {
  /** Whether the source viewer shows the grid (its mode Multicam). */
  on: boolean;
  setOn: (on: boolean) => void;
  side: number;
  setSide: (side: number) => void;
  /** The sides offered. */
  sides: number[];
  large: boolean;
  setLarge: (large: boolean) => void;
  page: number;
  turn: (by: -1 | 1) => void;
  which: MulticamWhich;
  setWhich: (which: MulticamWhich) => void;
  /** What the engine says the grid shows, once it has drawn it. */
  grid: MulticamGrid | null;
  /** Choose angle `angle`: cut and switch while playing, switch paused or with `switchOnly`. */
  choose: (angle: number, switchOnly: boolean) => void;
}

function keep(kept: MulticamKept) {
  try { localStorage.setItem(MULTICAM_KEY, JSON.stringify(kept)); } catch { /* The viewer works without storage; it starts as it does at first. */ }
}

function kept(): MulticamKept {
  try { return readKept(localStorage.getItem(MULTICAM_KEY)); } catch { return readKept(null); }
}

/**
 * The Multicam Viewer of the Edit page and the Cut page (Reference Manual 20, pp. 896–898; plan C6). Turned on, the engine draws
 * the angles of the multicam clip under the playhead of the timeline monitor as a grid in the view of the source monitor, which
 * takes the pointer: a click on a cell chooses its angle for the clip under the playhead (the keys 1–9 are the timeline's), as the three-state
 * switch says (picture and sound, picture alone, sound alone). Turned off, or gone from the page, the view is the source
 * monitor's again and lets the pointer through.
 */
export function useMulticamViewer({ bridge, session, timeline, state, frame, onFailure }: MulticamViewerProps): MulticamViewer {
  const [on, setOn] = useState(false);
  const [settings, setSettings] = useState<MulticamKept>(kept);
  const [page, setPage] = useState(0);
  const loaded = timeline !== null && state !== null;
  const grid = on && timeline !== null && state !== null ? state.multicam ?? null : null;
  const now = useRef({ grid, timeline, state, frame, which: settings.which, onFailure, session });
  now.current = { grid, timeline, state, frame, which: settings.which, onFailure, session };

  const change = useCallback((patch: Partial<MulticamKept>) => {
    setSettings(before => {
      const large = patch.large ?? before.large;
      const side = patch.side ?? before.side;
      const next = { ...before, ...patch, large, side: gridSides(large).includes(side) ? side : Math.min(side, 3) };
      keep(next);
      return next;
    });
  }, []);
  const setSide = useCallback((side: number) => { change({ side }); setPage(0); }, [change]);
  const setLarge = useCallback((large: boolean) => change({ large }), [change]);
  const setWhich = useCallback((which: MulticamWhich) => change({ which }), [change]);
  const turn = useCallback((by: -1 | 1) => {
    const shown = now.current.grid;
    setPage(at => (shown === null ? Math.max(0, at + by) : turnPage({ ...shown, page: at }, by)));
  }, []);

  // The engine draws the grid as it is asked, and lets the view go once it is no longer on.
  useEffect(() => {
    if (!on || !loaded) return undefined;
    void callEngine(bridge, 'multicam.viewer', { on: true, side: settings.side, page, large: settings.large }, { expectedSession: session })
      .catch(error => now.current.onFailure(error));
    return undefined;
  }, [bridge, session, on, loaded, settings.side, settings.large, page]);
  useEffect(() => {
    if (!on || !loaded) return undefined;
    return () => { void callEngine(bridge, 'multicam.viewer', { on: false }, { expectedSession: session }).catch(() => {}); };
  }, [bridge, session, on, loaded]);

  const choose = useCallback((angle: number, switchOnly: boolean, cut = false) => {
    const { grid: shown, timeline: of, state: told, frame: at, which, onFailure: failed, session: opened } = now.current;
    if (shown === null || of === null) return;
    const edit = angleEdit(shown, of.id, angle, { which, playing: cut || (told?.playing ?? false), frame: at, switchOnly });
    if (edit === null) return;
    void callEngine(bridge, 'transaction.apply', { ops: [edit] }, { expectedSession: opened }).catch(failed);
  }, [bridge]);

  // While the grid is shown the view of the source monitor takes the pointer, and a press on a cell chooses its angle. A view
  // attached later is asked again: one that was not there could not take it.
  useEffect(() => {
    if (!on || !loaded) return undefined;
    const take = () => { void callEngine(bridge, 'view.pointer', { monitor: 'source', on: true, cursor: 'arrow' }, { expectedSession: session }).catch(() => {}); };
    take();
    const unheard = bridge.onEvent(event => {
      if (event.kind === 'attached' && event.session === session && event.monitor === 'source') { take(); return; }
      const pointer = viewPointerOf(event);
      const shown = now.current.grid;
      if (pointer === null || pointer.monitor !== 'source' || pointer.kind !== 'down' || pointer.button !== 'left' || shown === null) return;
      if (pointer.x === null || pointer.y === null) return;
      const cell = cellAt(shown.side, pointer.x, pointer.y, shown.width, shown.height);
      const angle = cell === null ? null : angleOfCell(shown, cell);
      if (angle !== null) choose(angle, pointer.alt);
    });
    return () => {
      unheard();
      void callEngine(bridge, 'view.pointer', { monitor: 'source', on: false }, { expectedSession: session }).catch(() => {});
    };
  }, [bridge, session, on, loaded, choose]);

  // The keys of DaVinci Resolve for it, before those of the timeline, while it is on (`viewerKeys`): what a click switches, the
  // page, and the angle before or after.
  useEffect(() => {
    if (!on || !loaded) return undefined;
    const viewerKeys = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !inStudio(event.target)) return;
      const key = keyOf(event);
      if (!editingAllowed(event.target, key)) return;
      const asked = multicamKey(key);
      const shown = now.current.grid;
      // While the grid is open the numbers address cells of the visible page.
      if (asked === null || shown === null) return;
      event.preventDefault();
      event.stopPropagation();
      if (key.repeat) return;
      if (asked.kind === 'angle') {
        const angle = angleOfCell(shown, asked.cell);
        if (angle !== null) choose(angle, asked.switchOnly, !asked.switchOnly);
      } else if (asked.kind === 'which') setWhich(asked.which);
      else if (asked.kind === 'page') turn(asked.by);
      else {
        const angle = stepAngle(shown, asked.by);
        if (angle !== null) choose(angle, true);
      }
    };
    window.addEventListener('keydown', viewerKeys, true);
    return () => window.removeEventListener('keydown', viewerKeys, true);
  }, [on, loaded, choose, setWhich, turn]);

  // Another session or another timeline starts at the first page.
  useEffect(() => { setPage(0); }, [session, timeline?.id]);

  return {
    on, setOn, side: settings.side, setSide, sides: gridSides(settings.large), large: settings.large, setLarge,
    page: grid?.page ?? page, turn, which: settings.which, setWhich, grid, choose,
  };
}
