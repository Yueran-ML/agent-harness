/**
 * The effects of nodes as the Effects palette of the Color page edits them (video spec §3.9, §14.3, §14.4, §17.6; Reference Manual
 * 20, pp. 3420–3421, 3531–3549): the four effects of its library in DaVinci Resolve's categories, the settings of a new one of each
 * as the engine makes it (`engine/crates/model/src/grade/ai.rs`, each `Default`), an effect read whole from what a node holds (what
 * it leaves out read as a new one has it), the bounds of their numbers, the edits that put an effect on a node, take it away or
 * change one of its settings, the models that the analysis of an effect cannot do without, the jobs and runs of that analysis, and
 * where a node is for its jobs. Pure, so that the palette, its panels and their tests work from the same rules.
 *
 * An effect's settings take no keys: each is put whole (`{ whole }`), so that a change is the same at every frame of the clip.
 */
import type { ColorAiLabel, ColorAiSentence } from '../../../../messages/colorAi';
import type { Corrector, Project } from '../../../engine';
import type { AiDevice, AiModels } from '../../../photoEngine';
import { clipLocations } from '../../../timeline/selection';
import type { FrameRange, ItemRuns, VideoJobAsk, VideoJobTarget } from '../../../videoAiEngine';
import type { DepthIsolate, DepthMap, FaceRefinement, NodeEffect, ObjectRemoval, Quality, Relight, SkinIsolation } from '../../../videoAiModel';
import { keyClockOf, shownKeyRange } from '../../keyFrames';
import type { EditedNode, Edits } from '../../useNodeEdit';

// --- The library.

/** The kind of an effect of a node. */
export type EffectKind = NodeEffect['kind'];
/** An effect of a kind, with its settings. */
export type EffectOf<K extends EffectKind> = Extract<NodeEffect, { kind: K }>;

/** Every kind of effect of a node. */
export const EFFECT_KINDS: readonly EffectKind[] = ['depth_map', 'face_refinement', 'relight', 'object_removal'];

/**
 * The categories of the library as DaVinci Resolve's Effects Library has these four (Chapters 162 and 163): Resolve FX Refine
 * (Depth Map, Face Refinement, Relight) and Resolve FX Revival (Object Removal), each in the order of its names.
 */
export const EFFECT_CATEGORIES: readonly { name: ColorAiLabel; kinds: readonly EffectKind[] }[] = [
  { name: 'Resolve FX Refine', kinds: ['depth_map', 'face_refinement', 'relight'] },
  { name: 'Resolve FX Revival', kinds: ['object_removal'] },
];

/** The name of each effect. */
export const EFFECT_NAMES: Readonly<Record<EffectKind, ColorAiLabel>> = {
  depth_map: 'Depth Map', face_refinement: 'Face Refinement', relight: 'Relight', object_removal: 'Object Removal',
};

/** What each effect does, as its item in the library says it. */
export const EFFECT_ABOUT: Readonly<Record<EffectKind, ColorAiSentence>> = {
  depth_map: 'An alpha of how far each pixel is from the camera: near is white and far is black.',
  face_refinement: 'A face found and tracked by a model, with its regions graded apart.',
  relight: 'A light put into the scene, lit on the surfaces that a model finds in the picture.',
  object_removal: 'What the key of the node covers, taken out and filled from the frames about it.',
};

/** The category that an effect is in. */
export function categoryOf(kind: EffectKind): ColorAiLabel {
  return EFFECT_CATEGORIES.find(category => category.kinds.includes(kind))?.name ?? 'Resolve FX Refine';
}

// --- The settings of a new effect, as the engine makes it.

/** Isolate Specific Depth as it is turned on: the band about the middle depth, a fifth of the depths wide, softened a little. */
export function newIsolate(): DepthIsolate {
  return { target: 0.5, tolerance: 0.2, softness: 0.1 };
}

/** A new Depth Map: Better, its map shown, from far at 0 to near at 1, no depth isolated, no finesse, the blanking handled automatically. */
export function newDepthMap(): DepthMap {
  return {
    quality: 'better', preview: true, invert: false, far: 0, near: 1, gamma: 1, isolate: null, post_filter: 0, contract: 0, blur: 0,
    blanking: 'automatic', crop: [0, 0, 0, 0],
  };
}

