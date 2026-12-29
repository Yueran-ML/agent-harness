/**
 * The tool bar and the options bar of the Photo page (spec of 2026-11-27 §7.7, §7.8 and §17.4), worked out apart from them so
 * that each part can be tried by itself: the tools of the bar in their groups and the keys that their tooltips name; for each
 * kind of tool the controls of its options, in the order that the bar shows them (a slider, a number, a switch, a choice, a
 * colour, the brushes of the liquify tool, the fixed ratio of the marquee), each with its bounds and the words that name it; and
 * the sums that turn what a control shows into what an option holds (a share as a percentage, a size on a slider that grows as
 * it goes, a colour as `#rrggbb`).
 *
 * Every option of §7.7 has exactly one control (`OPTION_CONTROLS`); the bounds are §7.7's where it gives them (a size 1 to 5000,
 * a tolerance 0 to 255) and Photoshop's elsewhere (a spacing 1 % to 1000 %, a feather up to 1000 pixels).
 */
import type { PhotoToolsLabel } from '../../../messages/photoTools';
import { shortcutOf } from '../../../app/system';
import type { AnyToolOptions, LiquifyBrush, SelectMode, ToolColour, ToolKind, ToolOptionsPatch } from '../../photoEngine';
import { LEAST_SIZE, MOST_SIZE, optionOf } from './tools';

/** The tools of the bar, in its groups from the top: moving, selecting, painting, retouching, warping and beauty. */
export const TOOL_BAR: readonly (readonly ToolKind[])[] = [
  ['move', 'transform'],
  ['marquee', 'lasso', 'wand'],
  ['brush', 'eraser', 'fill', 'gradient'],
  ['heal', 'spot_heal', 'clone', 'patch', 'red_eye', 'remove'],
  ['liquify', 'blemish'],
];

/**
 * The keys that choose a tool (§7.8), as its tooltip names them; the tools without one have their Photoshop keys taken by the
 * Photo page (G, X, U, P, R, the digits).
 */
export const TOOL_KEYS: Readonly<Partial<Record<ToolKind, string>>> = {
  move: 'V', transform: 'Ctrl+T', marquee: 'M', lasso: 'L', wand: 'W', brush: 'B', eraser: 'E', spot_heal: 'J', heal: 'Shift+J',
  clone: 'S', liquify: 'Ctrl+Shift+X',
};

/** The tooltip of a tool: its name, and its key where it has one, as the system writes it (⌘T on a Mac). */
export function toolTitle(name: string, kind: ToolKind): string {
  const key = TOOL_KEYS[kind];
  return key === undefined ? name : `${name} (${shortcutOf(key)})`;
}

/** How a number of an option is shown: in pixels of the picture, a share as a percentage, or as it is. */
export type OptionUnit = 'px' | 'percent' | 'number';

/** One of the values that a choice offers, and its name. */
export interface Choice<T extends string = string> { value: T; label: PhotoToolsLabel }

/** A control of the options bar, for the option `name`. */
export type OptionControl =
  /** A number on a slider with a field beside it; `log`: the slider grows as it goes, as a size wants. */
  | { name: string; type: 'slider'; label: PhotoToolsLabel; low: number; high: number; step: number; unit: OptionUnit; log?: boolean }
  /** A number in a field alone. */
  | { name: string; type: 'number'; label: PhotoToolsLabel; low: number; high: number; step: number; unit: OptionUnit }
  | { name: string; type: 'toggle'; label: PhotoToolsLabel }
  | { name: string; type: 'choice'; label: PhotoToolsLabel; choices: readonly Choice[] }
  /** A colour, display sRGB; `none` names what null is where the option takes it (the end of a gradient, transparent). */
  | { name: string; type: 'colour'; label: PhotoToolsLabel; none?: PhotoToolsLabel }
  /** The brushes of the liquify tool, each a button of the picker. */
  | { name: string; type: 'brushes'; label: PhotoToolsLabel; choices: readonly Choice<LiquifyBrush>[] }
  /** The fixed ratio of the marquee: none, or a width and a height. */
  | { name: string; type: 'ratio'; label: PhotoToolsLabel };

/** A number of the options bar: a slider's or a field's. */
export type NumberControl = Extract<OptionControl, { type: 'slider' | 'number' }>;

/** How a selection made is combined with the one there is, as the selection tools and the AI selections choose it. */
export const MODES: readonly Choice<SelectMode>[] = [
  { value: 'replace', label: 'New selection' },
  { value: 'add', label: 'Add to selection' },
  { value: 'subtract', label: 'Subtract from selection' },
  { value: 'intersect', label: 'Intersect with selection' },
];

