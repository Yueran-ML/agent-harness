/**
 * What the panel of HDR Vivid knows of the syntax of its metadata (T/UWA 005.1-2022, 7.3 and 7.4;
 * `engine/PROTOCOL.md`, The HDR of an export), and how what it shows becomes the `hdr.vivid` of
 * `render.start` and comes back from it.
 *
 * Here are the fields of a set of tone mapping parameters, each with the bits that the stream
 * gives it and how its code is a number (7.4.10 to 7.4.27); the transfer of PQ (SMPTE ST 2084),
 * to name a display by its nits where the syntax names it by a code; and the draft of the panel.
 * No curve is made here: the engine makes them (`render.hdr.preview`), and tells what is wrong
 * with a value by the path of its field.
 */
import type { HdrFault, HdrPreview, RenderVivid, RenderVividBase, RenderVividSet, RenderVividSpline } from '../../engine';

/** A field of the syntax that is a number: the bits of its code, and the number that a code is (`code × scale + offset`). */
export interface FieldSpec {
  bits: number;
  scale: number;
  offset: number;
  /** The decimals that the number is shown with. */
  digits: number;
}

const spec = (bits: number, scale: number, digits: number, offset = 0): FieldSpec => ({ bits, scale, offset, digits });

/** The numbers of a base curve (7.4.10 to 7.4.14, 7.4.19): `m_p` is 10 × code / 16383, and so on. */
export const BASE_FIELDS = {
  m_p: spec(14, 10 / 16383, 3),
  m_m: spec(6, 0.1, 1),
  m_a: spec(10, 1 / 1023, 3),
  m_b: spec(10, 0.25 / 1023, 4),
  m_n: spec(6, 0.1, 1),
  delta: spec(7, 1 / 127, 3),
} satisfies Partial<Record<keyof RenderVividBase, FieldSpec>>;
export type BaseField = keyof typeof BASE_FIELDS;
export const BASE_ORDER: readonly BaseField[] = ['m_p', 'm_m', 'm_a', 'm_b', 'm_n'];

/** The numbers of an interval of cubic spline (7.4.24 to 7.4.27): the strength is 2 × code / 255 − 1. */
export const SPLINE_FIELDS = {
  th: spec(12, 1 / 4095, 4),
  delta1: spec(10, 0.25 / 1023, 4),
  delta2: spec(10, 0.25 / 1023, 4),
  strength: spec(8, 2 / 255, 3, -1),
} satisfies Partial<Record<keyof RenderVividSpline, FieldSpec>>;
export type SplineField = keyof typeof SPLINE_FIELDS;
export const SPLINE_ORDER: readonly SplineField[] = ['th', 'delta1', 'delta2', 'strength'];

/** A gain of colour saturation (7.4.30): code / 128. */
export const GAIN: FieldSpec = spec(8, 1 / 128, 3);
/** `3Spline_TH_enable_MB` (7.4.23), which the modes 0 and 2 carry: 8 bits. */
export const MB_BITS = 8;
/** The most sets of parameters, intervals of spline of a set, and gains that the syntax has. */
export const MOST_SETS = 2;
export const MOST_SPLINES = 2;
export const MOST_GAINS = 7;
/** The displays that a curve is made for: of more than 100 and no more than 10000 nits. */
export const TARGET_NITS = { low: 101, high: 10000 } as const;
/** The code of a target that says a set is for SDR (7.4.8). */
export const SDR_TARGET = 2080;

/** The greatest code of a field. */
export const mostCode = (field: FieldSpec): number => 2 ** field.bits - 1;
/** The number that a code of a field is. */
export const toNumber = (field: FieldSpec, code: number): number => code * field.scale + field.offset;
/** The code of a field nearest to a number, within the codes that the field holds. */
export function toCode(field: FieldSpec, value: number): number {
  const code = Math.round((value - field.offset) / field.scale);
  return Math.min(mostCode(field), Math.max(0, Number.isFinite(code) ? code : 0));
}

/** Whether a mode of spline carries `3Spline_TH_enable_MB`: the modes 0 and 2, and no other. */
export const carriesMb = (mode: number): boolean => mode === 0 || mode === 2;
/**
 * What the code of `3Spline_TH_enable_MB` says (7.4.23): of the mode 0, a slope in its six high
 * bits (over 63) and an offset in its two low bits (times 0.1 / 3); of the others, the code
 * times 1.1 / 255.
 */
export function mbValues(mode: number, code: number): { slope: number; offset: number | null } {
  return mode === 0 ? { slope: (code >> 2) / 63, offset: (code & 3) * 0.1 / 3 } : { slope: code * 1.1 / 255, offset: null };
}