/** A new Relight: Better, its own surfaces, a directional light from above with its map shown, every amount as the engine starts it. */
export function newRelight(): Relight {
  return {
    quality: 'better', surface: 'internal', output_surface_map: false, light: 'directional', preview: true, diffuse_brightness: 1,
    diffuse_softness: 0.5, falloff: 0.5, brightness: 1, reach: 0.5, contrast: 1, glossiness: 0, specularity: 0.5, shadow_softness: 0,
    beam_angle: 45, edge_softness: 0.5, azimuth: 0, elevation: 45, position: [0.5, 0.5, 0.5], target: [0.5, 0.5], follows_tracker: false,
  };
}

/** A new Object Removal: the Background mode, the hole grown by 4 pixels, 10 frames each way searched, linear, the internal clean plate. */
export function newObjectRemoval(): ObjectRemoval {
  return {
    assume_no_motion: false, scene: 'background', grow: 4, search: 10, blend: 'linear', clean_plate: 'internal', plate_frame: null,
    show_mask: false, generation: 0,
  };
}

/** The Skin Isolation of a new Face Refinement: the internal skin model over the whole of each range, limited to the face. */
export function newSkinIsolation(): SkinIsolation {
  return {
    source: 'internal', shadow: [0, 1], tint: [0, 1], temperature: [0, 1], limit_to_face: true, region_size: 0.5, region_softness: 0.5,
    flat_only: false, exclude_mouth: false, denoise: 0, refine: 0, show_mask: false,
  };
}

/** A new Face Refinement: no face chosen yet, at full strength, every group at 0. */
export function newFaceRefinement(): FaceRefinement {
  return {
    face: null, interpolate: false, corrections: [], strength: 1, skin: newSkinIsolation(), texture: [0, 0, 0, 0, 0], color: [0, 0, 0, 0],
    side_lighting: [0, 0, 0], eye_shadow: [0, 0], eyes: [0, 0, 0, 0], lips: [0, 0, 0], teeth: [0, 0], blush: [0, 0], forehead: [0, 0],
    cheeks: [0, 0], chin: [0, 0], show_overlay: false, generation: 0,
  };
}

/** A new effect of a kind, every setting written, as the engine writes it once it is put on a node. */
export function newEffect(kind: EffectKind): NodeEffect {
  switch (kind) {
    case 'depth_map': return { kind, ...newDepthMap() };
    case 'relight': return { kind, ...newRelight() };
    case 'object_removal': return { kind, ...newObjectRemoval() };
    case 'face_refinement': return { kind, ...newFaceRefinement() };
  }
}

// --- An effect read from a node.

/** Whether something is an effect of a node: an object of one of the four kinds. */
function isEffect(value: unknown): value is NodeEffect {
  if (typeof value !== 'object' || value === null) return false;
  const kind = (value as { kind?: unknown }).kind;
  return typeof kind === 'string' && (EFFECT_KINDS as readonly string[]).includes(kind);
}

/** The effect of a corrector, or none (`null` where an edit has just taken it away and the engine has not told of it yet). */
export function effectOf(corrector: Corrector): NodeEffect | null {
  const effect: unknown = corrector.effect;
  return isEffect(effect) ? effect : null;
}

/** A Depth Map whole: what the node leaves out as a new one has it, and the depth isolated whole where there is one. */
export function fullDepthMap(given: Partial<DepthMap>): DepthMap {
  const made = { ...newDepthMap(), ...given };
  return { ...made, isolate: made.isolate == null ? null : { ...newIsolate(), ...made.isolate } };
}

/** A Relight whole: what the node leaves out as a new one has it. */
export function fullRelight(given: Partial<Relight>): Relight {
  return { ...newRelight(), ...given };
}

/** An Object Removal whole: what the node leaves out as a new one has it. */
export function fullObjectRemoval(given: Partial<ObjectRemoval>): ObjectRemoval {
  return { ...newObjectRemoval(), ...given };
}

/** A Face Refinement whole: what the node leaves out as a new one has it, its Skin Isolation too. */
export function fullFaceRefinement(given: Partial<FaceRefinement>): FaceRefinement {
  const made = { ...newFaceRefinement(), ...given };
  return { ...made, skin: { ...newSkinIsolation(), ...made.skin } };
}

// --- The bounds of the numbers.

