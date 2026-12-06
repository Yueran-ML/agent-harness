import { useRef, type DragEvent, type KeyboardEvent } from 'react';
import {
  Droplet, Ellipsis, Eye, EyeOff, Image, Lock, Palette, Scan, SlidersHorizontal, Sparkles, Square, SquareSlash, Unlock, WandSparkles,
  type LucideIcon,
} from 'lucide-react';
import type { PhotoLayer, PhotoLayerKind } from '../../engine';
import { isGradeLayer, KIND_NAMES, layerName, LONGEST_NAME, pictureUrl, type LayerLabels, type LayerPicture } from './layers';

/** The icon of each kind of layer, shown where the engine draws no thumbnail of it. */
export const KIND_ICONS: Readonly<Record<PhotoLayerKind, LucideIcon>> = {
  grade: Palette, pixel: Image, adjust: SlidersHorizontal, smooth: Sparkles, liquify: Droplet, beauty: WandSparkles, reshape: Scan,
};

/** Where a layer dragged over a row would go: right above its layer, right below it. */
export type DropSide = 'above' | 'below';

/** What the panel gives a row of a layer. */
export interface LayerRowProps {
  layer: PhotoLayer;
  /** Whether it is the grade layer of a version without layers, which no stack holds yet: it is shown, and nothing of it changes. */
  virtual: boolean;
  selected: boolean;
  /** Whether the keyboard comes to it when the list is tabbed into: the row chosen, else the top one. */
  focusable: boolean;
  /** The name of the version, shown beside the grade layer's. */
  version: string;
  /** Its thumbnail and its mask's, where the engine drew them. */
  picture: LayerPicture | undefined;
  labels: LayerLabels;
  /** Where a layer dragged over it would go, or none. */
  drop: DropSide | null;
  /** Whether its name is being written. */
  renaming: boolean;
  onSelect: () => void;
  onVisible: () => void;
  onLock: () => void;
  /** A name written (none: put away as it was). */
  onRename: (name: string | null) => void;
  onStartRename: () => void;
  /** Its menu asked for, at a point of the window. */
  onMenu: (at: { x: number; y: number }) => void;
  onDragStart: (event: DragEvent<HTMLElement>) => void;
  onDragOver: (event: DragEvent<HTMLElement>) => void;
  onDragLeave: () => void;
  onDrop: (event: DragEvent<HTMLElement>) => void;
}

/**
 * The field that a layer's name is written in, in place of the name: Enter puts it, Escape puts it away as it was, and going away
 * from it puts it, whichever comes first, once. The keys are its own while it has them.
 */
function NameField({ name, label, onRename }: { name: string; label: string; onRename: (name: string | null) => void }) {
  const written = useRef(false);
  const write = (value: string | null) => {
    if (written.current) return;
    written.current = true;
    onRename(value);
  };
  const key = (event: KeyboardEvent<HTMLInputElement>) => {
    event.stopPropagation();
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === 'Enter') { event.preventDefault(); write(event.currentTarget.value); }
    else if (event.key === 'Escape') { event.preventDefault(); write(null); }
  };
  return <input className="field photo-layer-name-field" defaultValue={name} maxLength={LONGEST_NAME} autoFocus aria-label={label}
    onKeyDown={key} onBlur={event => write(event.currentTarget.value)} onClick={event => event.stopPropagation()}
    onDoubleClick={event => event.stopPropagation()} data-test="layer-name-field" />;
}

/**
 * A row of the Layers panel, as Photoshop's: the eye, the thumbnail of the layer (the icon of its kind where the engine draws none)
 * and of its mask, crossed where the mask is off; its name, which a double click writes anew, and under it its kind (the grade layer:
 * the name of the version); its lock, and its menu. It is dragged to another place in the stack, and its menu comes with the right
 * button too. The grade layer is never locked, and has no menu.
 */
