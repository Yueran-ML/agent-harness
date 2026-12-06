/**
 * The tools of the Photo page (spec of 2026-11-27 §7.7 and §7.8), worked out apart from the page so that each part can be tried by
 * itself: the kinds and their names, the options that each starts from, which work on a layer and which paint into a mask, the
 * cursor that each shows, what the page asks `photo.tool` to bind (`bindOf`), and the keys of a tool bound on the photo.
 *
 * The page chooses the tool and its options and turns keys into options and actions; the engine runs the tool on the pointer of
 * its view, draws its cursor and previews, and applies each stroke as one step.
 */
import type { Key } from '../../../app/keys';
import { onMac } from '../../../app/system';
import type { PhotoToolsLabel } from '../../../messages/photoTools';
import type {
  AnyToolOptions, PhotoToolSpec, ToolColour, ToolKind, ToolOptionsOf, ToolOptionsPatch, ToolTarget,
} from '../../photoEngine';

/** Every tool, in the order of §7.7. */
export const TOOL_KINDS: readonly ToolKind[] = [
  'brush', 'eraser', 'fill', 'gradient', 'move', 'transform', 'marquee', 'lasso', 'wand', 'heal', 'spot_heal', 'clone', 'patch',
  'red_eye', 'remove', 'liquify', 'blemish', 'ai_select', 'faces',
];

/** The name of each tool, as `label.studio.photoTools` has it. */
export const TOOL_NAMES: Readonly<Record<ToolKind, PhotoToolsLabel>> = {
  brush: 'Brush', eraser: 'Eraser', fill: 'Fill', gradient: 'Gradient', move: 'Move', transform: 'Free transform', marquee: 'Marquee',
  lasso: 'Lasso', wand: 'Magic wand', heal: 'Healing brush', spot_heal: 'Spot healing brush', clone: 'Clone stamp', patch: 'Patch',
  red_eye: 'Red eye', remove: 'Remove', liquify: 'Liquify', blemish: 'Blemish removal', ai_select: 'AI select', faces: 'Faces',
};

/** The bounds of a tool's size, in pixels of the picture. */
export const LEAST_SIZE = 1;
export const MOST_SIZE = 5000;
/** What `[` and `]` change a size by (a share of it, at least a pixel), and Shift with them a hardness. */
export const SIZE_STEP = 0.1;
export const HARDNESS_STEP = 0.25;
/** The hardness that the brush and the eraser start from on a mask (on pixels, 0.8). */
export const MASK_HARDNESS = 0.5;
/** The colours that a tool starts from, and that D gives it again: black, and white at the end of a gradient. */
export const BLACK: ToolColour = [0, 0, 0];
export const WHITE: ToolColour = [1, 1, 1];

const BRUSH: ToolOptionsOf['brush'] = {
  size: 40, hardness: 0.8, opacity: 1, flow: 1, spacing: 0.25, pressure_size: true, pressure_opacity: false, colour: BLACK, smoothing: 0.1,
};

/** The options that each tool starts from on pixels (§7.7). */
export const DEFAULT_OPTIONS: { readonly [K in ToolKind]: ToolOptionsOf[K] } = {
  brush: BRUSH,
  eraser: {
    size: BRUSH.size, hardness: BRUSH.hardness, opacity: BRUSH.opacity, flow: BRUSH.flow, spacing: BRUSH.spacing,
    pressure_size: BRUSH.pressure_size, pressure_opacity: BRUSH.pressure_opacity, smoothing: BRUSH.smoothing,
  },
  fill: { colour: BLACK, tolerance: 32, contiguous: true, all_layers: true, opacity: 1 },
  gradient: { shape: 'linear', from: BLACK, to: WHITE, opacity: 1 },
  move: {},
  transform: { keep_aspect: false },
  marquee: { shape: 'rect', mode: 'replace', feather: 0, aspect: null },
  lasso: { polygon: false, mode: 'replace', feather: 0 },
  wand: { tolerance: 32, contiguous: true, all_layers: true, mode: 'replace', antialias: true },
  heal: { size: 40, hardness: 0.5, aligned: true, sample: 'current_and_below' },
  spot_heal: { size: 30, hardness: 0.5, kind: 'content_aware' },
  clone: { size: 40, hardness: 0.5, opacity: 1, flow: 1, aligned: true, sample: 'current_and_below' },
  patch: { mode: 'source' },
  red_eye: { pupil: 0.5, darken: 0.5 },
  remove: { size: 40 },
  liquify: { brush: 'forward', size: 100, density: 0.5, pressure: 0.5, rate: 0.8, show_freeze: true },
  blemish: { size: 20 },
  ai_select: { what: 'object', mode: 'replace' },
  faces: {},
};

