/**
 * What the pages of the pictures that models make work out before they draw or send anything (spec of the video AI round, §3.6,
 * §3.7, §3.9, §10.2–§10.5, §17.6): the motion estimation and the motion range in force for a clip and whether Speed Warp draws it,
 * Super Scale of media and of the output with their fixed levels, the settings of a Smooth Cut as the engine keeps them, the node
 * that a grade's source goes into first (where UltraNR is honoured), where UltraNR's patch lies on the timeline's picture, how an
 * AI model stands on this machine, and the bands of what models have made of a clip.
 *
 * Pure: the sections, the panel, the palette and the bands draw what these give and send what these make, each with the engine's own
 * rules mirrored, so that nothing that the engine would refuse as changing nothing is ever sent.
 */
import { keyClockOf } from '../../color/keyFrames';
import type { Clip, Grade, GradeNode, Media, OverlayPoint, Project, Rate, Target, Timeline, Transition, ViewOverlay } from '../../engine';
import { valueAt } from '../../keyframes/value';
import type { AiModels } from '../../photoEngine';
import { clipLocations } from '../../timeline/selection';
import {
  DEFAULT_SMOOTH_CUT, type AutoBins, type FrameInterpolation, type Motion, type MotionEstimation, type MotionRange, type OutputScale,
  type OutputSuperScale, type SmoothCut, type SpatialNr, type SuperScale,
} from '../../videoAiModel';
import type { ItemRuns, ShareRect, VideoJobAsk } from '../../videoAiEngine';
import type { PictureAiLabel } from '../../../messages/pictureAi';
import { paramOf } from '../clipKeys';

// --- The models (spec §8.2).

/** The model of Speed Warp and of a Smooth Cut by Speed Warp. */
export const SPEED_WARP_MODEL = 'rife_425';
/** The model of Super Scale. */
export const SUPER_SCALE_MODEL = 'realesr_general_x4v3';
/** The model of UltraNR. */
export const ULTRA_NR_MODEL = 'scunet_real_psnr';

/** How a model stands on this machine: its title, whether it is there to run, and whether it runs on the processor. */
export interface ModelStanding { id: string; title: string; installed: boolean; onProcessor: boolean }

/**
 * How the model `id` stands, by what `ai.models` answered: installed (or imported by hand) on the device in force, and on the
 * processor where its sessions run only there or the runtime in force is the processor's. Null where nothing is known of it.
 */
export function standingOf(models: AiModels | null, id: string): ModelStanding | null {
  if (models === null) return null;
  const entry = (models.models ?? []).find(each => each.id === id);
  if (entry === undefined) return null;
  const runtime = models.runtime;
  const device = runtime?.loaded?.device ?? runtime?.device ?? runtime?.wanted ?? null;
  return {
    id, title: entry.title, installed: entry.state === 'installed' || entry.state === 'imported',
    onProcessor: entry.devices === 'cpu' || device === 'cpu',
  };
}

// --- Motion estimation (spec §3.7, D32).

/** The modes of motion estimation, in the order of Resolve's menu. */
export const MOTION_ESTIMATIONS: readonly MotionEstimation[] = [
  'standard_faster', 'standard_better', 'enhanced_faster', 'enhanced_better', 'speed_warp_faster', 'speed_warp_better',
];
/** The ranges of motion, small to large. */
export const MOTION_RANGES: readonly MotionRange[] = ['small', 'medium', 'large'];
/** The words of each mode and range. */
export const ESTIMATION_WORDS: Readonly<Record<MotionEstimation, PictureAiLabel>> = {
  standard_faster: 'Standard Faster', standard_better: 'Standard Better', enhanced_faster: 'Enhanced Faster', enhanced_better: 'Enhanced Better',
  speed_warp_faster: 'Speed Warp Faster', speed_warp_better: 'Speed Warp Better',
};
export const RANGE_WORDS: Readonly<Record<MotionRange, PictureAiLabel>> = { small: 'Small', medium: 'Medium', large: 'Large' };

/** Whether a mode is Speed Warp's, Faster or Better. */
export function isSpeedWarp(estimation: MotionEstimation): boolean {
  return estimation === 'speed_warp_faster' || estimation === 'speed_warp_better';
}

