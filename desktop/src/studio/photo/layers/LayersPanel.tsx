import { useRangeDrag } from '../useRangeDrag';
import { useCallback, useEffect, useId, useMemo, useRef, useState, type DragEvent, type KeyboardEvent, type MouseEvent } from 'react';
import { ClipboardPaste, Copy, Droplet, GitMerge, ImagePlus, Layers, Pencil, SlidersHorizontal, Sparkles, Square, SquareStack, Trash2 } from 'lucide-react';
import { useWords } from '../../../app/locale';
import { deletingKey, onMac, shortcutOf } from '../../../app/system';
import type { EngineBridge } from '../../../bridge';
import { ColorMenu, type Menu, type MenuItem } from '../../color/ColorMenu';
import { COMPOSITES } from '../../color/nodeEdits';
import { callEngine, emptyGrade, type Composite, type Media, type Op, type Photo, type PhotoLayer, type PhotoLayerContent, type PhotoSelection } from '../../engine';
import { addLayer, moveLayer, removeLayer, setLayer } from '../../photos';
import type { Change } from '../../timeline/commands';
import { useAudioGesture } from '../../timeline/useAudioGesture';
import type { PhotoJobs } from '../jobs/useJobs';
import type { PhotoTool } from '../tools/usePhotoTool';
import { keepCopiedLayers, layersCopied, samePicture, useCopiedLayers } from './clipboard';
import { LayerRow, type DropSide } from './LayerRow';
import {
  canDuplicate, canFlatten, canMergeDown, canRemove, copyName, draggedLayer, dropIndex, duplicateOf, isGradeLayer, keptName, LAYER_DRAG,
  layerName, layersOf, namesOf, NEW_SMOOTH, newLayerIndex, numberedName, pasteOps, rowsOf, stepIndex, thumbnailsOf, type LayerPicture,
} from './layers';
import './layers.css';

/** How high the engine draws the thumbnails of the layers (`photo.layer_thumbnails`): twice the height of a row's, for sharp screens. */
export const THUMBNAIL_HEIGHT = 48;
/** How long after the look of the photo changes the thumbnails are asked for again. */
export const THUMBNAIL_MS = 250;

const NO_PICTURES: ReadonlyMap<string, LayerPicture> = new Map();

/** What the page gives the Layers panel. */
export interface LayersPanelProps {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  revision: number;
  /** The current photo, and what tells its look from another (`lookKey`). */
  photo: Photo | null;
  look: string | null;
  /** The still that its current version shows, whose size is its picture's. */
  media: Media | undefined;
  /** The layer chosen, which the page keeps (none: none is), and choosing another. */
  selected: string | null;
  onSelected: (layer: string | null) => void;
  /** Send operations as one transaction; the same, saying whether it was done. */
  onEdit: (ops: Op[]) => void;
  onApply: (ops: Op[]) => Promise<boolean>;
  /** Say that a change was refused. */
  onProblem: (failure: unknown) => void;
  /** The tool of the page (Paint Mask binds the brush on a mask), and its jobs (merge down, flatten). */
  tool: PhotoTool;
  jobs: PhotoJobs;
}

/** The kinds of layers that the panel makes, each from nothing. */
type NewKind = 'pixel' | 'adjust' | 'smooth' | 'liquify';

/**
 * The thumbnails of the layers of the current version of `photo` as the engine draws them (`photo.layer_thumbnails`), asked again a
 * moment after its look changes; none where the engine draws none (the rows then show the icons of their kinds).
 */
function useLayerThumbnails(bridge: Pick<EngineBridge, 'call'>, session: number, photo: string | null, look: string | null): ReadonlyMap<string, LayerPicture> {
  const [drawn, setDrawn] = useState<{ photo: string; pictures: ReadonlyMap<string, LayerPicture> } | null>(null);
  useEffect(() => {
    if (photo === null || look === null) return undefined;
    let over = false;
    const later = setTimeout(() => {
      callEngine(bridge, 'photo.layer_thumbnails', { photo, height: THUMBNAIL_HEIGHT }, { expectedSession: session }).then((answer) => {
        if (!over) setDrawn({ photo, pictures: thumbnailsOf(answer) });
      }, () => { if (!over) setDrawn({ photo, pictures: NO_PICTURES }); });
    }, THUMBNAIL_MS);
    return () => { over = true; clearTimeout(later); };
  }, [bridge, session, photo, look]);
  return drawn !== null && drawn.photo === photo ? drawn.pictures : NO_PICTURES;
}