// SMPTE ST 2084, as the standard has it in 6.8: a value of PQ from 0 to 1, and nits from 0 to 10000.
const M1 = 2610 / 16384, M2 = 2523 / 4096 * 128, C1 = 3424 / 4096, C2 = 2413 / 4096 * 32, C3 = 2392 / 4096 * 32;
/** The value of PQ of nits. */
export function pqOfNits(nits: number): number {
  const y = Math.min(1, Math.max(0, nits / 10000)) ** M1;
  return ((C1 + C2 * y) / (1 + C3 * y)) ** M2;
}
/** The nits of a value of PQ. */
export function nitsOfPq(value: number): number {
  const p = Math.min(1, Math.max(0, value)) ** (1 / M2);
  return 10000 * (Math.max(p - C1, 0) / (C2 - C3 * p)) ** (1 / M1);
}
/** The code of 12 bits of a display of `nits`: its PQ × 4095, to the nearest. */
export const targetCode = (nits: number): number => Math.round(pqOfNits(nits) * 4095);
/**
 * The nits of a display by its code: a code is the code of several whole numbers of nits (of four
 * about 1000), so the roundest of them is given, as whoever set the display most likely named it
 * (1000 for the code 3079, not 1001); to the nit where none of them has that code.
 */
export function targetNits(code: number): number {
  const nits = nitsOfPq(code / 4095);
  for (const step of [1000, 500, 100, 50, 10, 5, 1]) {
    const round = Math.round(nits / step) * step;
    if (round > 0 && targetCode(round) === code) return round;
  }
  return Math.round(nits);
}

/** What the panel holds: everything that it shows, whichever curve is chosen, so that nothing is lost by choosing another. */
export interface VividDraft {
  enabled: boolean;
  statistics: 'frame' | 'scene';
  curve: 'display' | 'base' | 'given';
  /** The most nits of the displays, one or two. */
  targets: number[];
  /** The set of each display, of the curve `given`: its `target` is that of its display. */
  sets: RenderVividSet[];
  /** The gains of colour saturation, as codes. */
  saturation: number[];
}

/** A display that a panel begins with: 500 nits, the consumer display that the standard's own guide names for monitoring (T/UWA 005.2-1, 12.2). */
export const FIRST_TARGET = 500;

const withinTargets = (nits: number) => Math.min(TARGET_NITS.high, Math.max(TARGET_NITS.low, Math.round(nits)));

/** A set that says nothing but its display: no base curve (the display makes its own), and no spline. */
export const bareSet = (nits: number): RenderVividSet => ({ target: targetCode(nits), splines: [] });

/**
 * The draft that shows `value`, the `hdr.vivid` of an export. What `value` does not say (the
 * displays, where its curve is the display's own; the sets, where it is not `given`) is kept from
 * `before`, the draft that the panel held.
 */
export function draftOf(value: RenderVivid | undefined, before?: VividDraft): VividDraft {
  const curve = value?.curve ?? 'display';
  let targets = before?.targets ?? [FIRST_TARGET];
  let sets = before?.sets ?? [];
  if (curve === 'base' && value?.targets?.length) targets = value.targets.slice(0, MOST_SETS);
  if (curve === 'given' && value?.sets?.length) {
    sets = value.sets.slice(0, MOST_SETS).map(set => ({ ...set, splines: set.splines ?? [] }));
    // A set for SDR names no display of HDR: it is shown at the least that the panel takes.
    targets = sets.map(set => withinTargets(targetNits(set.target)));
  }
  // A set for each display, in their order.
  sets = targets.map((nits, at) => sets[at] ?? bareSet(nits));
  return {
    enabled: value?.enabled ?? false,
    statistics: value?.statistics ?? 'frame',
    curve,
    targets,
    sets,
    saturation: value?.saturation ?? before?.saturation ?? [],
  };
}

/**
 * The `hdr.vivid` that a draft is: only what its curve takes (the engine refuses displays without
 * the curve `base`, and sets without the curve `given`), and what is the engine's own left out.
 */
export function valueOf(draft: VividDraft): RenderVivid {
  const value: RenderVivid = { enabled: draft.enabled };
  if (draft.statistics === 'scene') value.statistics = 'scene';
  if (draft.curve !== 'display') value.curve = draft.curve;
  if (draft.curve === 'base') value.targets = [...draft.targets];
  if (draft.curve === 'given') value.sets = draft.sets.map((set, at) => setOf(set, draft.targets[at]));
  if (draft.saturation.length) value.saturation = [...draft.saturation];
  return value;
}

/** A set as it is sent: its target that of its display (unless it is for SDR, which is kept), its splines only where it has any, and `mb` only of the modes that carry it. */
function setOf(set: RenderVividSet, nits: number | undefined): RenderVividSet {
  const sent: RenderVividSet = { target: set.target === SDR_TARGET || nits === undefined ? set.target : targetCode(nits) };
  if (set.base) sent.base = { ...set.base };
  if (set.splines?.length) sent.splines = set.splines.map(spline => ({ ...spline }));
  return sent;
}