/** The project's Frame Interpolation, its defaults filled in: Standard Faster and Medium. */
export function frameInterpolationOf(project: Project | null): Required<FrameInterpolation> {
  const set = project?.ai?.frame_interpolation;
  return { motion: set?.motion ?? 'standard_faster', range: set?.range ?? 'medium' };
}

/** The Frame Interpolation as the engine writes it: each only where it is not its default. */
export function writtenFrameInterpolation(interpolation: Required<FrameInterpolation>): FrameInterpolation {
  return {
    ...(interpolation.motion === 'standard_faster' ? {} : { motion: interpolation.motion }),
    ...(interpolation.range === 'medium' ? {} : { range: interpolation.range }),
  };
}

/** The motion estimation and range in force for a clip: each its own, else the project's (`motion::in_force`). */
export function motionInForce(project: Project | null, clip: Clip): { estimation: MotionEstimation; range: MotionRange } {
  const own = clip.ai?.motion;
  const of = frameInterpolationOf(project);
  return { estimation: own?.estimation ?? of.motion, range: own?.range ?? of.range };
}

/** Whether a clip is drawn by Speed Warp between pictures: Optical Flow its Retime Process, Speed Warp its estimation in force (D32). */
export function drawnBySpeedWarp(project: Project | null, clip: Clip): boolean {
  return clip.retime_process === 'optical_flow' && isSpeedWarp(motionInForce(project, clip).estimation);
}

/** A change of what a clip sets of its motion: a mode or a range of its own, `null` to follow the project, left out to keep it. */
export interface MotionChange { estimation?: MotionEstimation | null; range?: MotionRange | null }

/** What a clip sets of its motion once changed: none where it then sets neither, as the engine writes none. */
export function motionWith(motion: Motion | undefined, change: MotionChange): Motion | null {
  const estimation = change.estimation === undefined ? motion?.estimation : change.estimation ?? undefined;
  const range = change.range === undefined ? motion?.range : change.range ?? undefined;
  if (estimation === undefined && range === undefined) return null;
  return { ...(estimation === undefined ? {} : { estimation }), ...(range === undefined ? {} : { range }) };
}

/** Whether two motions of a clip set the same: one that sets nothing is none. */
export function sameMotion(a: Motion | null | undefined, b: Motion | null | undefined): boolean {
  return (a?.estimation ?? null) === (b?.estimation ?? null) && (a?.range ?? null) === (b?.range ?? null);
}

// --- Super Scale (spec §3.6).

/** The fixed levels of Sharpness and Noise Reduction without Enhanced: Low, Medium and High. */
export const LEVELS: readonly { value: number; label: PictureAiLabel }[] = [
  { value: 0, label: 'Low' }, { value: 0.5, label: 'Medium' }, { value: 1, label: 'High' },
];
/** The factors of Super Scale. */
export const FACTORS: readonly number[] = [2, 3, 4];
/** The words of each factor. */
export const FACTOR_WORDS: Readonly<Record<number, PictureAiLabel>> = { 2: '2x', 3: '3x', 4: '4x' };
/** The Sharpness and Noise Reduction of a new Super Scale: Medium. */
export const NEW_LEVEL = 0.5;

/** The fixed level nearest a share, Medium of a tie: what a setting becomes once Enhanced is off. */
export function nearestLevel(value: number): number {
  if (!Number.isFinite(value)) return NEW_LEVEL;
  const kept = Math.min(1, Math.max(0, value));
  return kept < 0.25 ? 0 : kept > 0.75 ? 1 : 0.5;
}

/** A share of 0 to 1 kept to two decimals, as the fields show it. */
export function shareKept(value: number): number {
  return Math.round(Math.min(1, Math.max(0, Number.isFinite(value) ? value : NEW_LEVEL)) * 100) / 100;
}

/** Whether media is of camera raw: its own settings of raw, or a source of camera raw read it. */
export function isCameraRaw(media: Media): boolean {
  return media.raw !== undefined || media.read_by !== undefined;
}

/** Whether media has a moving picture: neither a still nor sound alone. */
export function moving(media: Media): boolean {
  const video = media.facts.video;
  return video !== null && video !== undefined && video.still !== true;
}

/** Whether Super Scale may be set on media (`super_scale::scalable`): a moving picture, of no camera raw. */
export function scalable(media: Media): boolean {
  return moving(media) && !isCameraRaw(media);
}