/**
 * Whether the pointer of a drag is in the upper half of the row it is over: what is dropped there goes above that row's layer. A row
 * of no height, or a drag that tells no place, counts as its upper half.
 */
function upperHalf(event: DragEvent<HTMLElement>): boolean {
  const box = event.currentTarget.getBoundingClientRect();
  const y: unknown = event.clientY;
  return box.height <= 0 || typeof y !== 'number' || !Number.isFinite(y) || y < box.top + box.height / 2;
}

/**
 * The Layers panel of the Photo page, beside the albums and the presets (photo plan P17; spec of 2026-11-27 §17.1 and §17.5;
 * PROTOCOL.md, "Layers of photos"), as Photoshop's: the layers of the current version from the top down, the grade layer among them
 * as Grade with the name of the version. A row shows its layer's kind or thumbnail and its mask, its name (a double click writes it
 * anew), its eye and its lock; the layer chosen has its blend mode and its opacity above the list (a drag of the opacity is one step,
 * a gesture of `set_layer`). A row is dragged to another place (`move_layer`), or moved with Alt and the arrows.
 *
 * Its buttons make a pixel, an adjustment (a grade of no node), a smoothing or a liquify layer, right above the layer chosen
 * (`photo.empty` for the bitmap of a new one, then `add_layer`); add a mask to the layer chosen that shows all of it or hides it all
 * (`photo.empty` of `r8` filled, then `set_layer {mask}`) or that is the selection; paint its mask (the brush of the page's tool bound
 * on the mask of that layer); duplicate it, merge it down (the job `merge`) and delete it; and flatten the layers below the grade
 * layer (the job `flatten`). A row's menu (its button, or the right button) has the same for its layer, turns its mask off or on and
 * deletes it, loads the selection from its mask or its transparency (`photo.select {kind: layer}`), and makes a layer of what is
 * selected of it (Layer via Copy: `photo.selection.copy`, then `add_layer` above it). Layers are copied, and pasted into another photo
 * of the project in one step (spec §5.7: a mask or a liquify layer of a picture of another size is left out). Every change is one
 * transaction, one step to undo.
 */