/** The options that a tool starts from, a copy of its own: on a mask, the brush and the eraser are softer. */
export function defaultOptions<K extends ToolKind>(kind: K, target: ToolTarget = 'pixels'): ToolOptionsOf[K] {
  const options = structuredClone(DEFAULT_OPTIONS[kind]);
  return target === 'mask' && (kind === 'brush' || kind === 'eraser') ? { ...options, hardness: MASK_HARDNESS } : options;
}

/** An option of a tool by its name, whatever the tool: undefined where it has none of that name. */
export function optionOf(options: object, name: string): unknown {
  return (options as Readonly<Record<string, unknown>>)[name];
}

/** Whether a tool has an option of that name. */
export function hasOption(kind: ToolKind, name: string): boolean {
  return Object.hasOwn(DEFAULT_OPTIONS[kind], name);
}

/** The brush, the eraser, the fill and the gradient paint into the pixels of a layer or into its mask (`target`). */
const TARGETED: ReadonlySet<ToolKind> = new Set<ToolKind>(['brush', 'eraser', 'fill', 'gradient']);
/** The tools that work on the layer chosen in the Layers panel, and cannot be bound without one (§7.7). */
const ON_A_LAYER: ReadonlySet<ToolKind> = new Set<ToolKind>(['brush', 'eraser', 'fill', 'gradient', 'move', 'transform']);
/** The tools that paint into the Retouch layer: the one chosen where it is a pixel layer, else the engine's (§7.7). */
const RETOUCHING: ReadonlySet<ToolKind> = new Set<ToolKind>(['heal', 'spot_heal', 'clone', 'patch', 'red_eye', 'remove']);
/** The tools that select. */
const SELECTING: ReadonlySet<ToolKind> = new Set<ToolKind>(['marquee', 'lasso', 'wand', 'ai_select']);
/** The tools whose options have colours, which D sets back. */
const COLOURED: ReadonlySet<ToolKind> = new Set<ToolKind>(['brush', 'fill', 'gradient']);

/** Whether a tool paints into the pixels of a layer or into its mask, as `target` says. */
export function takesTarget(kind: ToolKind): boolean {
  return TARGETED.has(kind);
}

/** Whether a tool works on the layer chosen in the Layers panel, and is not bound without one that it can work on. */
export function needsLayer(kind: ToolKind): boolean {
  return ON_A_LAYER.has(kind);
}

/** Whether a tool selects: Ctrl+A selects all while one is bound. */
export function isSelectionTool(kind: ToolKind): boolean {
  return SELECTING.has(kind);
}

/** The cursor that the view shows while a tool is bound: none where the engine draws a ring, a cross to select, arrows to move. */
export type ToolCursor = 'none' | 'crosshair' | 'move' | 'arrow';

/** The cursor of a tool (§7.2): the engine draws the ring of a brush itself. */
export function cursorOf(kind: ToolKind): ToolCursor {
  switch (kind) {
    case 'brush': case 'eraser': case 'heal': case 'spot_heal': case 'clone': case 'remove': case 'liquify': case 'blemish':
      return 'none';
    case 'move': case 'transform':
      return 'move';
    case 'faces':
      return 'arrow';
    default:
      return 'crosshair';
  }
}

/** What a tool needs to know of the layer chosen in the Layers panel: its id, its kind (`pixel`, `adjust`, `grade`…) and its lock. */
export interface ChosenLayer { id: string; kind: string; locked: boolean }

