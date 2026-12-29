import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { keyOf, type Key } from '../../../app/keys';
import type { EngineBridge } from '../../../bridge';
import { callEngine, type Op, type PhotoLayer } from '../../engine';
import { editingAllowed, inStudio } from '../../keys';
import type {
  AnyToolOptions, PhotoSelected, PhotoToolSpec, PhotoToolState, SelectOptions, SelectShape, ToolAction, ToolKind, ToolOptionsPatch,
  ToolPhase, ToolTarget,
} from '../../photoEngine';
import type { PhotoJobs } from '../jobs/useJobs';
import {
  bindOf, changedOptions, chosenTool, defaultColours, hardened, nudged, optionOf, resized, retargeted, toolKey, withOptions,
  type ChosenLayer, type ChosenTool, type ToolKeyCommand, type ToolKeyContext, type ToolNames,
} from './tools';

/** Why the tool was refused or let go, as the engine said: shown until another tool is chosen or a stroke begins. */
export interface ToolStopped { phase: 'refused' | 'ended'; reason: string; message?: string }

/** The tool of the Photo page, as the page and its tool bar drive it (see {@link usePhotoTool}). */
export interface PhotoTool {
  /** The current photo, which a tool is bound on and which is selected, copied and merged. */
  photo: string | null;
  /** The tool chosen, with its options and target; none where none is. */
  chosen: ChosenTool | null;
  /** The number of its binding where the engine bound it, else null. */
  binding: number | null;
  /** What the engine last said of the tool bound: its phase, its source, the face clicked. */
  state: PhotoToolState | null;
  stopped: ToolStopped | null;
  /** Whether a tool can be bound now: the viewer shows the photo as it is. */
  available: boolean;
  /** Whether the tool chosen works on a layer and the layer chosen is none that it can work on. */
  needsLayer: boolean;
  /** What the keys of the tools go by now, or null while they are off (`toolKey`). */
  keys: ToolKeyContext | null;
  /** Whether the tools take a key pressed on `target`, which the page's own keys then yield to (`photoKey`). */
  takes: (target: EventTarget | null, key: Key) => boolean;
  /** Choose a tool (none: put it away), with options and a target of its own where given. */
  pick: (kind: ToolKind | null, given?: { options?: ToolOptionsPatch; target?: ToolTarget }) => void;
  setOptions: (patch: ToolOptionsPatch) => void;
  setTarget: (target: ToolTarget) => void;
  /** Ask the tool bound to cancel or apply its stroke, forget its source, or start again: its phase then. */
  action: (action: ToolAction) => Promise<ToolPhase | null>;
  /** Select on the current photo (`photo.select`). */
  select: (shape: SelectShape, options?: SelectOptions) => Promise<PhotoSelected | null>;
  /**
   * Layer via Copy and Layer via Cut, of the layer chosen where it is a pixel layer (else of the picture), the new layer put above
   * it; or Copy Merged into the clipboard of layers. Whether it was done.
   */
  copy: (how: 'copy' | 'cut' | 'merged') => Promise<boolean>;
  /** Merge the layer chosen into the one below it (the job `merge`): the job, or null. */
  mergeDown: () => Promise<string | null>;
  /** Do what a key of the tools asks: whether it was taken. */
  run: (command: ToolKeyCommand) => boolean;
}

/** What a tool takes of the layer chosen in the Layers panel, of the layers of the current version. */
export function chosenLayerOf(layers: readonly PhotoLayer[], id: string | null): ChosenLayer | null {
  const found = id === null ? undefined : layers.find(each => each.id === id);
  return found === undefined ? null : { id: found.id, kind: found.content.kind, locked: found.locked === true };
}

/**
 * Where a widget takes a key of the tools itself: the arrows go along tabs, trees, lists, grids, groups of choices, menus and sliders
 * (the videostrip among them); Escape closes a menu and puts back what a slider is being dragged or typed to; Enter presses a button
 * or a link, takes a menu's item or a slider's value, and adds the stills chosen in their list.
 */
const OWNERS: Readonly<Partial<Record<ToolKeyCommand['kind'], string>>> = {
  nudge: '[role="tablist"], [role="tree"], [role="listbox"], [role="grid"], [role="radiogroup"], [role="menu"], [role="menubar"], '
    + '[role="slider"], [role="spinbutton"], .photo-strip, .photo-grid',
  cancel: '[role="menu"], [role="menubar"], [role="slider"], [role="spinbutton"]',
  commit: 'button, a[href], [role="button"], [role="menu"], [role="menubar"], [role="slider"], [role="spinbutton"], .photo-still-list',
};
/** The list of stills chooses every still with Ctrl+A. */
const ALL_OWNED = '.photo-still-list';