/** A number of an effect: as a new effect has it (a double click on its name puts it back), its range, the decimals shown and what a pixel of dragging adds. */
export interface NumberSpec { neutral: number; low: number; high: number; digits: number; perPx: number }
const n = (neutral: number, low: number, high: number, digits: number, perPx: number): NumberSpec => ({ neutral, low, high, digits, perPx });
const SHARE = (neutral: number) => n(neutral, 0, 1, 3, 0.002);

/** How far apart Near Limit and Far Limit are kept: the engine takes Near Limit above Far Limit only. */
export const LEVEL_GAP = 0.001;

/** The numbers of a Depth Map, as the engine bounds them (video spec §3.9). */
export const DEPTH_NUMBERS = {
  far: SHARE(0), near: SHARE(1), gamma: n(1, 0.1, 10, 2, 0.01),
  post_filter: n(0, 0, 100, 1, 0.25), contract: n(0, -100, 100, 1, 0.5), blur: n(0, 0, 100, 1, 0.25),
} as const satisfies Record<string, NumberSpec>;

/** The numbers of Isolate Specific Depth, each 0 to 1. */
export const ISOLATE_NUMBERS = {
  target: SHARE(0.5), tolerance: SHARE(0.2), softness: SHARE(0.1),
} as const satisfies Record<keyof DepthIsolate, NumberSpec>;

/** A side of the crop of the Blanking Regions: a share of the picture, 0 to 0.5. */
export const CROP_NUMBER: NumberSpec = n(0, 0, 0.5, 3, 0.001);

/** The numbers of a Relight, as the engine bounds them (video spec §3.9). */
export const RELIGHT_NUMBERS = {
  diffuse_brightness: n(1, 0, 2, 3, 0.005), diffuse_softness: SHARE(0.5), falloff: SHARE(0.5),
  brightness: n(1, 0, 4, 3, 0.01), reach: SHARE(0.5), contrast: n(1, 0, 2, 3, 0.005),
  glossiness: SHARE(0), specularity: SHARE(0.5), shadow_softness: SHARE(0),
  beam_angle: n(45, 1, 170, 1, 0.5), edge_softness: SHARE(0.5),
  azimuth: n(0, -180, 180, 1, 1), elevation: n(45, -90, 90, 1, 0.5),
} as const satisfies Record<string, NumberSpec>;

/**
 * Light Source XYZ of a point or a spot light: across and down in shares of the picture, and how far before it in shares of its
 * width. The engine takes any finite number; the controls go a picture beyond each edge (ours: the manual gives no range).
 */
export const POSITION_NUMBERS: readonly NumberSpec[] = [n(0.5, -1, 2, 3, 0.002), n(0.5, -1, 2, 3, 0.002), n(0.5, -2, 2, 3, 0.002)];
/** Spot Target XY, in shares of the picture, as Light Source XY. */
export const TARGET_NUMBERS: readonly NumberSpec[] = [n(0.5, -1, 2, 3, 0.002), n(0.5, -1, 2, 3, 0.002)];

// --- Edits.

/** The edit that puts `value` whole at a path of the node's effect (`far`, `isolate.target`, `crop`). */
export function effectEdit(path: string, value: unknown): Edits {
  return [[`effect.${path}`, { whole: value }]];
}

/** The edit that takes the node's effect away (the trash can of the effect, p. 3420). */
export const REMOVAL: Edits = [['effect', { whole: null }]];

/**
 * What puts an effect of `kind` on a node that holds `current`, as the commits to send one after the other: nothing where it holds
 * one of that kind already; the new effect whole where it holds none; and where it holds another, that one taken away first, since a
 * change of a node's settings is merged into what is there and would mix the settings of the two kinds (p. 3420: the effect put on a
 * node that has one overwrites it).
 */
export function choiceOf(current: NodeEffect | null, kind: EffectKind): Edits[] {
  if (current?.kind === kind) return [];
  const put: Edits = [['effect', { whole: newEffect(kind) }]];
  return current === null ? [put] : [REMOVAL, put];
}

// --- The models that an analysis cannot do without (video spec §8.2, §14.3, §14.4).

