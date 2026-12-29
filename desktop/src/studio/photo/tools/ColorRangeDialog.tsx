import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check, X } from 'lucide-react';
import { pageState, usePageState } from '../../pageState';
import { keyOf } from '../../../app/keys';
import { useWords } from '../../../app/locale';
import type { EngineBridge } from '../../../bridge';
import { fullCorrector, getAt, patchOf, shownValue, withValue } from '../../color/corrector';
import { PickerContext, SAMPLE_SIZE, type PickerHub, type PickerSlot, type Rgb, type ViewerPicker } from '../../color/pickers';
import { QualifierPalette, qualifierAt } from '../../color/Qualifier';
import type { Edits, NodeEdit } from '../../color/useNodeEdit';
import { callEngine, mergePatch, viewPointerOf, type Corrector, type Grade, type Param, type Photo } from '../../engine';
import type { SelectMode } from '../../photoEngine';
import { MODES } from './optionControls';
import type { PhotoTool } from './usePhotoTool';
import '../../color/palettes.css';
import './tools.css';

/** A corrector with edits of the Qualifier palette put into it, as the palette sends them: a number at a path, or a value whole. */
export function withEdits(corrector: Corrector, edits: Edits): Corrector {
  let current = corrector;
  for (const [path, edit] of edits) {
    // The palette of the qualifier sends no edit of a window.
    if (typeof edit !== 'number' && 'window' in edit) continue;
    const value = typeof edit === 'number' ? withValue(getAt(current, path) as Param | undefined, 0, edit) : edit.whole;
    current = mergePatch(current, patchOf([[path, value]])) as Corrector;
  }
  return current;
}

/**
 * The node whose input the picker samples: the one that the source of the grade goes into (the picture before any grading, in
 * the space of the grade, which is what the range's corrector keys). None where the source goes straight to the output.
 */
export function sourceNodeOf(grade: Grade | undefined): string | null {
  if (grade === undefined) return null;
  const link = grade.links.find(each => each.from === 'source' && each.kind === 'rgb' && each.input === 0 && each.to !== 'output'
    && grade.nodes.some(node => node.id === each.to));
  return link?.to ?? null;
}

/**
 * What the Qualifier palette of the Color page edits in the dialog: a corrector of the dialog's own, never sent to the engine. Its
 * qualifier is what the palette's tools, bars and numbers make of it; a drag is shown as it goes and kept as it is let go.
 */
function useRangeEdit(initial: Corrector): NodeEdit {
  const [committed, setCommitted] = useState<Corrector>(initial);
  const [live, setLive] = useState<Corrector | null>(null);
  const base = useRef(committed);
  base.current = committed;
  const preview = useCallback((edits: Edits) => { setLive(withEdits(base.current, edits)); }, []);
  const commit = useCallback((edits: Edits) => {
    setLive(null);
    setCommitted(old => withEdits(old, edits));
  }, []);
  const cancel = useCallback(() => { setLive(null); }, []);
  const shown = live ?? committed;
  return {
    enabled: true, corrector: shown, base: committed, frame: 0, interaction: 0,
    controlKey: (paths: readonly string[]) => `range:${paths.join(',')}`,
    isCurrent: () => true, localVersion: () => 0, touch: () => {}, pending: () => false,
    value: (path: string) => shownValue(getAt(shown, path) as Param | undefined, 0),
    keyed: () => false, retireScope: () => {}, preview, commit, cancel,
  };
}

/**
 * Select ▸ Color Range of the Photo page (spec of 2026-11-27 §17.4, §8.3), shown above the view in place of the crop panel: the
 * controls of the Color page's Qualifier palette, reused whole (its tools, modes, ranges and Matte Finesse), and its picker on the
 * photo shown — a click or a drag on the photo takes the colours that go into the first node of the photo's grade
 * (`view.sample`, as the Color page samples them, the pointer divided by the scale that the view shows the photo at). Apply
 * selects what the qualifier keys (`photo.select {kind: "range"}`, combined by the mode chosen), one step; Cancel and Escape
 * select nothing.
 *
 * While it is open it has the pointer of the view (`view.pointer`, taken again on a new view): it puts the tool of the page away
 * first, and it goes away when a tool is chosen, or another photo is current.
 */