/** A change of a Super Scale: a factor (`null` for None), Enhanced, Sharpness or Noise Reduction. */
export interface ScaleChange { factor?: number | null; enhanced?: boolean; sharpness?: number; noise?: number }

/**
 * A Super Scale once changed: none for None; a new one of Medium Sharpness and Noise Reduction; without Enhanced each level taken to
 * the nearest of Low, Medium and High (the engine refuses any other), with it each a share of two decimals. Enhanced is written only
 * where it is on.
 */
export function superScaleWith(current: SuperScale | null | undefined, change: ScaleChange): SuperScale | null {
  if (change.factor === null) return null;
  const factor = change.factor ?? current?.factor;
  if (factor === undefined) return null;
  const enhanced = change.enhanced ?? current?.enhanced === true;
  const level = (value: number) => (enhanced ? shareKept(value) : nearestLevel(value));
  return {
    factor, ...(enhanced ? { enhanced: true } : {}),
    sharpness: level(change.sharpness ?? current?.sharpness ?? NEW_LEVEL), noise: level(change.noise ?? current?.noise ?? NEW_LEVEL),
  };
}

/** Whether two Super Scales are the same: none is none. */
export function sameSuperScale(a: SuperScale | OutputSuperScale | null | undefined, b: SuperScale | OutputSuperScale | null | undefined): boolean {
  if (a === null || a === undefined || b === null || b === undefined) return (a ?? null) === (b ?? null);
  const scaleOf = (each: SuperScale | OutputSuperScale) => ('factor' in each ? `x${each.factor}` : each.mode);
  return scaleOf(a) === scaleOf(b) && (a.enhanced === true) === (b.enhanced === true) && a.sharpness === b.sharpness && a.noise === b.noise;
}

/** The modes of Output Scaling's Super Scale, in the order of Resolve's menu. */
export const OUTPUT_SCALES: readonly OutputScale[] = ['x2', 'x3', 'x4', 'auto'];
export const OUTPUT_WORDS: Readonly<Record<OutputScale, PictureAiLabel>> = { x2: '2x', x3: '3x', x4: '4x', auto: 'Auto' };

/** A change of Output Scaling's Super Scale: a mode (`null` for None), Enhanced, Sharpness or Noise Reduction. */
export interface OutputChange { mode?: OutputScale | null; enhanced?: boolean; sharpness?: number; noise?: number }

/** Output Scaling's Super Scale once changed, by the rules of a media's own (`superScaleWith`). */
export function outputScaleWith(current: OutputSuperScale | null | undefined, change: OutputChange): OutputSuperScale | null {
  if (change.mode === null) return null;
  const mode = change.mode ?? current?.mode;
  if (mode === undefined) return null;
  const enhanced = change.enhanced ?? current?.enhanced === true;
  const level = (value: number) => (enhanced ? shareKept(value) : nearestLevel(value));
  return {
    mode, ...(enhanced ? { enhanced: true } : {}),
    sharpness: level(change.sharpness ?? current?.sharpness ?? NEW_LEVEL), noise: level(change.noise ?? current?.noise ?? NEW_LEVEL),
  };
}

// --- The Master Settings of the project (spec §3.1).

/** What the Master Settings show of the project: Frame Interpolation, Output Scaling's Super Scale, Speaker Detection, Automatic Smart Bins. */
export interface MasterSetup {
  interpolation: Required<FrameInterpolation>;
  output: OutputSuperScale | null;
  speakers: boolean;
  bins: { people: boolean; sound: boolean };
}

/** What the project sets of the Master Settings, its defaults filled in. */
export function masterOf(project: Project | null): MasterSetup {
  const ai = project?.ai;
  return {
    interpolation: frameInterpolationOf(project), output: ai?.output_super_scale ?? null, speakers: ai?.speaker_detection === true,
    bins: { people: ai?.auto_bins?.people === true, sound: ai?.auto_bins?.sound === true },
  };
}

/** The Automatic Smart Bins as the engine writes them: each only where it is on. */
export function writtenAutoBins(bins: { people: boolean; sound: boolean }): AutoBins {
  return { ...(bins.people ? { people: true } : {}), ...(bins.sound ? { sound: true } : {}) };
}

// --- Smooth Cut (spec §3.7, §10.3).