/** The model of the depth of each quality: Depth Anything V2 Small for Faster, Video Depth Anything Small for Better. */
export const DEPTH_MODELS: Readonly<Record<Quality, string>> = { faster: 'da2_small', better: 'vda_small' };
/** The model of the surfaces of Relight's Use Internal with Better: MoGe-2. */
export const SURFACE_MODEL = 'moge2_vits_normal';
/** The states of a model that is there to run. */
const PRESENT: ReadonlySet<string> = new Set(['installed', 'imported']);

/** The models that `ai.models` says are there to run, by their ids. */
export function installedModels(listed: AiModels): Set<string> {
  return new Set(listed.models.filter(each => PRESENT.has(each.state)).map(each => each.id));
}

/** The model that makes the depth of a quality on a device: Better on the processor is made by the model of Faster (`vda_cpu`). */
export function depthModel(quality: Quality, device: AiDevice | null): string {
  return quality === 'better' && device !== 'cpu' ? DEPTH_MODELS.better : DEPTH_MODELS.faster;
}

/** Whether a Relight reads the depth: a point or a spot light dims by its distance (§14.4); the surface map alone lights nothing. */
export function relightReadsDepth(relight: Relight): boolean {
  return !relight.output_surface_map && relight.light !== 'directional';
}

/**
 * The models without which the analysis of an effect fails: a Depth Map's depth model; a Relight's depth model, unless its surfaces
 * are made by MoGe-2 (Use Internal, Better, the model there) and its light does not read the depth. Object Removal and Face
 * Refinement say theirs in their own panels.
 */
export function modelsNeeded(effect: NodeEffect, device: AiDevice | null, installed: ReadonlySet<string>): string[] {
  if (effect.kind === 'depth_map') return [depthModel(fullDepthMap(effect).quality, device)];
  if (effect.kind !== 'relight') return [];
  const relight = fullRelight(effect);
  const ownSurfaces = relight.surface === 'internal' && relight.quality === 'better' && installed.has(SURFACE_MODEL);
  return ownSurfaces && !relightReadsDepth(relight) ? [] : [depthModel(relight.quality, device)];
}

/** The models of `modelsNeeded` that are not there. */
export function missingModels(effect: NodeEffect, device: AiDevice | null, installed: ReadonlySet<string>): string[] {
  return modelsNeeded(effect, device, installed).filter(id => !installed.has(id));
}

// --- The analysis: the jobs that make what an effect reads, and the runs of frames that their series hold.

/** A kind of job that makes what an effect of this palette reads. */
export type AnalysisKind = 'depth' | 'normals';

/** The analyses of an effect, the first the one whose frames say whether the node draws its effect: a Depth Map's depth; a Relight's surfaces, and its depth too where its light reads it. */
export function analysesOf(effect: NodeEffect): AnalysisKind[] {
  if (effect.kind === 'depth_map') return ['depth'];
  if (effect.kind !== 'relight') return [];
  return relightReadsDepth(fullRelight(effect)) ? ['normals', 'depth'] : ['normals'];
}

/** The job of an analysis of a node, of the frames that the clip shows, as `video.job` and `video.series` are asked it. */
export function analysisJob(kind: AnalysisKind, target: VideoJobTarget): VideoJobAsk {
  return kind === 'depth' ? { kind: 'depth', target } : { kind: 'normals', target };
}

/** What decides the series of the analyses of an effect besides the node (its quality; of a Relight, its surface too): another series is held once one of them changes. */
export function seriesSettings(effect: NodeEffect): string {
  if (effect.kind === 'depth_map') return fullDepthMap(effect).quality;
  if (effect.kind !== 'relight') return '';
  const relight = fullRelight(effect);
  return `${relight.quality}/${relight.surface}`;
}

/** Runs of items merged: each frame once, in order, runs that touch or overlap made one; what is no run is left out. */
export function mergedRuns(...lists: readonly (ItemRuns | null | undefined)[]): ItemRuns {
  const all = lists.flatMap(list => list ?? [])
    .filter(run => Array.isArray(run) && Number.isFinite(run[0]) && Number.isFinite(run[1]) && run[0] <= run[1])
    .map((run): [number, number] => [run[0], run[1]])
    .sort((a, b) => a[0] - b[0]);
  const merged: [number, number][] = [];
  for (const [first, last] of all) {
    const end = merged.length === 0 ? null : merged[merged.length - 1];
    if (end !== null && first <= end[1] + 1) end[1] = Math.max(end[1], last);
    else merged.push([first, last]);
  }
  return merged;
}