/** The brushes of the liquify tool (§10), in Photoshop's order. */
export const LIQUIFY_BRUSHES: readonly Choice<LiquifyBrush>[] = [
  { value: 'forward', label: 'Forward warp' },
  { value: 'reconstruct', label: 'Reconstruct' },
  { value: 'smooth', label: 'Smooth' },
  { value: 'twirl_cw', label: 'Twirl clockwise' },
  { value: 'twirl_ccw', label: 'Twirl counterclockwise' },
  { value: 'pucker', label: 'Pucker' },
  { value: 'bloat', label: 'Bloat' },
  { value: 'push_left', label: 'Push left' },
  { value: 'freeze', label: 'Freeze mask' },
  { value: 'thaw', label: 'Thaw mask' },
];

const SIZE: OptionControl = { name: 'size', type: 'slider', label: 'Size', low: LEAST_SIZE, high: MOST_SIZE, step: 1, unit: 'px', log: true };
/** A share 0..1 on a slider, shown as a percentage. */
const share = (name: string, label: PhotoToolsLabel): OptionControl => ({ name, type: 'slider', label, low: 0, high: 1, step: 0.01, unit: 'percent' });
const toggle = (name: string, label: PhotoToolsLabel): OptionControl => ({ name, type: 'toggle', label });
const HARDNESS = share('hardness', 'Hardness');
const OPACITY = share('opacity', 'Opacity');
const FLOW = share('flow', 'Flow');
const SMOOTHING = share('smoothing', 'Smoothing');
/** Of the size, 1 % to 1000 % as Photoshop has it. */
const SPACING: OptionControl = { name: 'spacing', type: 'slider', label: 'Spacing', low: 0.01, high: 10, step: 0.01, unit: 'percent', log: true };
const TOLERANCE: OptionControl = { name: 'tolerance', type: 'number', label: 'Tolerance', low: 0, high: 255, step: 1, unit: 'number' };
const FEATHER: OptionControl = { name: 'feather', type: 'number', label: 'Feather', low: 0, high: 1000, step: 0.1, unit: 'px' };
const MODE: OptionControl = { name: 'mode', type: 'choice', label: 'Mode', choices: MODES };
const COLOUR: OptionControl = { name: 'colour', type: 'colour', label: 'Color' };
const CONTIGUOUS = toggle('contiguous', 'Contiguous');
const ALL_LAYERS = toggle('all_layers', 'Sample all layers');
const ALIGNED = toggle('aligned', 'Aligned');
const PRESSURE = [toggle('pressure_size', 'Pressure for size'), toggle('pressure_opacity', 'Pressure for opacity')];
const SAMPLE: OptionControl = {
  name: 'sample', type: 'choice', label: 'Sample',
  choices: [{ value: 'current_and_below', label: 'Current and below' }, { value: 'current', label: 'Current layer' }, { value: 'all', label: 'All layers' }],
};

/** The controls of each tool's options, in the order that the options bar shows them: one for each option of §7.7. */
export const OPTION_CONTROLS: { readonly [K in ToolKind]: readonly OptionControl[] } = {
  brush: [COLOUR, SIZE, HARDNESS, OPACITY, FLOW, SMOOTHING, SPACING, ...PRESSURE],
  eraser: [SIZE, HARDNESS, OPACITY, FLOW, SMOOTHING, SPACING, ...PRESSURE],
  fill: [COLOUR, TOLERANCE, CONTIGUOUS, ALL_LAYERS, OPACITY],
  gradient: [
    { name: 'shape', type: 'choice', label: 'Shape', choices: [{ value: 'linear', label: 'Linear' }, { value: 'radial', label: 'Radial' }] },
    { name: 'from', type: 'colour', label: 'From' },
    { name: 'to', type: 'colour', label: 'To', none: 'Transparent' },
    OPACITY,
  ],
  move: [],
  transform: [toggle('keep_aspect', 'Keep aspect')],
  marquee: [
    { name: 'shape', type: 'choice', label: 'Shape', choices: [{ value: 'rect', label: 'Rectangle' }, { value: 'ellipse', label: 'Ellipse' }] },
    MODE, FEATHER, { name: 'aspect', type: 'ratio', label: 'Fixed ratio' },
  ],
  lasso: [toggle('polygon', 'Polygonal'), MODE, FEATHER],
  wand: [TOLERANCE, CONTIGUOUS, ALL_LAYERS, toggle('antialias', 'Anti-alias'), MODE],
  heal: [SIZE, HARDNESS, ALIGNED, SAMPLE],
  spot_heal: [
    SIZE, HARDNESS,
    { name: 'kind', type: 'choice', label: 'Type', choices: [{ value: 'content_aware', label: 'Content-aware' }, { value: 'proximity', label: 'Proximity match' }] },
  ],
  clone: [SIZE, HARDNESS, OPACITY, FLOW, ALIGNED, SAMPLE],
  patch: [{ name: 'mode', type: 'choice', label: 'Mode', choices: [{ value: 'source', label: 'Source' }, { value: 'destination', label: 'Destination' }] }],
  red_eye: [share('pupil', 'Pupil size'), share('darken', 'Darken amount')],
  remove: [SIZE],
  liquify: [
    { name: 'brush', type: 'brushes', label: 'Brush', choices: LIQUIFY_BRUSHES },
    SIZE, share('density', 'Density'), share('pressure', 'Pressure'), share('rate', 'Rate'), toggle('show_freeze', 'Show mask'),
  ],
  blemish: [SIZE],
  ai_select: [{ name: 'what', type: 'choice', label: 'What to select', choices: [{ value: 'object', label: 'Object' }, { value: 'sky', label: 'Sky' }] }, MODE],
  faces: [],
};