/** Whether two values of `hdr.vivid` say the same. */
export const sameValue = (one: RenderVivid | undefined, other: RenderVivid | undefined): boolean =>
  JSON.stringify(one ?? null) === JSON.stringify(other ?? null);

/** A draft with a display more, where the syntax has room for one: half the luminance of the last, no less than the least. */
export function withTarget(draft: VividDraft): VividDraft {
  if (draft.targets.length >= MOST_SETS) return draft;
  const last = draft.targets.at(-1) ?? FIRST_TARGET;
  let nits = withinTargets(last / 2);
  if (draft.targets.includes(nits)) nits = withinTargets(nits + 100);
  return { ...draft, targets: [...draft.targets, nits], sets: [...draft.sets, bareSet(nits)] };
}

/** A draft without display `at`, where it has another. */
export function withoutTarget(draft: VividDraft, at: number): VividDraft {
  if (draft.targets.length <= 1) return draft;
  return { ...draft, targets: draft.targets.filter((_, index) => index !== at), sets: draft.sets.filter((_, index) => index !== at) };
}

/** A draft whose display `at` is of `nits`: its set keeps its parameters and takes the target. */
export function withTargetNits(draft: VividDraft, at: number, nits: number): VividDraft {
  const kept = withinTargets(nits);
  return {
    ...draft,
    targets: draft.targets.map((each, index) => index === at ? kept : each),
    sets: draft.sets.map((set, index) => index === at && set.target !== SDR_TARGET ? { ...set, target: targetCode(kept) } : set),
  };
}

/** A draft whose set `at` is made by `change`. */
export function withSet(draft: VividDraft, at: number, change: (set: RenderVividSet) => RenderVividSet): VividDraft {
  return { ...draft, sets: draft.sets.map((set, index) => index === at ? change(set) : set) };
}

/**
 * Reset to reference: set `at` filled with the base curve that its display makes of the
 * statistics itself, as the engine told it, and without splines. Nothing where the engine told
 * none for that display.
 */
export function resetToReference(draft: VividDraft, at: number, base: RenderVividBase | undefined): VividDraft {
  if (!base) return draft;
  return withSet(draft, at, set => ({ target: set.target, base: { ...base }, splines: [] }));
}

/** A set without its base curve: its display makes its own. */
export function withoutBase(set: RenderVividSet): RenderVividSet {
  const next = { ...set };
  delete next.base;
  return next;
}

/** Copy from the first set: set `at` given the parameters of the first, and keeping its own display. */
export function copyFromFirst(draft: VividDraft, at: number): VividDraft {
  const first = draft.sets[0];
  if (at === 0 || !first) return draft;
  return withSet(draft, at, set => ({
    target: set.target,
    ...(first.base ? { base: { ...first.base } } : {}),
    splines: (first.splines ?? []).map(spline => ({ ...spline })),
  }));
}

/**
 * A spline as it is first added. The standard gives no spline to begin from: this is a
 * placeholder of the mode 1 (which carries no MB), every threshold at 0 and the code of strength
 * nearest to none, for the user to set.
 */
export const firstSpline = (): RenderVividSpline => ({ mode: 1, th: 0, delta1: 0, delta2: 0, strength: 128 });

/** A spline of another mode: `mb` taken where the mode carries it (0 where it had none), and dropped where it does not. */
export function withMode(spline: RenderVividSpline, mode: RenderVividSpline['mode']): RenderVividSpline {
  const { mb, ...rest } = spline;
  return carriesMb(mode) ? { ...rest, mode, mb: mb ?? 0 } : { ...rest, mode };
}

/** The reference of display `at` of a preview: by the display asked for at that place, or the one that the set of that place has. */
export function referenceOf(preview: HdrPreview | null, at: number) {
  return preview?.references[at] ?? preview?.sets[at]?.reference;
}

/** The faults of a preview by the path of their fields; the first of a field is the one shown. */
export function faultsByField(faults: readonly HdrFault[] | undefined): Map<string, string> {
  const found = new Map<string, string>();
  for (const fault of faults ?? []) if (!found.has(fault.field)) found.set(fault.field, fault.message);
  return found;
}

/** What `render.hdr.preview` is asked for a draft at a frame: the displays of the panel, whatever the curve, and the scene where the statistics are of scenes. */
export function previewParams(draft: VividDraft, timeline: string, frame: number): Record<string, unknown> {
  return {
    timeline, frame,
    targets: [...draft.targets],
    scene: draft.statistics === 'scene',
    hdr: { vivid: valueOf(draft) },
  };
}