export function LayersPanel({ bridge, session, revision, photo, look, media, selected, onSelected, onApply, onProblem, tool, jobs }: LayersPanelProps) {
  const words = useWords();
  const labels = words.label.studio.photoLayers;
  const said = words.hint.studio.photoLayers;
  const jobWords = words.label.studio.photoJobs;
  const composites = words.label.studio.colorPage.composites;
  const layers = layersOf(photo);
  const version = photo === null ? undefined : photo.versions[photo.version];
  const rows = useMemo(() => rowsOf(layers), [layers]);
  const chosen = selected === null ? undefined : layers.find(layer => layer.id === selected);
  const pictures = useLayerThumbnails(bridge, session, photo?.id ?? null, look);
  const copied = useCopiedLayers(bridge, session);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [drop, setDrop] = useState<{ layer: string; side: DropSide } | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const closeMenu = useCallback(() => setMenu(null), []);
  const keysHint = useId();
  const list = useRef<HTMLOListElement>(null);
  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);
  // Another photo: what was being done to the layers of the one before goes.
  useEffect(() => { setRenaming(null); setMenu(null); setDrop(null); setNote(null); }, [photo?.id]);

  const now = useRef({ photo, layers, version, media, chosen, onApply, onProblem, onSelected, tool, jobs, labels });
  now.current = { photo, layers, version, media, chosen, onApply, onProblem, onSelected, tool, jobs, labels };
  const asked = { expectedSession: session };

  // A layer that the panel added is chosen once the copy has it: the one of the stack that was not there before.
  const adding = useRef<{ photo: string; before: ReadonlySet<string> } | null>(null);
  useEffect(() => {
    const waiting = adding.current;
    if (waiting === null || photo === null || waiting.photo !== photo.id) return;
    const made = layers.find(layer => !waiting.before.has(layer.id) && !isGradeLayer(layer));
    if (made === undefined) return;
    adding.current = null;
    onSelected(made.id);
  }, [layers]);

  /** Apply operations as one transaction, one step: whether it was done. */
  const apply = async (ops: Op[]): Promise<boolean> => (ops.length === 0 ? false : now.current.onApply(ops));
  /** Add layers as one step, the new one chosen once it is there. */
  const add = async (ops: Op[]): Promise<boolean> => {
    const at = now.current;
    if (at.photo === null || ops.length === 0) return false;
    adding.current = { photo: at.photo.id, before: new Set(at.layers.map(layer => layer.id)) };
    const done = await apply(ops);
    if (!done) adding.current = null;
    return done;
  };

  /** The empty set of the pixel store of a format for the picture of the current version (`photo.empty`): its hash, or none where it was refused. */
  const empty = async (format: 'rgba16f' | 'r8' | 'rg16f', more: { cell?: 1 | 4; fill?: 0 | 255 } = {}): Promise<string | null> => {
    const at = now.current;
    if (at.photo === null) return null;
    try {
      const set = await callEngine(bridge, 'photo.empty', { photo: at.photo.id, format, ...more }, asked);
      return typeof set?.hash === 'string' ? set.hash : null;
    } catch (failure) {
      at.onProblem(failure);
      return null;
    }
  };

  /** What a new layer of a kind holds: an empty bitmap of the picture's size for pixels and a liquify field, an empty grade, the smoothing's defaults. */
  const newContent = async (kind: NewKind): Promise<PhotoLayerContent | null> => {
    switch (kind) {
      case 'pixel': {
        const pixels = await empty('rgba16f');
        return pixels === null ? null : { kind: 'pixel', pixels };
      }
      case 'liquify': {
        const field = await empty('rg16f', { cell: 4 });
        return field === null ? null : { kind: 'liquify', field };
      }
      case 'adjust':
        return { kind: 'adjust', grade: emptyGrade() };
      default:
        return { kind: 'smooth', ...NEW_SMOOTH };
    }
  };
  const newNames: Readonly<Record<NewKind, string>> = { pixel: labels.Layer, adjust: labels.Adjustment, smooth: labels.Smoothing, liquify: labels.Liquify };

  /** A new layer of `kind`, named as Photoshop numbers its layers, right above the layer chosen. */
  const addNew = async (kind: NewKind) => {
    if (now.current.photo === null || working) return;
    setWorking(true);
    try {
      const content = await newContent(kind);
      const at = now.current;
      if (content === null || at.photo === null) return;
      const layer: PhotoLayer = { id: '', name: numberedName(newNames[kind], namesOf(at.layers, at.labels)), content };
      await add([addLayer(at.photo.id, layer, newLayerIndex(at.layers, content, at.chosen?.id ?? null))]);
    } finally {
      if (live.current) setWorking(false);
    }
  };

  const remove = (layer: PhotoLayer) => {
    const at = now.current;
    if (at.photo === null || !canRemove(layer)) return;
    const index = rows.findIndex(row => row.layer.id === layer.id);
    const next = rows.slice(index + 1).concat(rows.slice(0, index).reverse()).find(row => !row.virtual);
    void apply([removeLayer(at.photo.id, layer.id)]).then(done => {
      if (!done || !live.current || now.current.photo?.id !== at.photo?.id) return;
      onSelected(next?.layer.id ?? null);
      const target = next && list.current?.querySelector<HTMLElement>(`[data-layer="${next.layer.id}"]`);
      (target ?? list.current)?.focus({ preventScroll: true });
    });
  };
  const duplicate = (layer: PhotoLayer) => {
    const at = now.current;
    if (at.photo === null || !canDuplicate(layer)) return;
    const place = at.layers.findIndex(each => each.id === layer.id);
    const name = copyName(layerName(layer, at.labels), at.labels['{name} copy'], namesOf(at.layers, at.labels));
    void add([addLayer(at.photo.id, duplicateOf(layer, name), place + 1)]);
  };
  const setOf = (layer: PhotoLayer, settings: Parameters<typeof setLayer>[2]) => {
    const at = now.current;
    if (at.photo !== null) void apply([setLayer(at.photo.id, layer.id, settings)]);
  };
  const rename = (layer: PhotoLayer, written: string | null) => {
    setRenaming(null);
    list.current?.querySelector<HTMLElement>(`[data-layer="${layer.id}"]`)?.focus({ preventScroll: true });
    if (written === null) return;
    const name = keptName(written);
    if (name !== (layer.name ?? '')) setOf(layer, { name });
  };
  const mergeDown = (layer: PhotoLayer) => {
    const at = now.current;
    if (at.photo !== null && canMergeDown(at.layers, layer.id)) void at.jobs.start(at.photo.id, { kind: 'merge', layer: layer.id });
  };
  const flatten = () => {
    const at = now.current;
    if (at.photo !== null && canFlatten(at.layers)) void at.jobs.start(at.photo.id, { kind: 'flatten' }, { name: at.labels.Flattened });
  };

  // Masks: one that shows all of the layer or hides it all, the selection, off or on, taken away, and painted with the brush.
  const hiddenMasks = useRef(new Set<string>());
  const fillMask = async (layer: string, fill: 0 | 255) => {
    const pixels = await empty('r8', { fill });
    const at = now.current;
    if (pixels !== null && at.photo !== null) {
      if (fill === 0) hiddenMasks.current.add(pixels);
      await apply([setLayer(at.photo.id, layer, { mask: { pixels } })]);
    }
  };
  const maskOfSelection = (layer: string, selection: PhotoSelection | undefined) => {
    const at = now.current;
    if (at.photo !== null && selection !== undefined) void apply([setLayer(at.photo.id, layer, { mask: { pixels: selection.mask } })]);
  };
  const maskOn = (layer: PhotoLayer, on: boolean) => {
    if (layer.mask !== undefined) setOf(layer, { mask: on ? { pixels: layer.mask.pixels } : { pixels: layer.mask.pixels, enabled: false } });
  };
  const paintMask = (layer: PhotoLayer) => {
    const at = now.current;
    at.onSelected(layer.id);
    at.tool.pick('brush', { target: 'mask', options: { colour: layer.mask && hiddenMasks.current.has(layer.mask.pixels) ? [1, 1, 1] : [0, 0, 0] } });
  };
  const maskItems = (layer: string, selection: PhotoSelection | undefined): MenuItem[] => [
    { id: 'mask-reveal', label: labels['Reveal all'], run: () => { void fillMask(layer, 255); } },
    { id: 'mask-hide', label: labels['Hide all'], run: () => { void fillMask(layer, 0); } },
    { id: 'mask-selection', label: labels['From selection'], disabled: selection === undefined, run: () => maskOfSelection(layer, selection) },
  ];

  // The selection loaded from a layer, and a layer made of what is selected of it.
  const loadSelection = async (layer: string, of: 'mask' | 'alpha') => {
    const at = now.current;
    if (at.photo === null) return;
    try {
      await callEngine(bridge, 'photo.select', { photo: at.photo.id, shape: { kind: 'layer', layer, of } }, asked);
    } catch (failure) {
      at.onProblem(failure);
    }
  };
  const layerViaCopy = async (source: PhotoLayer) => {
    const at = now.current;
    if (at.photo === null || source.content.kind !== 'pixel') return;
    const on = at.photo.id;
    try {
      const made = (await callEngine(bridge, 'photo.selection.copy', { photo: on, layer: source.id }, asked))?.layer;
      if (made === undefined || made === null) return;
      const layers = now.current.layers;
      const below = layers.findIndex(each => each.id === source.id);
      const name = made.name !== undefined && made.name !== '' ? made.name : numberedName(now.current.labels.Layer, namesOf(layers, now.current.labels));
      await add([addLayer(on, { ...made, id: '', name }, below < 0 ? undefined : below + 1)]);
    } catch (failure) {
      now.current.onProblem(failure);
    }
  };

  // Copy and paste between the photos of the project (spec §5.7).
  const copy = (ids: readonly string[] | null) => {
    const at = now.current;
    if (at.photo === null) return;
    const kept = layersCopied(at.photo, at.media, ids, session);
    if (kept !== null) keepCopiedLayers(bridge, kept);
  };
  const paste = () => {
    const at = now.current;
    if (at.photo === null || copied === null) return;
    const { ops, left } = pasteOps(at.photo.id, at.layers, copied.layers, samePicture(copied, at.media));
    setNote(left > 0 ? said['Some layers or masks were left out, as they cannot go into this photo.'] : null);
    void add(ops);
  };

  // The opacity of the layer chosen: a drag of it, or a run of keys, is one gesture of `set_layer`, one step.
  const opacityOf = chosen === undefined || isGradeLayer(chosen) ? null : chosen.opacity ?? 1;
  const [dragged, setDragged] = useState<number | null>(null);
  const holding = useRef(false);
  useEffect(() => { if (!holding.current) setDragged(null); }, [revision, photo?.id, chosen?.id]);
  const settingsOff = photo === null || chosen === undefined || isGradeLayer(chosen) || chosen.locked === true;
  const gesture = useAudioGesture({
    bridge, session, revision, identity: `layer-opacity/${photo?.id ?? ''}/${chosen?.id ?? ''}`, locked: settingsOff,
    onFailure: (failure) => { setDragged(null); onProblem(failure); },
  });
  const opacityOps = (value: number): Change[] => (photo === null || chosen === undefined ? []
    : [setLayer(photo.id, chosen.id, { opacity: value }) as unknown as Change]);
  const startOpacity = (): boolean => {
    if (holding.current || opacityOf === null) return holding.current;
    holding.current = gesture.start(opacityOps(opacityOf));
    return holding.current;
  };
  const moveOpacity = (percent: number) => {
    const value = Math.round(Math.min(100, Math.max(0, percent))) / 100;
    if (!startOpacity()) return;
    setDragged(value);
    gesture.preview(opacityOps(value));
  };
  const endOpacity = () => {
    if (!holding.current) return;
    holding.current = false;
    gesture.end();
  };
  const opacityDrag = useRangeDrag(startOpacity, moveOpacity, endOpacity, () => {
    if (!holding.current) return;
    holding.current = false; setDragged(null); gesture.cancel();
  });
  const shownOpacity = Math.round((dragged ?? opacityOf ?? 1) * 100);

  // Dragging a row to another place in the stack.
  const movingLayer = useRef<string | null>(null);
  const dragStart = (layer: PhotoLayer) => (event: DragEvent<HTMLElement>) => {
    if (photo === null) return;
    movingLayer.current = layer.id;
    event.dataTransfer.setData(LAYER_DRAG, JSON.stringify({ session, photo: photo.id, layer: layer.id }));
    event.dataTransfer.effectAllowed = 'move';
  };
  const dragOver = (layer: PhotoLayer) => (event: DragEvent<HTMLElement>) => {
    if (!event.dataTransfer.types.includes(LAYER_DRAG)) return;
    if (!movingLayer.current || dropIndex(now.current.layers, movingLayer.current, layer.id, upperHalf(event)) === null) {
      event.dataTransfer.dropEffect = 'none';
      setDrop(null);
      return;
    }
    event.preventDefault();
    event.dataTransfer.dropEffect = 'move';
    const side: DropSide = upperHalf(event) ? 'above' : 'below';
    setDrop(old => (old !== null && old.layer === layer.id && old.side === side ? old : { layer: layer.id, side }));
  };
  const dropOn = (layer: PhotoLayer) => (event: DragEvent<HTMLElement>) => {
    if (!event.dataTransfer.types.includes(LAYER_DRAG)) return;
    event.preventDefault();
    setDrop(null);
    const at = now.current;
    const moving = draggedLayer(event.dataTransfer, session, at.photo?.id ?? null);
    if (moving === null || at.photo === null) return;
    const index = dropIndex(at.layers, moving, layer.id, upperHalf(event));
    if (index !== null) void apply([moveLayer(at.photo.id, moving, index)]);
  };

  // The keys of the list: the arrows go from row to row, and with Alt move the layer chosen; F2 renames it, Delete takes it away.
  const listKey = (event: KeyboardEvent<HTMLOListElement>) => {
    if (photo === null || renaming !== null || event.ctrlKey || event.metaKey) return;
    const up = event.key === 'ArrowUp';
    if (up || event.key === 'ArrowDown') {
      event.preventDefault();
      if (event.altKey) {
        const index = chosen === undefined ? null : stepIndex(layers, chosen.id, up ? 1 : -1);
        if (chosen !== undefined && index !== null) void apply([moveLayer(photo.id, chosen.id, index)]);
        return;
      }
      const at = rows.findIndex(row => row.layer.id === selected);
      const next = rows[at < 0 ? 0 : Math.max(0, Math.min(rows.length - 1, at + (up ? -1 : 1)))];
      if (next !== undefined && !next.virtual) {
        onSelected(next.layer.id);
        list.current?.querySelector<HTMLElement>(`[data-layer="${next.layer.id}"]`)?.focus({ preventScroll: true });
      }
      return;
    }
    if (event.altKey) return;
    if (event.key === 'Delete' || event.key === 'Backspace') {
      event.preventDefault();
      if (!event.repeat && chosen !== undefined) remove(chosen);
      return;
    }
    if (chosen === undefined) return;
    if (event.key === 'F2' && !isGradeLayer(chosen)) { event.preventDefault(); setRenaming(chosen.id); }
  };

  // The menu of a row: everything that is done to its layer.
  const rowMenu = (layer: PhotoLayer, at: { x: number; y: number }) => {
    onSelected(layer.id);
    const locked = layer.locked === true;
    const pixels = layer.content.kind === 'pixel';
    const mask = layer.mask;
    const selection = version?.selection;
    const items: MenuItem[] = [
      { id: 'layer-rename', label: labels['Rename layer'], run: () => setRenaming(layer.id) },
      { id: 'layer-duplicate', label: labels['Duplicate layer'], disabled: !canDuplicate(layer), run: () => duplicate(layer) },
      { id: 'layer-copy', label: labels['Copy layers'], run: () => copy([layer.id]) },
      { id: 'layer-via-copy', label: labels['Layer via copy'], disabled: !pixels, run: () => { void layerViaCopy(layer); } },
      { id: 'layer-load-selection', label: labels['Load selection from layer'], disabled: mask === undefined && !pixels, items: [
        { id: 'selection-mask', label: labels.Mask, disabled: mask === undefined, run: () => { void loadSelection(layer.id, 'mask'); } },
        { id: 'selection-alpha', label: labels.Transparency, disabled: !pixels, run: () => { void loadSelection(layer.id, 'alpha'); } },
      ] },
      mask === undefined
        ? { id: 'mask-add', label: labels['Add mask'], disabled: locked, items: maskItems(layer.id, selection) }
        : { id: 'mask-enable', label: mask.enabled === false ? labels['Enable mask'] : labels['Disable mask'], disabled: locked,
          run: () => maskOn(layer, mask.enabled === false) },
      ...(mask === undefined ? [] : [{ id: 'mask-delete', label: labels['Delete mask'], disabled: locked, run: () => setOf(layer, { mask: null }) }]),
      { id: 'mask-paint', label: labels['Paint mask'], disabled: locked || !tool.available, run: () => paintMask(layer) },
      { id: 'layer-merge', label: jobWords['Merge down'], disabled: !canMergeDown(layers, layer.id), run: () => mergeDown(layer) },
      { id: 'layer-delete', label: labels['Delete layer'], disabled: !canRemove(layer), run: () => remove(layer) },
    ];
    setMenu({ x: at.x, y: at.y, label: labels['Layer menu'], items });
  };
  const maskMenu = (event: MouseEvent<HTMLButtonElement>) => {
    if (chosen === undefined || isGradeLayer(chosen)) return;
    const box = event.currentTarget.getBoundingClientRect();
    setMenu({ x: box.left, y: box.bottom, label: labels['Add mask'], items: maskItems(chosen.id, version?.selection) });
  };

  if (photo === null) {
    return <section className="photo-layers" aria-label={labels.Layers} data-test="layers-panel">
      <p className="caption photo-layers-empty" data-test="layers-empty">{said['Choose a photo to see its layers.']}</p>
    </section>;
  }
  const off = chosen === undefined || isGradeLayer(chosen);
  const lockedNow = chosen?.locked === true;
  const rowFocus = selected !== null && rows.some(row => row.layer.id === selected) ? selected : rows[0]?.layer.id;
  const tools = [
    { id: 'new-pixel', label: labels['New pixel layer'], Icon: ImagePlus, disabled: working, run: () => { void addNew('pixel'); } },
    { id: 'new-adjust', label: labels['New adjustment layer'], Icon: SlidersHorizontal, disabled: working, run: () => { void addNew('adjust'); } },
    { id: 'new-smooth', label: labels['New smoothing layer'], Icon: Sparkles, disabled: working, run: () => { void addNew('smooth'); } },
    { id: 'new-liquify', label: labels['New liquify layer'], Icon: Droplet, disabled: working, run: () => { void addNew('liquify'); } },
  ] as const;
  return <section className="photo-layers" aria-label={labels.Layers} data-photo={photo.id} data-selected={selected ?? undefined} data-test="layers-panel">
    <div className="photo-layers-head" role="group" aria-label={labels.Layers}>
      <select className="field photo-layers-blend" aria-label={labels['Blend mode']} title={labels['Blend mode']} disabled={settingsOff}
        value={chosen?.blend ?? 'normal'} onChange={(event) => {
          if (chosen !== undefined) setOf(chosen, { blend: event.target.value as Composite });
          event.currentTarget.blur();
        }} data-test="layer-blend">
        {COMPOSITES.map(mode => <option key={mode} value={mode}>{composites[mode]}</option>)}
      </select>
      <label className="photo-layers-opacity">
        <span className="caption">{labels.Opacity}</span>
        <input type="range" min={0} max={100} step={1} value={shownOpacity} disabled={settingsOff} aria-label={labels.Opacity}
          aria-valuetext={`${shownOpacity}%`} {...opacityDrag} onDoubleClick={() => { if (!settingsOff) { setDragged(1); gesture.commit(opacityOps(1)); } }} data-test="layer-opacity" />
        <output className="mono photo-layers-percent" data-test="layer-opacity-value">{`${shownOpacity}%`}</output>
      </label>
      <span className="photo-gap" />
      <button type="button" className="icon-btn" aria-label={labels['Copy layers']} title={labels['Copy layers']} disabled={layers.length === 0}
        onClick={() => copy(chosen === undefined || isGradeLayer(chosen) ? null : [chosen.id])} data-test="layers-copy">
        <Copy size={14} aria-hidden="true" /></button>
      <button type="button" className="icon-btn" aria-label={labels['Paste layers']} title={labels['Paste layers']} disabled={copied === null}
        onClick={paste} data-test="layers-paste"><ClipboardPaste size={14} aria-hidden="true" /></button>
    </div>
    {note !== null && <p className="caption photo-layers-note" role="status" data-test="layers-note">{note}</p>}
    <ol ref={list} tabIndex={-1} className="photo-layers-list" role="listbox" aria-label={labels.Layers} aria-describedby={keysHint}
      onKeyDown={listKey} onDragEnd={() => { movingLayer.current = null; setDrop(null); }} data-test="layers-list">
      {rows.map(row => <LayerRow key={row.layer.id} layer={row.layer} virtual={row.virtual} selected={row.layer.id === selected}
        focusable={row.layer.id === rowFocus} version={version?.name ?? ''} picture={pictures.get(row.layer.id)} labels={labels}
        drop={drop !== null && drop.layer === row.layer.id ? drop.side : null} renaming={renaming === row.layer.id}
        onSelect={() => { if (!row.virtual) onSelected(row.layer.id); }}
        onVisible={() => setOf(row.layer, { visible: row.layer.visible === false })}
        onLock={() => setOf(row.layer, { locked: row.layer.locked !== true })}
        onRename={written => rename(row.layer, written)} onStartRename={() => setRenaming(row.layer.id)}
        onMenu={at => rowMenu(row.layer, at)} onDragStart={dragStart(row.layer)} onDragOver={dragOver(row.layer)}
        onDragLeave={() => setDrop(old => (old?.layer === row.layer.id ? null : old))} onDrop={dropOn(row.layer)} />)}
    </ol>
    {rows.length === 1 && rows[0].virtual && <p className="caption photo-layers-empty" data-test="layers-none">{said['This version has no layers yet.']}</p>}
    <p id={keysHint} className="sr-only">{said[onMac() ? 'Drag a layer to move it, or hold ⌥ and press the up or down arrow. Double-click a name to rename it.'
      : 'Drag a layer to move it, or hold Alt and press the up or down arrow. Double-click a name to rename it.']}</p>
    <div className="photo-layers-tools" role="toolbar" aria-label={labels.Layers}>
      {tools.map(({ id, label, Icon, disabled, run }) => <button key={id} type="button" className="icon-btn" aria-label={label} title={label}
        disabled={disabled} onClick={run} data-test={`layers-${id}`}><Icon size={14} aria-hidden="true" /></button>)}
      <span className="photo-layers-split" aria-hidden="true" />
      <button type="button" className="icon-btn" aria-haspopup="menu" aria-label={labels['Add mask']} title={labels['Add mask']}
        disabled={off || lockedNow || chosen?.mask !== undefined} onClick={maskMenu} data-test="layers-mask"><Square size={14} aria-hidden="true" /></button>
      <button type="button" className="icon-btn" aria-label={labels['Paint mask']} title={labels['Paint mask']}
        disabled={off || lockedNow || !tool.available} onClick={() => { if (chosen !== undefined) paintMask(chosen); }} data-test="layers-paint-mask">
        <Pencil size={14} aria-hidden="true" /></button>
      <span className="photo-layers-split" aria-hidden="true" />
      <button type="button" className="icon-btn" aria-label={labels['Duplicate layer']} title={labels['Duplicate layer']}
        disabled={chosen === undefined || !canDuplicate(chosen)} onClick={() => { if (chosen !== undefined) duplicate(chosen); }} data-test="layers-duplicate">
        <SquareStack size={14} aria-hidden="true" /></button>
      <button type="button" className="icon-btn" aria-label={jobWords['Merge down']} title={jobWords['Merge down']}
        disabled={chosen === undefined || !canMergeDown(layers, chosen.id)} onClick={() => { if (chosen !== undefined) mergeDown(chosen); }}
        data-test="layers-merge"><GitMerge size={14} aria-hidden="true" /></button>
      <button type="button" className="icon-btn" aria-label={jobWords.Flatten} title={jobWords.Flatten} disabled={!canFlatten(layers)} onClick={flatten}
        data-test="layers-flatten"><Layers size={14} aria-hidden="true" /></button>
      <button type="button" className="icon-btn" aria-label={labels['Delete layer']} title={`${labels['Delete layer']} (${shortcutOf(deletingKey())})`}
        disabled={chosen === undefined || !canRemove(chosen)} onClick={() => { if (chosen !== undefined) remove(chosen); }} data-test="layers-delete">
        <Trash2 size={14} aria-hidden="true" /></button>
    </div>
    {menu !== null && <ColorMenu menu={menu} onClose={closeMenu} />}
  </section>;
}