/** The controls of a tool's options. */
export function controlsOf(kind: ToolKind): readonly OptionControl[] {
  return OPTION_CONTROLS[kind];
}

/** How many places a slider has between its two ends. */
export const SLIDER_PLACES = 1000;

/** How many decimals a step has: 0 of 1, 1 of 0.1, 2 of 0.01. */
function decimalsOf(step: number): number {
  return step >= 1 ? 0 : Math.ceil(-Math.log10(step) - 1e-9);
}

/** A number held within a control's bounds and to its step. */
export function fitted(control: NumberControl, value: number): number {
  const within = Math.min(control.high, Math.max(control.low, value));
  return Number((Math.round(within / control.step) * control.step).toFixed(decimalsOf(control.step)));
}

/** Where a value lies on a slider, 0 to `SLIDER_PLACES`: by its share of the way, or of the way of its logarithm. */
export function placeOf(control: NumberControl, value: number): number {
  const within = Math.min(control.high, Math.max(control.low, value));
  const share = control.type === 'slider' && control.log === true && control.low > 0
    ? Math.log(within / control.low) / Math.log(control.high / control.low)
    : (within - control.low) / (control.high - control.low);
  return Math.round(share * SLIDER_PLACES);
}

/** The value at a place of a slider, held to the control's step. */
export function valueAt(control: NumberControl, place: number): number {
  const share = Math.min(1, Math.max(0, place / SLIDER_PLACES));
  const value = control.type === 'slider' && control.log === true && control.low > 0
    ? control.low * (control.high / control.low) ** share
    : control.low + (control.high - control.low) * share;
  return fitted(control, value);
}

/** What the field of a number shows: a share as a percentage, anything else as it is. */
export function shownOf(control: NumberControl, value: number): number {
  if (control.unit !== 'percent') return fitted(control, value);
  return Number((fitted(control, value) * 100).toFixed(Math.max(0, decimalsOf(control.step) - 2)));
}

/** The value of what was typed into the field of a number, within its bounds; null where it is no number. */
export function typedValue(control: NumberControl, text: string): number | null {
  const number = Number(text.normalize('NFKC').trim().replace('−', '-').replace(/[,。、]/g, '.').replace(/\s*(%|px)$/i, ''));
  if (text.trim() === '' || !Number.isFinite(number)) return null;
  return fitted(control, control.unit === 'percent' ? number / 100 : number);
}

/** A colour of a tool as an `<input type="color">` takes it: `#rrggbb`. */
export function hexOf(colour: ToolColour): string {
  return `#${colour.map(channel => Math.round(Math.min(1, Math.max(0, channel)) * 255).toString(16).padStart(2, '0')).join('')}`;
}

/** A colour of a tool from `#rrggbb`, each channel 0..1; null where it is not one. */
export function colourOf(hex: string): ToolColour | null {
  const found = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(hex.trim());
  if (found === null) return null;
  return [Number.parseInt(found[1], 16) / 255, Number.parseInt(found[2], 16) / 255, Number.parseInt(found[3], 16) / 255];
}

/** Whether a value is a colour of a tool: three numbers. */
export function isColour(value: unknown): value is ToolColour {
  return Array.isArray(value) && value.length === 3 && value.every(each => typeof each === 'number' && Number.isFinite(each));
}

/** The fixed ratio of a marquee where it has one, a width and a height that are both more than 0. */
export function ratioOf(value: unknown): [number, number] | null {
  return Array.isArray(value) && value.length === 2 && value.every(each => typeof each === 'number' && Number.isFinite(each) && each > 0)
    ? [value[0] as number, value[1] as number] : null;
}

/** The ratio that a marquee is held to as Fixed ratio is turned on: a square. */
export const FIRST_RATIO: readonly [number, number] = [1, 1];

const SELECT_MODES: ReadonlySet<string> = new Set(MODES.map(each => each.value));

/** How the tool's selections are combined with the one there is: its `mode` where it is a mode of selection, else a new selection. */
export function modeOf(options: AnyToolOptions | null): SelectMode {
  const mode = options === null ? undefined : optionOf(options, 'mode');
  return typeof mode === 'string' && SELECT_MODES.has(mode) ? mode as SelectMode : 'replace';
}

/** The options that change one option of a tool to `value`, as `photo.tool.set` takes them. */
export function optionPatch(name: string, value: unknown): ToolOptionsPatch {
  return { [name]: value } as ToolOptionsPatch;
}