export function ColorRangeDialog({ bridge, session, photo, control, onClose, onFailure }: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  /** The current photo, which the timeline monitor shows as it is. */
  photo: Photo;
  control: Pick<PhotoTool, 'chosen' | 'select'>;
  onClose: () => void;
  /** Say that the engine refused a sample or the selection. */
  onFailure: (failure: unknown) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoTools;
  const hints = words.hint.studio.photoTools;
  const [last, setLast] = usePageState(pageState(bridge, session, 'photo-ranges'), photo.id + '/' + photo.version,
    () => ({ mode: 'replace' as SelectMode, corrector: fullCorrector(undefined) }));
  const edit = useRangeEdit(last.corrector);
  const [mode, setMode] = useState<SelectMode>(last.mode);
  const [mask, setMask] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    const timer = setTimeout(() => {
      const qualifier = qualifierAt(edit.corrector.qualifier, 0);
      void callEngine(bridge, 'photo.select.preview', {
        photo: photo.id, shape: { kind: 'range', qualifier }, mode,
      }, { expectedSession: session }).then(answer => {
        if (active && answer?.png) setMask(answer.png);
      }, failure => {
        if (active) { setMask(null); now.current.onFailure(failure); }
      });
    }, 150);
    return () => { active = false; clearTimeout(timer); };
  }, [bridge, session, photo, edit.corrector, mode]);
  const [busy, setBusy] = useState(false);
  const grade = photo.versions[photo.version]?.grade;
  // What the handlers read when the pointer comes: this render's.
  const scale = useRef(1);
  const now = useRef({ bridge, session, photo: photo.id, grade, onClose, onFailure });
  now.current = { bridge, session, photo: photo.id, grade, onClose, onFailure };

  // The palette's picker, which the view's pointer goes to.
  const [picker, setPicker] = useState<ViewerPicker | null>(null);
  const held = useRef(picker);
  held.current = picker;
  const set = useCallback((slot: PickerSlot, given: ViewerPicker) => { if (slot === 'palette') setPicker(given); }, []);
  const clear = useCallback((slot: PickerSlot, given: ViewerPicker) => {
    if (slot === 'palette') setPicker(old => (old === given ? null : old));
  }, []);
  const sample = useCallback(async (x: number, y: number): Promise<Rgb | null> => {
    const at = now.current;
    const node = sourceNodeOf(at.grade);
    const by = scale.current > 0 ? scale.current : 1;
    const answer = await callEngine(at.bridge, 'view.sample', {
      monitor: 'timeline', x: x / by, y: y / by, size: SAMPLE_SIZE, ...(node === null ? {} : { grade: { level: 'photo', photo: at.photo }, node }),
    }, { expectedSession: at.session });
    return answer.node?.input ?? answer.rgb;
  }, []);
  const failed = useCallback((failure: unknown) => { now.current.onFailure(failure); }, []);
  const hub = useMemo<PickerHub>(() => ({
    set, clear, armed: null, tool: 'qualifier', setTool: () => {}, sample, onFailure: failed,
  }), [set, clear, sample, failed]);

  // The tool of the page let go of the pointer first, the view takes it for the picker, and gives it back as the dialog goes; but
  // not where a tool chosen took it already, which giving it back would take from the tool.
  const giveBack = useRef(true);
  useEffect(() => {
    let over = false;
    const point = () => {
      void callEngine(bridge, 'view.pointer', { monitor: 'timeline', on: true, cursor: 'crosshair' }, { expectedSession: session }).catch(() => {});
    };
    void (async () => {
      await callEngine(bridge, 'photo.tool', { photo: photo.id, tool: null }, { expectedSession: session }).catch(() => null);
      const shown = await callEngine(bridge, 'viewer.photo', {}, { expectedSession: session }).catch(() => null);
      if (over) return;
      if (shown !== null && shown.photo === photo.id && typeof shown.scale === 'number') scale.current = shown.scale;
      point();
    })();
    const unheard = bridge.onEvent((event) => {
      if (event.kind === 'attached' && event.session === session && event.monitor === 'timeline' && !over) point();
    });
    return () => {
      over = true;
      unheard();
      if (giveBack.current) void callEngine(bridge, 'view.pointer', { monitor: 'timeline', on: false }, { expectedSession: session }).catch(() => {});
    };
  }, [bridge, session, photo.id]);

  // What the pointer does on the picture goes to the palette's picker, as the Color page's viewer gives it, oldest views left out.
  const seen = useRef({ instance: -1, event: -1 });
  useEffect(() => bridge.onEvent((event) => {
    const pointer = viewPointerOf(event);
    if (pointer === null || event.kind !== 'notification' || event.session !== now.current.session || pointer.monitor !== 'timeline') return;
    const heard = seen.current;
    if (pointer.instance !== undefined) {
      if (pointer.instance < heard.instance) return;
      if (pointer.instance > heard.instance) seen.current = { instance: pointer.instance, event: -1 };
    }
    if (pointer.event !== undefined) {
      if (pointer.event <= seen.current.event) return;
      seen.current.event = pointer.event;
    }
    held.current?.onPointer(pointer);
  }), [bridge]);

  // Another photo current, or a tool chosen (it takes the pointer): the dialog goes, selecting nothing.
  const opened = useRef({ photo: photo.id, chosen: control.chosen });
  useEffect(() => {
    if (control.chosen !== null && control.chosen !== opened.current.chosen) {
      giveBack.current = false;
      now.current.onClose();
    } else if (photo.id !== opened.current.photo) now.current.onClose();
  }, [photo.id, control.chosen]);

  // Escape closes it, wherever the keyboard is, unless what has the keyboard took the key (a menu, a drag of the palette's picker),
  // an input method is putting characters together with it, or a dialog is open over the page.
  useEffect(() => {
    const escape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented || keyOf(event).composing || document.querySelector('dialog[open]') !== null) return;
      event.preventDefault();
      now.current.onClose();
    };
    window.addEventListener('keydown', escape);
    return () => window.removeEventListener('keydown', escape);
  }, []);

  const apply = async () => {
    if (busy) return;
    setBusy(true);
    const qualifier = qualifierAt(edit.corrector.qualifier, 0);
    const selected = await control.select({ kind: 'range', qualifier }, mode === 'replace' ? {} : { mode });
    setBusy(false);
    if (selected !== null) { setLast({ mode, corrector: edit.corrector }); now.current.onClose(); }
  };
  return <div className="tool-range" role="dialog" aria-label={labels['Color Range']} data-test="color-range">
    <div className="tool-range-head">
      <span className="tool-options-name">{labels['Color Range']}</span>
      <span className="caption tool-range-hint">{hints['Click or drag on the photo to take the colors to select.']}</span>
      <span className="tool-range-gap" />
      <label className="tool-option">
        <span className="tool-option-name">{labels.Mode}</span>
        <select className="field tool-option-choice" value={mode} aria-label={labels.Mode}
          onChange={(event) => { setMode(event.target.value as SelectMode); event.currentTarget.blur(); }} data-test="color-range-mode">
          {MODES.map(each => <option key={each.value} value={each.value}>{labels[each.label]}</option>)}
        </select>
      </label>
      <button type="button" className="btn btn-quiet" onClick={onClose} data-test="color-range-cancel">
        <X size={12} aria-hidden="true" />{words.label.cancel}
      </button>
      <button type="button" className="btn btn-main" disabled={busy} onClick={() => { void apply(); }} data-test="color-range-apply">
        <Check size={12} aria-hidden="true" />{words.label.apply}
      </button>
    </div>
    {mask && <img className="tool-range-mask" alt={labels['Color Range']} src={'data:image/png;base64,' + mask} />}
    <PickerContext.Provider value={hub}>
      <QualifierPalette edit={edit} />
    </PickerContext.Provider>
  </div>;
}