/** How many frames of `span` the runs hold. */
export function heldIn(runs: ItemRuns, span: FrameRange): number {
  let held = 0;
  for (const [first, last] of runs) {
    const from = Math.max(first, span[0]);
    const to = Math.min(last, span[1]);
    if (to >= from) held += to - from + 1;
  }
  return held;
}

/** Whether the runs hold a frame. */
export function isHeld(runs: ItemRuns, frame: number): boolean {
  return runs.some(([first, last]) => frame >= first && frame <= last);
}

/** A part of a span that runs hold, as shares of the span from its first frame. */
export interface RunPart { left: number; width: number }

/**
 * The parts of `span` that the runs hold, to draw along a bar: each run within the span, as shares of it; where there are more
 * than `most`, the span is cut into `most` cells and the cells that hold a frame are drawn, neighbours as one part.
 */
export function runParts(runs: ItemRuns, span: FrameRange, most = 128): RunPart[] {
  const frames = span[1] - span[0] + 1;
  if (frames <= 0) return [];
  const within = runs.map(([first, last]): [number, number] => [Math.max(first, span[0]), Math.min(last, span[1])])
    .filter(([from, to]) => to >= from);
  if (within.length <= most) return within.map(([from, to]) => ({ left: (from - span[0]) / frames, width: (to - from + 1) / frames }));
  const cells = new Array<boolean>(most).fill(false);
  const cellOf = (frame: number) => Math.min(most - 1, Math.floor(((frame - span[0]) / frames) * most));
  for (const [from, to] of within) for (let cell = cellOf(from); cell <= cellOf(to); cell += 1) cells[cell] = true;
  const parts: RunPart[] = [];
  for (let cell = 0; cell < most; cell += 1) {
    if (!cells[cell]) continue;
    const last = parts.length === 0 ? null : parts[parts.length - 1];
    if (last !== null && Math.abs(last.left + last.width - cell / most) < 1e-9) last.width += 1 / most;
    else parts.push({ left: cell / most, width: 1 / most });
  }
  return parts;
}

// --- Where a node is, for its jobs.

/**
 * Where the current node is, as the jobs of its effect name it (video spec §7.2: a corrector of a clip's grade) and as the palette
 * shows what they made: the clip and its media, the source frames that the clip shows (least and greatest) and the one at the
 * playhead, and whether the clip has a composition of its own, on which the AI nodes of its grade do nothing (§11.4).
 */
export interface EffectPlace {
  target: VideoJobTarget;
  timeline: string;
  clip: string;
  node: string;
  /** Whether the project of the AI context has the clip: where it has not, nothing below is known of it. */
  found: boolean;
  /** The media that the clip is cut from; null for a title, a colour or a nested timeline. */
  media: string | null;
  /** The source frames of its media that the clip shows, least and greatest; null where it shows no picture of media. */
  span: FrameRange | null;
  /** The source frame of the clip's media at the playhead, as the keys of its grade count it. */
  frame: number;
  /** Whether the clip has a composition of its own (`fusion`). */
  composed: boolean;
}

/** Where the current node is, of a clip's grade; null for a node of another grade, or where the palette was not told. */
export function placeOf(edited: EditedNode | null, project: Project | null): EffectPlace | null {
  const grade = edited?.target ?? null;
  if (edited === null || grade === null || grade.level !== 'clip') return null;
  const { timeline: timelineId, clip: clipId } = grade;
  const node = edited.node.id;
  const timeline = project?.timelines.find(each => each.id === timelineId);
  const clip = timeline === undefined ? undefined : clipLocations(timeline).get(clipId)?.clip;
  const source = clip?.source;
  const media = source?.kind === 'media' ? source.media : null;
  const facts = media === null ? undefined : project?.media.find(each => each.id === media);
  const video = facts?.facts.video;
  let span: FrameRange | null = null;
  if (clip !== undefined && timeline !== undefined && facts !== undefined && video) {
    span = video.still ? [0, 0] : shownKeyRange(clip, keyClockOf(clip, timeline.rate, facts));
  }
  return {
    target: { grade, node }, timeline: timelineId, clip: clipId, node, found: clip !== undefined, media, span,
    frame: edited.frame, composed: clip?.fusion != null,
  };
}