/** The settings of a Smooth Cut: its own, else those of one that sets none. */
export function smoothOf(transition: Pick<Transition, 'smooth'>): SmoothCut {
  return transition.smooth ?? DEFAULT_SMOOTH_CUT;
}

/**
 * What a Smooth Cut keeps once changed: none where it is then as one that sets none (Better, by Speed Warp), so that a project
 * keeps no settings that change nothing and the transition can be made another kind as it is.
 */
export function smoothWith(current: SmoothCut, change: Partial<SmoothCut>): SmoothCut | null {
  const next: SmoothCut = { mode: change.mode ?? current.mode, speed_warp: change.speed_warp ?? current.speed_warp };
  return next.mode === DEFAULT_SMOOTH_CUT.mode && next.speed_warp === DEFAULT_SMOOTH_CUT.speed_warp ? null : next;
}

/** Whether two settings of a Smooth Cut as kept are the same: none is none. */
export function sameSmooth(a: SmoothCut | null | undefined, b: SmoothCut | null | undefined): boolean {
  if (a === null || a === undefined || b === null || b === undefined) return (a ?? null) === (b ?? null);
  return a.mode === b.mode && a.speed_warp === b.speed_warp;
}

// --- UltraNR (spec §3.9, §10.5).

/** The node that a grade's source goes into first (`grade::ai::source_node`): the first corrector whose RGB input 0 is linked from the source. */
export function sourceNodeId(grade: Grade): string | null {
  const into = (node: GradeNode) => grade.links.some(link => link.from === 'source' && link.to === node.id && link.kind === 'rgb' && link.input === 0);
  return grade.nodes.find(node => node.kind === 'corrector' && into(node))?.id ?? null;
}

/** UltraNR in force for a clip (`grade::ai::source_nr`): the Spatial NR of the source node of its grade, where that node is on. */
export function sourceNr(clip: Clip): SpatialNr | null {
  const id = sourceNodeId(clip.grade);
  const node = clip.grade.nodes.find(each => each.id === id);
  return node !== undefined && node.kind === 'corrector' && node.enabled ? node.params.motion?.spatial ?? null : null;
}

/** The Spatial NR of a new UltraNR: Medium radius, no noise reduction until it is set or analysed, the thresholds linked, no blend. */
export const NEW_SPATIAL: Readonly<SpatialNr> = { mode: 'ultra', radius: 'medium', luma: 0, chroma: 0, linked: true, blend: 0 };

/**
 * Where a grade may hold Motion Effects: the grade of a clip; not that of a timeline or of a group (`clip_only`), nor that of a photo
 * or of its adjustment layers (`photo`).
 */
export function motionPlace(target: Target): 'clip' | 'clip_only' | 'photo' {
  if (target.level === 'clip') return 'clip';
  return target.level === 'photo' || target.level === 'layer' ? 'photo' : 'clip_only';
}

/** The clip of a timeline by its id, with its track, where the timeline holds it. */
export function clipOf(timeline: Timeline, id: string): Clip | null {
  return clipLocations(timeline).get(id)?.clip ?? null;
}

/** The timeline of the project that holds a clip, by the clip's id. */
export function timelineOfClip(project: Project, clip: string): Timeline | null {
  return project.timelines.find(each => clipLocations(each).has(clip)) ?? null;
}

/** The media that a clip is cut from, where the project holds it. */
export function mediaOfClip(project: Project | null, clip: Clip): Media | null {
  const source = clip.source;
  if (project === null || source.kind !== 'media') return null;
  return project.media.find(each => each.id === source.media) ?? null;
}

/** The size of the upright picture of media (turned by its rotation), or none where it has no picture. */
export function uprightSize(media: Media): [number, number] | null {
  const video = media.facts.video;
  if (video === null || video === undefined || video.width <= 0 || video.height <= 0) return null;
  const quarter = Math.round(video.rotation / 90);
  return ((quarter % 2) + 2) % 2 === 1 ? [video.height, video.width] : [video.width, video.height];
}

/** The settings of a clip's transform that place its picture, at a frame of its keys. */
export interface Placing { x: number; y: number; scale: number; rotation: number }