export function LayerRow({
  layer, virtual, selected, focusable, version, picture, labels, drop, renaming, onSelect, onVisible, onLock, onRename, onStartRename, onMenu,
  onDragStart, onDragOver, onDragLeave, onDrop,
}: LayerRowProps) {
  const grade = isGradeLayer(layer);
  const hidden = layer.visible === false;
  const locked = layer.locked === true;
  const mask = layer.mask;
  const maskOff = mask?.enabled === false;
  const Icon = KIND_ICONS[layer.content.kind];
  const name = layerName(layer, labels);
  return <li role="option" aria-selected={selected} tabIndex={focusable ? 0 : -1} className="photo-layer-row" data-layer={layer.id}
    data-kind={layer.content.kind} data-hidden={hidden || undefined} data-locked={locked || undefined} data-drop={drop ?? undefined}
    draggable={!virtual && !renaming} onClick={onSelect}
    onDoubleClick={(event) => {
      // A double click on its eye, its lock or its menu is two clicks of that button, not a rename.
      if (grade || virtual || (event.target instanceof Element && event.target.closest('button') !== null)) return;
      event.preventDefault();
      onStartRename();
    }}
    onContextMenu={(event) => { if (grade || virtual) return; event.preventDefault(); onMenu({ x: event.clientX, y: event.clientY }); }}
    onDragStart={onDragStart} onDragOver={onDragOver} onDragLeave={onDragLeave} onDrop={onDrop} data-test="layer-row">
    <button type="button" className="icon-btn photo-layer-toggle" aria-pressed={!hidden} disabled={virtual}
      aria-label={hidden ? labels['Show layer'] : labels['Hide layer']} title={hidden ? labels['Show layer'] : labels['Hide layer']}
      onClick={(event) => { event.stopPropagation(); onVisible(); }} data-test="layer-eye">
      {hidden ? <EyeOff size={14} aria-hidden="true" /> : <Eye size={14} aria-hidden="true" />}
    </button>
    <span className="photo-layer-thumb" title={labels[KIND_NAMES[layer.content.kind]]} data-test="layer-thumb"
      data-drawn={picture?.png !== undefined || undefined}>
      {picture?.png !== undefined ? <img src={pictureUrl(picture.png)} alt="" draggable={false} /> : <Icon size={16} aria-hidden="true" />}
    </span>
    {mask !== undefined && <span className="photo-layer-mask" title={maskOff ? labels['Mask disabled'] : labels.Mask} data-off={maskOff || undefined}
      data-test="layer-mask">
      {picture?.mask !== undefined ? <img src={pictureUrl(picture.mask)} alt="" draggable={false} />
        : maskOff ? <SquareSlash size={14} aria-hidden="true" /> : <Square size={14} aria-hidden="true" />}
    </span>}
    <span className="photo-layer-words">
      {renaming
        ? <NameField name={layer.name ?? ''} label={labels['Layer name']} onRename={onRename} />
        : <span className="photo-layer-name" title={name} data-test="layer-name">{name}</span>}
      <span className="caption photo-layer-kind" data-test="layer-kind">{grade ? version : labels[KIND_NAMES[layer.content.kind]]}</span>
    </span>
    {!grade && <button type="button" className="icon-btn photo-layer-toggle photo-layer-lock" aria-pressed={locked}
      aria-label={locked ? labels['Unlock layer'] : labels['Lock layer']} title={locked ? labels['Unlock layer'] : labels['Lock layer']}
      onClick={(event) => { event.stopPropagation(); onLock(); }} data-test="layer-lock">
      {locked ? <Lock size={14} aria-hidden="true" /> : <Unlock size={14} aria-hidden="true" />}
    </button>}
    {!grade && <button type="button" className="icon-btn photo-layer-toggle" aria-haspopup="menu" aria-label={labels['Layer menu']}
      title={labels['Layer menu']} onClick={(event) => {
        event.stopPropagation();
        const box = event.currentTarget.getBoundingClientRect();
        onMenu({ x: box.left, y: box.bottom });
      }} data-test="layer-menu">
      <Ellipsis size={14} aria-hidden="true" />
    </button>}
  </li>;
}