/** The names of the layers that a tool makes, in the page's language: the Retouch layer, a Liquify layer, the beauty layer. */
export type ToolNames = Readonly<Record<'Retouch' | 'Liquify' | 'Beauty', string>>;

/**
 * The layer that a tool is bound with, or undefined where it takes none: a pixel layer that is not locked for what paints pixels,
 * moves or transforms; any layer that is not locked and is not the grade layer for a mask; for the retouching tools the one chosen
 * where it is a pixel layer that is not locked (else the engine finds or makes the Retouch layer); and for the magic wand a pixel
 * layer, whose own pixels it reads where it does not sample all layers.
 */
export function layerOf(kind: ToolKind, layer: ChosenLayer | null, target: ToolTarget): string | undefined {
  if (layer === null) return undefined;
  const pixels = layer.kind === 'pixel';
  if (kind === 'wand') return pixels ? layer.id : undefined;
  if (!ON_A_LAYER.has(kind) && !RETOUCHING.has(kind)) return undefined;
  if (layer.locked) return undefined;
  if (TARGETED.has(kind) && target === 'mask') return layer.kind === 'grade' ? undefined : layer.id;
  return pixels ? layer.id : undefined;
}

/** The name of the layer that a tool makes where it makes one (§7.2), in the page's language. */
export function nameOf(kind: ToolKind, words: ToolNames): string | undefined {
  if (RETOUCHING.has(kind)) return words.Retouch;
  if (kind === 'liquify') return words.Liquify;
  if (kind === 'blemish') return words.Beauty;
  return undefined;
}

/**
 * What `photo.tool` is asked to bind for a tool chosen with its options: its kind, the layer that it works on (`layerOf`), its
 * target where it takes one, the name of a layer that it makes, and its options whole. None where the tool works on a layer and
 * the layer chosen is not one that it can work on (or none is chosen).
 */
export function bindOf(kind: ToolKind, layer: ChosenLayer | null, options: ToolOptionsPatch, words: ToolNames, target: ToolTarget = 'pixels'): PhotoToolSpec | null {
  const on: ToolTarget = TARGETED.has(kind) ? target : 'pixels';
  const id = layerOf(kind, layer, on);
  if (ON_A_LAYER.has(kind) && id === undefined) return null;
  const name = nameOf(kind, words);
  return {
    kind,
    ...(id === undefined ? {} : { layer: id }),
    ...(TARGETED.has(kind) ? { target: on } : {}),
    ...(name === undefined ? {} : { name }),
    options: { ...options },
  };
}

/** A tool as the page has chosen it: its kind, its options whole, and what it paints into. */
export interface ChosenTool { kind: ToolKind; options: AnyToolOptions; target: ToolTarget }

/** Options laid one over another, the later winning, as one tool's. */
function laid(...layers: (object | undefined)[]): AnyToolOptions {
  return Object.assign({}, ...layers) as AnyToolOptions;
}

/**
 * A tool chosen: its options those that it starts from, then those that it had when it was used last (`kept`), then those given;
 * its target the one given, on pixels where none is, and for a tool that takes none.
 */
export function chosenTool(kind: ToolKind, given: { options?: ToolOptionsPatch; target?: ToolTarget }, kept?: AnyToolOptions): ChosenTool {
  const target: ToolTarget = TARGETED.has(kind) ? given.target ?? 'pixels' : 'pixels';
  return { kind, options: laid(defaultOptions(kind, target), kept, given.options), target };
}

/** A tool with some of its options changed. */
export function withOptions(tool: ChosenTool, patch: ToolOptionsPatch): ChosenTool {
  return { ...tool, options: laid(tool.options, patch) };
}

/**
 * A tool that paints into the other target: a hardness that is the one that it starts from on the first is the one that it starts
 * from on the other, as Photoshop softens a brush on a mask; what was set by hand is kept.
 */