/** Where a clip's picture is placed at a frame of the timeline: its transform at the frame of its keys that the frame shows. */
export function placingAt(clip: Clip, rate: Rate, media: Media, frame: number): Placing {
  const at = keyClockOf(clip, rate, media)(Math.min(clip.start + Math.max(clip.length, 1) - 1, Math.max(clip.start, Math.floor(frame))));
  return {
    x: valueAt(paramOf(clip, 'transform.x'), at), y: valueAt(paramOf(clip, 'transform.y'), at),
    scale: valueAt(paramOf(clip, 'transform.scale'), at), rotation: valueAt(paramOf(clip, 'transform.rotation'), at),
  };
}

/**
 * The corners of UltraNR's patch (shares of the upright picture) on the timeline's picture, in its pixels, the first again at the end:
 * the picture fitted into the canvas and placed by the clip's transform, as the compositor places a layer (`geometry::fit` and
 * `geometry::placement`: the middle of the frame to the middle of the canvas moved by `x` and `y` of its sides, made `scale` times
 * larger and turned `rotation` degrees clockwise about its middle).
 */
export function patchOutline(patch: ShareRect, canvas: [number, number], upright: [number, number], placing: Placing): OverlayPoint[] {
  const [canvasWidth, canvasHeight] = canvas;
  const [shownWidth, shownHeight] = upright;
  const wide = canvasWidth * shownHeight <= canvasHeight * shownWidth;
  const frame: [number, number] = wide ? [canvasWidth, (shownHeight * canvasWidth) / shownWidth] : [(shownWidth * canvasHeight) / shownHeight, canvasHeight];
  const turn = (placing.rotation * Math.PI) / 180;
  const [sin, cos] = [Math.sin(turn), Math.cos(turn)];
  const [a, b, c, d] = [placing.scale * cos, -placing.scale * sin, placing.scale * sin, placing.scale * cos];
  const middle: [number, number] = [canvasWidth / 2 + placing.x * canvasWidth, canvasHeight / 2 + placing.y * canvasHeight];
  const [halfWidth, halfHeight] = [frame[0] / 2, frame[1] / 2];
  const tx = middle[0] - (a * halfWidth + b * halfHeight);
  const ty = middle[1] - (c * halfWidth + d * halfHeight);
  const place = (u: number, v: number): OverlayPoint => {
    const [px, py] = [u * frame[0], v * frame[1]];
    return [a * px + b * py + tx, c * px + d * py + ty];
  };
  const [x, y, width, height] = patch;
  return [place(x, y), place(x + width, y), place(x + width, y + height), place(x, y + height), place(x, y)];
}

/** What the view of the timeline monitor draws of the patch: its outline over the timeline's picture, and no dot. */
export function patchOverlay(outline: OverlayPoint[], canvas: [number, number]): ViewOverlay {
  return { canvas, lines: [outline], dots: [] };
}

/** A patch as the engine wrote it: four finite numbers, else none. */
export function patchOf(value: unknown): ShareRect | null {
  if (!Array.isArray(value) || value.length !== 4 || !value.every(each => typeof each === 'number' && Number.isFinite(each))) return null;
  return [value[0], value[1], value[2], value[3]];
}

/** A threshold or a blend of UltraNR kept within 0 to 100, to three decimals as the palettes keep a number. */
export function percentKept(value: number): number {
  return Math.round(Math.min(100, Math.max(0, Number.isFinite(value) ? value : 0)) * 1000) / 1000;
}

// --- The bands of what models made of a clip (spec §6.2 `video.series`, §6.3).

/** The kinds that the bands of a clip show. */
export type BandKind = 'speed_warp' | 'ultra_nr' | 'depth' | 'magic_mask';
/** What a band is asked of: its kind, the job whose series it shows (`video.series {job}`), and the node of a node's kind. */
export interface BandAsk { id: string; kind: BandKind; job: VideoJobAsk }
/** How many places along a clip its bands are told at, at most: a band is drawn of spans at that grain. */
export const BAND_SAMPLES = 128;
/** How many steps a weight between two pictures is counted in, in an item of Speed Warp's series (`a × 1024 + t`). */
export const WARP_STEPS = 1024;

/**
 * The bands that a clip of a timeline has, in the order they are drawn from its foot: Speed Warp where it draws the clip, UltraNR where
 * it is in force, and the Depth Map and the Magic Mask of each node of its grade that holds one.
 */