/**
 * Whether the element that has the keyboard takes a key itself (`OWNERS`), so that the tool leaves it to it. While a stroke is under
 * way, Esc and Enter are the tool's wherever the keyboard is, as the stroke is what they cancel and apply.
 */
export function ownsKey(target: EventTarget | null, command: ToolKeyCommand, stroking = false): boolean {
  if (!(target instanceof Element)) return false;
  if (stroking && (command.kind === 'cancel' || command.kind === 'commit')) return false;
  const owners = command.kind === 'select' && command.shape === 'all' ? ALL_OWNED : OWNERS[command.kind];
  return owners !== undefined && target.closest(owners) !== null;
}

/** Whether a stroke of the tool bound is under way, as the engine last told. */
function inStroke(state: PhotoToolState | null): boolean {
  return state?.phase === 'stroke';
}

/** The `add_layer` of a layer copied, put at `index` (as §3.11 places it where none is given). */
function addLayerOp(photo: string, layer: PhotoLayer, index: number | undefined): Op {
  return index === undefined ? { op: 'add_layer', photo, layer } : { op: 'add_layer', photo, layer, index };
}

/**
 * The tool of the Photo page (spec of 2026-11-27 §7.2 and §7.8). The page chooses a tool and its options; while the viewer shows
 * the photo as it is, the tool chosen is bound on it (`photo.tool`), with the layer chosen in the Layers panel where it works on one
 * and the name of a layer that it makes, and the engine runs it on the pointer of its view, drawing its cursor and previews and
 * applying each stroke as one step. An option changed goes to the tool bound (`photo.tool.set`).
 *
 * - It is bound again whenever what it is bound with changes (the photo, the tool, the layer, the target), when it is chosen again,
 *   and when the shell attaches a new view; it is let go (`tool: null`) when it is put away, when the viewer stops showing the photo
 *   as it is (the LightBox, the crop tool, a comparison), and when the page is left.
 * - What the engine tells of it (`photo.tool.state`, to this connection alone) is kept: its phase, why it was refused, a job that it
 *   started (handed to the jobs of the page). Where the engine lets it go because another took the pointer or another photo is
 *   shown, the tool is put away and the page says why; one let go for the pointer is bound again on the next view attached, as the
 *   view going takes its pointer too.
 * - While it is bound, its keys win over the page's (`toolKey`, and `takes` for `photoKey`): sizes and hardness, Esc and Enter, the
 *   default colours, the selection, the layers made of it, merging down and moving a layer by a pixel; and a letter chooses a tool.
 */
