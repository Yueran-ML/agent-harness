import { useRef, useState } from 'react';
import { ChevronDown, SquareDashed } from 'lucide-react';
import { useWords } from '../../../app/locale';
import type { EngineBridge } from '../../../bridge';
import type { Messages } from '../../../messages/en';
import type { Menu, MenuItem } from '../../color/ColorMenu';
import { CoveringMenu } from '../../color/CoveringMenu';
import { callEngine, type Media, type Photo, type PhotoLayer } from '../../engine';
import type { SelectShape } from '../../photoEngine';
import { keepMergedLayer } from '../layers/clipboard';
import { MODIFY_KINDS, MODIFY_WORDS, ModifyDialog, type ModifyKind } from './ModifyDialog';
import { isSelectionTool } from './tools';
import type { PhotoTool } from './usePhotoTool';
import './tools.css';

/** What the items of the Select menu go by: the photo and its selection, the layer chosen, and whether the photo is shown. */
export interface SelectState {
  selectionTool?: boolean;
  /** Whether there is a current photo, and whether its current version has a selection. */
  photo: boolean;
  selected: boolean;
  /** The layer chosen in the Layers panel, where it is one of the current version. */
  layer: PhotoLayer | null;
  /** Whether the photo is shown as it is: Color Range samples it there. */
  shown: boolean;
}

/** What the items of the Select menu do. */
export interface SelectRun {
  select: (shape: SelectShape) => void;
  modify: (by: ModifyKind) => void;
  range: () => void;
  copy: (how: 'copy' | 'cut' | 'merged') => void;
}

/**
 * The items of the Select menu (spec of 2026-11-27 §17.4), as Photoshop's: All, Deselect, Inverse, Modify ▸ Expand, Contract,
 * Feather and Smooth (a dialog of pixels each), Color Range (a dialog of the qualifier), Load Selection from Layer ▸ its mask or
 * its transparency, Layer via Copy, Layer via Cut and Copy Merged, each with its key. Deselect and Modify need a selection; Load
 * Selection from Layer the layer chosen, with a mask for its mask and of pixels for its transparency; Layer via Cut a pixel layer
 * that is not locked; Color Range the photo shown as it is.
 */
export function selectItems(state: SelectState, labels: Messages['label']['studio']['photoTools'], run: SelectRun): MenuItem[] {
  const layer = state.layer;
  const pixels = layer !== null && layer.content.kind === 'pixel';
  const off = !state.photo;
  return [
    { id: 'select-all', label: labels.All, keys: state.selectionTool ? 'Ctrl+A' : undefined, disabled: off, run: () => run.select({ kind: 'all' }) },
    { id: 'select-none', label: labels.Deselect, keys: 'Ctrl+D', disabled: off || !state.selected, run: () => run.select({ kind: 'none' }) },
    { id: 'select-invert', label: labels.Inverse, keys: 'Ctrl+Shift+I', disabled: off, run: () => run.select({ kind: 'invert' }) },
    {
      id: 'select-modify', label: labels.Modify, disabled: off || !state.selected,
      items: MODIFY_KINDS.map(by => ({ id: `modify-${by}`, label: labels[MODIFY_WORDS[by].item], run: () => run.modify(by) })),
    },
    { id: 'select-range', label: labels['Color Range'], disabled: off || !state.shown, run: run.range },
    {
      id: 'select-layer', label: labels['Load Selection from Layer'], disabled: off || layer === null,
      items: layer === null ? [] : [
        { id: 'layer-mask', label: labels.Mask, disabled: layer.mask === undefined, run: () => run.select({ kind: 'layer', layer: layer.id, of: 'mask' }) },
        { id: 'layer-alpha', label: labels.Transparency, disabled: !pixels, run: () => run.select({ kind: 'layer', layer: layer.id, of: 'alpha' }) },
      ],
    },
    { id: 'layer-copy', label: labels['Layer via Copy'], keys: 'Ctrl+J', disabled: off, run: () => run.copy('copy') },
    { id: 'layer-cut', label: labels['Layer via Cut'], keys: 'Ctrl+Shift+J', disabled: off || !pixels || layer?.locked === true, run: () => run.copy('cut') },
    { id: 'copy-merged', label: labels['Copy Merged'], keys: 'Ctrl+Alt+Shift+C', disabled: off, run: () => run.copy('merged') },
  ];
}

/**
 * The Select menu of the Photo page's bar (spec of 2026-11-27 §17.4), so that every part of the selections is at hand and not
 * only the agent's: what it selects goes through `photo.select` of the current photo, one step each; Layer via Copy and Layer via
 * Cut through `photo.selection.copy` with the tool of the page (the new layer added above the one copied); Copy Merged copies what
 * the layers below the grade layer make of the selection into the page's clipboard of layers (`keepMergedLayer`), to be pasted
 * into this photo or another; Color Range puts the tool away, for its picker takes the pointer of the view, and the page shows its
 * dialog above the view (`onColorRange`).
 */
export function SelectMenu({ bridge, session, control, photo, picture, layers, layer, onColorRange, onFailure }: {
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  control: PhotoTool;
  /** The current photo, and the still that its current version starts from (whose size goes with a layer copied). */
  photo: Photo | null;
  picture: Media | undefined;
  /** The layers of its current version, and the one chosen in the Layers panel. */
  layers: readonly PhotoLayer[];
  layer: string | null;
  /** Show the Color Range dialog. */
  onColorRange: () => void;
  /** Say that the engine refused Copy Merged. */
  onFailure: (failure: unknown) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoTools;
  const button = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [modify, setModify] = useState<ModifyKind | null>(null);
  const look = photo === null ? undefined : photo.versions[photo.version];
  const chosen = layer === null ? undefined : layers.find(each => each.id === layer);
  const state: SelectState = { selectionTool: !!control.keys?.bound && isSelectionTool(control.keys.bound), photo: photo !== null, selected: look?.selection !== undefined, layer: chosen ?? null, shown: control.available };
  const copyMerged = async () => {
    if (photo === null) return;
    const from = photo;
    try {
      const copied = await callEngine(bridge, 'photo.selection.copy', { photo: from.id, merged: true }, { expectedSession: session });
      keepMergedLayer(bridge, session, from, picture, copied.layer);
    } catch (failure) {
      onFailure(failure);
    }
  };
  const run: SelectRun = {
    select: (shape) => { void control.select(shape); },
    modify: setModify,
    range: () => { control.pick(null); onColorRange(); },
    copy: (how) => { if (how === 'merged') void copyMerged(); else void control.copy(how); },
  };
  const open = () => {
    const box = button.current?.getBoundingClientRect();
    setMenu({ x: box?.left ?? 0, y: box?.bottom ?? 0, label: labels.Select, items: selectItems(state, labels, run) });
  };
  return <>
    <button ref={button} type="button" className="photo-tool" disabled={photo === null} aria-haspopup="menu" aria-expanded={menu !== null}
      onClick={open} data-test="select-menu">
      <SquareDashed size={14} aria-hidden="true" /><span>{labels.Select}</span><ChevronDown size={12} aria-hidden="true" />
    </button>
    {menu !== null && <CoveringMenu menu={menu} onClose={() => setMenu(null)} />}
    {modify !== null && <ModifyDialog by={modify} onClose={() => setModify(null)} onModify={(pixels) => {
      const by = modify;
      setModify(null);
      void control.select({ kind: 'modify', by, px: pixels });
    }} />}
  </>;
}