export function bandAsks(project: Project | null, timeline: string, clip: Clip): BandAsk[] {
  const asks: BandAsk[] = [];
  if (clip.source.kind !== 'media') return asks;
  if (drawnBySpeedWarp(project, clip)) asks.push({ id: 'speed_warp', kind: 'speed_warp', job: { kind: 'speed_warp', timeline, clip: clip.id } });
  if (sourceNr(clip) !== null) asks.push({ id: 'ultra_nr', kind: 'ultra_nr', job: { kind: 'ultra_nr', timeline, clip: clip.id } });
  const grade = { level: 'clip' as const, timeline, clip: clip.id };
  for (const node of clip.grade.nodes) {
    if (node.kind !== 'corrector') continue;
    if (node.params.effect?.kind === 'depth_map') {
      asks.push({ id: `depth:${node.id}`, kind: 'depth', job: { kind: 'depth', target: { grade, node: node.id } } });
    }
    const mask = node.params.magic_mask;
    if (mask !== undefined) {
      const frame = mask.objects[0]?.clicks[0]?.frame ?? 0;
      asks.push({ id: `mask:${node.id}`, kind: 'magic_mask', job: { kind: 'magic_mask', target: { grade, node: node.id }, direction: 'both', frame } });
    }
  }
  return asks;
}

/** The runs that `video.series` answered of a media, where its answer is one: each `[first, last]` of numbers, in their order. */
export function runsOf(answer: unknown, media: string): ItemRuns {
  if (answer === null || typeof answer !== 'object') return [];
  const series = (answer as { series?: unknown }).series;
  if (!Array.isArray(series)) return [];
  const found = series.find(each => each !== null && typeof each === 'object' && (each as { media?: unknown }).media === media) as { done?: unknown } | undefined;
  if (found === undefined || !Array.isArray(found.done)) return [];
  const runs: ItemRuns = [];
  for (const run of found.done) {
    if (Array.isArray(run) && run.length === 2 && typeof run[0] === 'number' && typeof run[1] === 'number' && run[0] <= run[1]) runs.push([run[0], run[1]]);
  }
  return runs.sort((left, right) => left[0] - right[0]);
}

/** Whether runs in their order hold an item of `first` to `last`, both among them. */
export function holdsWithin(runs: ItemRuns, first: number, last: number): boolean {
  let low = 0;
  let high = runs.length;
  // The first run that ends at `first` or after it: it holds one where it begins at `last` or before.
  while (low < high) {
    const middle = (low + high) >> 1;
    if (runs[middle][1] < first) low = middle + 1;
    else high = middle;
  }
  return low < runs.length && runs[low][0] <= last;
}

/**
 * Whether what a band shows at a source frame is made: the item of the frame (UltraNR, Depth Map, Magic Mask), or an in-between of the
 * picture and the next (Speed Warp, whose items are `a × 1024 + t`).
 */
export function madeAt(kind: BandKind, runs: ItemRuns, frame: number): boolean {
  if (kind === 'speed_warp') return holdsWithin(runs, frame * WARP_STEPS + 1, frame * WARP_STEPS + WARP_STEPS - 1);
  return holdsWithin(runs, frame, frame);
}

/** A span of a band, from and to as shares of the clip's length. */
export interface BandSpan { from: number; to: number }

/**
 * The spans of a clip over which a band's runs hold what it shows, as shares of the clip: the clip told at up to `samples` places
 * evenly along it, each at the source frame that the clip shows there (through its speed, its direction and its speed points), and
 * the places that are made joined.
 */
export function bandSpans(clip: Clip, rate: Rate, media: Media, runs: ItemRuns, kind: BandKind, samples = BAND_SAMPLES): BandSpan[] {
  const count = Math.max(1, Math.min(samples, clip.length));
  if (runs.length === 0 || clip.length <= 0) return [];
  const clock = keyClockOf(clip, rate, media);
  const spans: BandSpan[] = [];
  for (let place = 0; place < count; place += 1) {
    const frame = clip.start + Math.min(clip.length - 1, Math.floor(((place + 0.5) * clip.length) / count));
    if (!madeAt(kind, runs, clock(frame))) continue;
    const from = place / count;
    const to = (place + 1) / count;
    const last = spans[spans.length - 1];
    if (last !== undefined && last.to === from) last.to = to;
    else spans.push({ from, to });
  }
  return spans;
}