export function usePhotoTool({ bridge, session, photo, enabled, layers, layer, words, jobs, onApply, onFailure, onCopied }: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  /** The current photo: what is selected, copied and merged, and what a tool is bound on. */
  photo: string | null;
  /** Whether a tool may be bound now: the timeline monitor shows the current photo as it is. */
  enabled: boolean;
  /** The layers of the current version, and the one chosen in the Layers panel. */
  layers: readonly PhotoLayer[];
  layer: string | null;
  /** The names of the layers that a tool makes, in the page's language. */
  words: ToolNames;
  jobs: Pick<PhotoJobs, 'start' | 'adopt'>;
  /** Apply operations of the page as one transaction (the layer copied, a layer moved by a key): whether it was done. */
  onApply: (ops: Op[]) => Promise<boolean>;
  /** Say that the engine refused something. */
  onFailure: (failure: unknown) => void;
  /** Where Copy Merged goes: the page's clipboard of layers. Without it, Ctrl+Shift+C is the page's. */
  onCopied?: (layer: PhotoLayer, photo: string) => void;
}): PhotoTool {
  const [chosen, setChosen] = useState<ChosenTool | null>(null);
  // A tool chosen again binds again, and so does a view attached anew.
  const [picked, setPicked] = useState(0);
  const [attached, setAttached] = useState(0);
  const [binding, setBinding] = useState<number | null>(null);
  const [state, setState] = useState<PhotoToolState | null>(null);
  const [stopped, setStopped] = useState<ToolStopped | null>(null);
  // The options of each tool as it was used last, which it is chosen with again.
  const kept = useRef(new Map<ToolKind, AnyToolOptions>());
  // The binding that the engine gave, and the photo of a binding asked for and not yet answered.
  const held = useRef<{ binding: number; photo: string } | null>(null);
  const pending = useRef<string | null>(null);
  // The last binding or letting go asked for: an answer to an earlier one is not this one's.
  const asking = useRef(0);
  // A tool let go because the pointer was taken, which a new view binds again.
  const letGo = useRef<ChosenTool | null>(null);
  const live = useRef(true);

  const chosenLayer = useMemo(() => chosenLayerOf(layers, layer), [layers, layer]);
  const spec = useMemo<PhotoToolSpec | null>(() => (chosen === null || !enabled || photo === null ? null
    : bindOf(chosen.kind, chosenLayer, chosen.options, words, chosen.target)), [chosen, enabled, photo, chosenLayer, words]);
  // What the tool is bound with, its options apart: they go to the tool bound.
  const bindKey = spec === null || photo === null ? ''
    : JSON.stringify([photo, spec.kind, spec.layer ?? null, spec.target ?? null, spec.name ?? null, picked, attached]);
  const keysOn = enabled && photo !== null;
  const keys: ToolKeyContext | null = keysOn ? { bound: binding !== null && chosen !== null ? chosen.kind : null, clipboard: onCopied !== undefined } : null;

  const now = useRef({ bridge, session, photo, chosen, state, layers, chosenLayer, keys, jobs, onApply, onFailure, onCopied });
  now.current = { bridge, session, photo, chosen, state, layers, chosenLayer, keys, jobs, onApply, onFailure, onCopied };
  const asked = () => ({ expectedSession: now.current.session });

  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
      // The page is left: the tool bound, or being bound, is let go.
      const was = held.current?.photo ?? pending.current;
      held.current = null;
      pending.current = null;
      if (was !== null) void callEngine(now.current.bridge, 'photo.tool', { photo: was, tool: null }, asked()).catch(() => {});
    };
  }, []);

  // Bind the tool chosen as it is, or let go of the one bound.
  useEffect(() => {
    const turn = ++asking.current;
    if (spec === null || photo === null) {
      const was = held.current?.photo ?? pending.current;
      held.current = null;
      pending.current = null;
      setBinding(null);
      setState(null);
      if (was !== null) void callEngine(bridge, 'photo.tool', { photo: was, tool: null }, asked()).catch(() => {});
      return;
    }
    // What the engine tells of the binding that this one replaces is not this one's.
    held.current = null;
    pending.current = photo;
    const sent = chosen?.options;
    const on = photo;
    callEngine(bridge, 'photo.tool', { photo: on, tool: spec }, asked()).then((answer) => {
      if (!live.current || turn !== asking.current) return;
      pending.current = null;
      const number = typeof answer?.binding === 'number' ? answer.binding : null;
      held.current = number === null ? null : { binding: number, photo: on };
      setBinding(number);
      setState(null);
      // Options changed while it was being bound go to it now.
      const tool = now.current.chosen;
      const changed = number === null || tool === null || sent === undefined || tool.kind !== spec.kind ? null : changedOptions(sent, tool.options);
      if (number !== null && changed !== null) {
        void callEngine(bridge, 'photo.tool.set', { binding: number, options: changed }, asked()).catch(now.current.onFailure);
      }
    }, (failure: unknown) => {
      if (!live.current || turn !== asking.current) return;
      pending.current = null;
      setBinding(null);
      now.current.onFailure(failure);
      // A tool that the engine will not bind is put away, so that it is not asked for again and again; and nothing stays bound.
      setChosen(null);
      void callEngine(bridge, 'photo.tool', { photo: on, tool: null }, asked()).catch(() => {});
    });
  }, [bridge, bindKey]);

  // A new view of the timeline monitor: the tool is bound on it again, or the one let go when the old view went.
  useEffect(() => bridge.onEvent((event) => {
    if (event.kind !== 'attached' || event.session !== now.current.session || event.monitor !== 'timeline') return;
    const back = letGo.current;
    letGo.current = null;
    if (now.current.chosen === null && back !== null) {
      setStopped(null);
      setChosen(back);
    }
    setAttached(count => count + 1);
  }), [bridge]);

  // What the engine tells of the tool bound.
  useEffect(() => bridge.onEvent((event) => {
    if (event.kind !== 'notification' || event.method !== 'photo.tool.state' || event.session !== now.current.session) return;
    const told = event.params as PhotoToolState | null;
    if (told === null || typeof told !== 'object' || typeof told.binding !== 'number') return;
    const mine = held.current;
    if (mine === null || mine.binding !== told.binding) return;
    if (typeof told.job === 'string') now.current.jobs.adopt(told.job);
    if (told.phase === 'ended') {
      held.current = null;
      setBinding(null);
      setState(null);
      const reason = told.reason ?? '';
      if (reason === 'pointer' || reason === 'photo') {
        letGo.current = reason === 'pointer' ? now.current.chosen : null;
        setChosen(null);
        setStopped({ phase: 'ended', reason });
      }
      return;
    }
    setState(told);
    if (told.phase === 'refused') setStopped({ phase: 'refused', reason: told.reason ?? '', ...(told.message ? { message: told.message } : {}) });
    else if (['stroke', 'committing', 'done'].includes(told.phase) || told.job) setStopped(null);
    else if (told.source) setStopped(old => old?.reason === 'source' ? null : old);
  }), [bridge]);

  const pick = useCallback((kind: ToolKind | null, given: { options?: ToolOptionsPatch; target?: ToolTarget } = {}) => {
    letGo.current = null;
    setStopped(null);
    if (kind === null) {
      now.current.chosen = null;
      setChosen(null);
      return;
    }
    const old = now.current.chosen;
    // The tool bound, chosen again as it is: nothing to do.
    if (old?.kind === kind && held.current !== null && given.options === undefined && given.target === undefined) return;
    const next = chosenTool(kind, { options: given.options, target: given.target ?? (old?.kind === kind ? old.target : undefined) }, kept.current.get(kind));
    kept.current.set(kind, next.options);
    now.current.chosen = next;
    setChosen(next);
    setPicked(count => count + 1);
  }, []);

  const setOptions = useCallback((patch: ToolOptionsPatch) => {
    const tool = now.current.chosen;
    if (tool === null) return;
    const changed = changedOptions(tool.options, patch);
    if (changed === null) return;
    const next = withOptions(tool, changed);
    kept.current.set(next.kind, next.options);
    // A second change in the same moment builds on this one.
    now.current.chosen = next;
    setChosen(next);
    const mine = held.current;
    if (mine !== null && pending.current === null) {
      void callEngine(now.current.bridge, 'photo.tool.set', { binding: mine.binding, options: changed }, asked()).catch((error: unknown) => {
        if (now.current.chosen === next && held.current === mine) {
          kept.current.set(tool.kind, tool.options);
          now.current.chosen = tool;
          setChosen(tool);
        }
        now.current.onFailure(error);
      });
    }
  }, []);

  const setTarget = useCallback((target: ToolTarget) => {
    const tool = now.current.chosen;
    if (tool === null || tool.target === target) return;
    const next = retargeted(tool, target);
    kept.current.set(next.kind, next.options);
    now.current.chosen = next;
    setChosen(next);
  }, []);

  const action = useCallback(async (what: ToolAction): Promise<ToolPhase | null> => {
    const mine = held.current;
    if (mine === null) return null;
    try {
      return (await callEngine(now.current.bridge, 'photo.tool.action', { binding: mine.binding, action: what }, asked())).phase;
    } catch (failure) {
      now.current.onFailure(failure);
      return null;
    }
  }, []);

  const select = useCallback(async (shape: SelectShape, options: SelectOptions = {}): Promise<PhotoSelected | null> => {
    const at = now.current;
    if (at.photo === null) return null;
    try {
      return await callEngine(at.bridge, 'photo.select', { photo: at.photo, shape, ...options }, asked());
    } catch (failure) {
      now.current.onFailure(failure);
      return null;
    }
  }, []);

  const copy = useCallback(async (how: 'copy' | 'cut' | 'merged'): Promise<boolean> => {
    const at = now.current;
    if (at.photo === null) return false;
    const on = at.photo;
    const source = how === 'merged' || at.chosenLayer === null || at.chosenLayer.kind !== 'pixel' ? null : at.chosenLayer.id;
    if ((how === 'cut' && source === null) || (how === 'merged' && at.onCopied === undefined)) return false;
    try {
      const copied = await callEngine(at.bridge, 'photo.selection.copy', {
        photo: on, ...(source === null ? {} : { layer: source }), ...(source === null ? { merged: true } : {}), ...(how === 'cut' ? { cut: true, add_layer: true } : {}),
      }, asked());
      if (how === 'cut') return true;
      if (how === 'merged') {
        now.current.onCopied?.(copied.layer, on);
        return true;
      }
      // The new layer goes right above the one copied, as Photoshop puts it; one of the picture goes where §3.11 puts a pixel layer.
      const below = source === null ? -1 : now.current.layers.findIndex(each => each.id === source);
      return await now.current.onApply([addLayerOp(on, copied.layer, below < 0 ? undefined : below + 1)]);
    } catch (failure) {
      now.current.onFailure(failure);
      return false;
    }
  }, []);

  const mergeDown = useCallback(async (): Promise<string | null> => {
    const at = now.current;
    if (at.photo === null || at.chosenLayer === null || at.chosenLayer.kind === 'grade') return null;
    return at.jobs.start(at.photo, { kind: 'merge', layer: at.chosenLayer.id });
  }, []);

  // The layer of the move tool moved by the arrow keys: one `set_layer` of its transform, a step to undo each.
  const nudge = useCallback((by: [number, number]): boolean => {
    const at = now.current;
    const found = at.chosenLayer === null ? undefined : at.layers.find(each => each.id === at.chosenLayer?.id);
    if (at.photo === null || found === undefined || found.locked === true) return false;
    const content = found.content;
    if (content.kind !== 'pixel') return false;
    void at.onApply([{ op: 'set_layer', photo: at.photo, layer: found.id, content: { ...content, transform: nudged(content.transform, by[0], by[1]) } }]);
    return true;
  }, []);

  const run = useCallback((command: ToolKeyCommand): boolean => {
    const at = now.current;
    const tool = at.chosen;
    switch (command.kind) {
      case 'tool':
        pick(command.tool);
        return true;
      case 'size': {
        const size = tool === null ? undefined : optionOf(tool.options, 'size');
        if (typeof size !== 'number') return false;
        setOptions({ size: resized(size, command.by) });
        return true;
      }
      case 'hardness': {
        const hardness = tool === null ? undefined : optionOf(tool.options, 'hardness');
        if (typeof hardness !== 'number') return false;
        setOptions({ hardness: hardened(hardness, command.by) });
        return true;
      }
      case 'cancel':
        // Esc cancels a stroke under way; with none, it puts the tool away.
        if (inStroke(at.state) || at.state?.phase === 'committing') void action('cancel');
        else pick(null);
        return true;
      case 'commit':
        void action('commit');
        return true;
      case 'colours': {
        const colours = tool === null ? null : defaultColours(tool.kind);
        if (colours === null) return false;
        setOptions(colours);
        return true;
      }
      case 'select':
        void select({ kind: command.shape });
        return true;
      case 'copy':
        void copy(command.how);
        return true;
      case 'merge':
        if (at.chosenLayer === null) return false;
        void mergeDown();
        return true;
      case 'nudge':
        return nudge(command.by);
      default:
        return false;
    }
  }, [pick, setOptions, action, select, copy, mergeDown, nudge]);

  const takes = useCallback((target: EventTarget | null, key: Key): boolean => {
    const context = now.current.keys;
    if (context === null) return false;
    const command = toolKey(key, context);
    return command !== null && !ownsKey(target, command, inStroke(now.current.state));
  }, []);

  // The keys of the tools, before the page's own, while a tool can be bound.
  const running = useRef(run);
  running.current = run;
  useEffect(() => {
    if (!keysOn) return undefined;
    const down = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !inStudio(event.target)) return;
      const key = keyOf(event);
      const context = now.current.keys;
      if (context === null || !editingAllowed(event.target, key)) return;
      const command = toolKey(key, context);
      if (command === null || ownsKey(event.target, command, inStroke(now.current.state)) || !running.current(command)) return;
      event.preventDefault();
      event.stopPropagation();
    };
    window.addEventListener('keydown', down, true);
    return () => window.removeEventListener('keydown', down, true);
  }, [keysOn]);

  return {
    photo, chosen, binding, state, stopped, available: keysOn, needsLayer: chosen !== null && keysOn && spec === null, keys, takes,
    pick, setOptions, setTarget, action, select, copy, mergeDown, run,
  };
}