export function retargeted(tool: ChosenTool, target: ToolTarget): ChosenTool {
  if (!TARGETED.has(tool.kind) || tool.target === target) return tool;
  const hardness = optionOf(tool.options, 'hardness');
  const was = optionOf(defaultOptions(tool.kind, tool.target), 'hardness');
  if (hardness === undefined || hardness !== was) return { ...tool, target };
  return { ...tool, target, options: laid(tool.options, { hardness: optionOf(defaultOptions(tool.kind, target), 'hardness') }) };
}

/** The options of a patch that change those of a tool: none where every one is as it is. */
export function changedOptions(options: AnyToolOptions, patch: ToolOptionsPatch): ToolOptionsPatch | null {
  const changes = Object.entries(patch).filter(([name, value]) => JSON.stringify(optionOf(options, name)) !== JSON.stringify(value));
  return changes.length === 0 ? null : Object.fromEntries(changes) as ToolOptionsPatch;
}

/** A size made a tenth larger or smaller by `]` or `[`, by a pixel at least, within the bounds of a size. */
export function resized(size: number, by: 1 | -1): number {
  const next = by > 0 ? Math.max(size + 1, Math.round(size * (1 + SIZE_STEP))) : Math.min(size - 1, Math.round(size * (1 - SIZE_STEP)));
  return Math.min(MOST_SIZE, Math.max(LEAST_SIZE, next));
}

/** A hardness made a quarter harder or softer by Shift with `]` or `[`, within 0 and 1. */
export function hardened(hardness: number, by: 1 | -1): number {
  return Math.min(1, Math.max(0, Math.round((hardness + by * HARDNESS_STEP) * 100) / 100));
}

/** The colours that D gives a tool again: black, and black to white for a gradient; none of a tool without colours. */
export function defaultColours(kind: ToolKind): ToolOptionsPatch | null {
  if (!COLOURED.has(kind)) return null;
  return kind === 'gradient' ? { from: structuredClone(BLACK), to: structuredClone(WHITE) } : { colour: structuredClone(BLACK) };
}

/** An affine map of a pixel layer, `[a, b, c, d, e, f]`: x' = a·x + c·y + e, y' = b·x + d·y + f. */
export type LayerTransform = [a: number, b: number, c: number, d: number, e: number, f: number];

/** A pixel layer's transform moved by `dx`, `dy` pixels of the picture (the identity where it has none). */
export function nudged(transform: readonly number[] | undefined, dx: number, dy: number): LayerTransform {
  const [a, b, c, d, e, f] = transform !== undefined && transform.length === 6 ? transform : [1, 0, 0, 1, 0, 0];
  return [a, b, c, d, e + dx, f + dy];
}

/** What a key asks of a tool, or of the photo that a tool is bound on. */
export type ToolKeyCommand =
  /** Choose a tool by its shortcut. */
  | { kind: 'tool'; tool: ToolKind }
  | { kind: 'size'; by: 1 | -1 }
  | { kind: 'hardness'; by: 1 | -1 }
  /** Esc: cancel the stroke, or put the tool away where none is under way. */
  | { kind: 'cancel' }
  | { kind: 'commit' }
  | { kind: 'colours' }
  | { kind: 'select'; shape: 'all' | 'none' | 'invert' }
  /** Layer via Copy, Layer via Cut, Copy Merged. */
  | { kind: 'copy'; how: 'copy' | 'cut' | 'merged' }
  /** Merge the layer chosen into the one below it. */
  | { kind: 'merge' }
  /** Move the pixel layer by pixels of the picture, with the move tool. */
  | { kind: 'nudge'; by: [dx: number, dy: number] };

/** What the keys of the tools need to know: the tool bound now, and whether Copy Merged has a clipboard of layers to go into. */
export interface ToolKeyContext { bound: ToolKind | null; clipboard: boolean }

/** The tools that a letter chooses (§7.8): the others' keys of Photoshop are the Photo page's (G, X, U, P, R and the digits). */
const SHORTCUTS: Readonly<Partial<Record<string, ToolKind>>> = {
  v: 'move', m: 'marquee', l: 'lasso', w: 'wand', b: 'brush', e: 'eraser', j: 'spot_heal', s: 'clone',
};
/** Where the arrow keys move a layer. */
const ARROWS: Readonly<Partial<Record<string, readonly [number, number]>>> = {
  ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1],
};

/**
 * The keys of the tools, as Photoshop has them (§7.8). A letter chooses a tool, whether one is bound or not: V move, M marquee, L
 * lasso, W magic wand, B brush, E eraser, J spot healing and Shift+J healing, S clone stamp, Ctrl+T free transform, Ctrl+Shift+X
 * liquify. While a tool is bound: `[` and `]` make it smaller and larger, and with Shift softer and harder; Esc cancels its stroke
 * (or puts it away) and Enter applies it; D gives it its colours again; Ctrl+D deselects, Ctrl+Shift+I inverts the selection and,
 * with a tool that selects, Ctrl+A selects all; Ctrl+J and Ctrl+Shift+J make a layer of the selection by copying and by cutting it,
 * Ctrl+Shift+C copies it merged where there is a clipboard of layers, and Ctrl+E merges the layer down; the arrows move the layer
 * of the move tool by a pixel, ten with Shift. A key held down goes on only for a size, a hardness and a move. On a Mac ⌘ is held
 * in the place of Ctrl, as Photoshop there has it (⌘T, ⌘J, ⇧⌘J); elsewhere these keys stay with Ctrl alone.
 */
export function toolKey(key: Key, context: ToolKeyContext): ToolKeyCommand | null {
  if (key.composing || (key.meta && !onMac())) return null;
  const letter = /^Key([A-Z])$/.exec(key.code ?? '')?.[1]?.toLowerCase() ?? (key.key.length === 1 ? key.key.toLowerCase() : '');
  const bound = context.bound;
  if (key.ctrl || key.meta) {
    if (key.alt || key.repeat) return null;
    if (key.shift) {
      if (letter === 'x') return { kind: 'tool', tool: 'liquify' };
      if (bound === null) return null;
      if (letter === 'i') return { kind: 'select', shape: 'invert' };
      if (letter === 'j') return { kind: 'copy', how: 'cut' };
      if (letter === 'c') return context.clipboard ? { kind: 'copy', how: 'merged' } : null;
      return null;
    }
    if (letter === 't') return { kind: 'tool', tool: 'transform' };
    if (bound === null) return null;
    if (letter === 'd') return { kind: 'select', shape: 'none' };
    if (letter === 'a') return isSelectionTool(bound) ? { kind: 'select', shape: 'all' } : null;
    if (letter === 'j') return { kind: 'copy', how: 'copy' };
    if (letter === 'e') return { kind: 'merge' };
    return null;
  }
  if (key.alt) return null;
  // `[` and `]` by where they lie, as Shift types braces with them on many layouts.
  const bracket = key.code === 'BracketLeft' || key.key === '[' || key.key === '{' ? -1
    : key.code === 'BracketRight' || key.key === ']' || key.key === '}' ? 1 : 0;
  if (bracket !== 0) {
    if (bound === null) return null;
    if (key.shift) return hasOption(bound, 'hardness') ? { kind: 'hardness', by: bracket } : null;
    return hasOption(bound, 'size') ? { kind: 'size', by: bracket } : null;
  }
  const arrow = ARROWS[key.key];
  if (arrow !== undefined) {
    if (bound !== 'move') return null;
    const step = key.shift ? 10 : 1;
    return { kind: 'nudge', by: [arrow[0] * step, arrow[1] * step] };
  }
  if (key.repeat) return null;
  if (key.key === 'Escape') return bound === null ? null : { kind: 'cancel' };
  if (key.key === 'Enter') return bound === null ? null : { kind: 'commit' };
  if (key.shift) return letter === 'j' ? { kind: 'tool', tool: 'heal' } : null;
  if (letter === 'd') return bound !== null && COLOURED.has(bound) ? { kind: 'colours' } : null;
  const tool = SHORTCUTS[letter];
  return tool === undefined ? null : { kind: 'tool', tool };
}
