import { useEffect, useId, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from 'react';
import { Crosshair, Eraser, RefreshCw, Scan } from 'lucide-react';
import { useWords } from '../../../app/locale';
import { onMac } from '../../../app/system';
import type { EngineBridge } from '../../../bridge';
import type { Messages } from '../../../messages/en';
import { useAiContext } from '../../ai/context';
import { useAudioGesture } from '../../timeline/useAudioGesture';
import { sourceDirection } from '../../color/ai/sourceDirection';
import { ModelsLine } from '../../color/ai/effects/effectPage';
import { DEPTH_MODELS, SURFACE_MODEL } from '../../color/ai/effects/settings';
import { QUALITY_MODELS } from '../../color/ai/magicMask/jobs';
import { reasonHint, refusalSentence } from '../../ai/reasons';
import { sourceFrameAt } from '../../color/clips';
import { TrackButtons, type TrackButton } from '../../color/TrackButtons';
import { callEngine, type Clip, type FusionNode, type Media, type Timeline, type TrackDirection } from '../../engine';
import { ChoiceField, NumberField, SegmentField } from '../../inspector/fields';
import type { Build } from '../../inspector/useCommit';
import { clipLocations } from '../../timeline/selection';
import type { TrackDirection as JobDirection, VideoJobAsk, VideoJobTarget } from '../../videoAiEngine';
import type {
  Blanking, CleanPlate, LightKind, MaskClick, MaskObject, MaskQuality, MatteFilter, Quality, SceneMode, SurfaceSource,
} from '../../videoAiModel';
import { shownComposition, withFirst, type FusionAt } from '../edits';

/** The kinds of nodes of a composition whose planes models make (spec of the video AI round, §3.11 and §14.5). */
export type AiNodeKind = 'magic_mask' | 'depth_map' | 'relight' | 'object_removal';
/** A node of one of those kinds. */
export type AiFusionNode = Extract<FusionNode, { kind: AiNodeKind }>;
/** A node of one of those kinds, by its kind. */
type NodeOf<K extends AiNodeKind> = Extract<FusionNode, { kind: K }>;

/** What the Inspector of the Fusion page gives the settings of a node, as it gives them to the settings of the other kinds. */
export interface AiNodeInspectorProps {
  playing?: boolean;
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  revision: number;
  timeline: Timeline;
  /** The clip whose composition the node is of. */
  clip: Clip;
  media: readonly Media[];
  /** The node chosen, of one of the four kinds. */
  node: AiFusionNode;
  /** The playhead, in frames of the timeline. */
  frame: number;
  onSeek: (frame: number, scrubbing: boolean) => void;
  /** Whether its settings are shown and none is changed: the clip lies on a locked track, or a track of the clip goes on. */
  locked: boolean;
  /** One transaction of the Inspector, worked out from the timeline as the engine has it when it is sent; what is refused is said there. */
  commit: (made: Build) => Promise<boolean>;
}

/** The kinds of nodes whose planes models make, as the engine names them. */
export const AI_KINDS: readonly AiNodeKind[] = ['magic_mask', 'depth_map', 'relight', 'object_removal'];
/** Whether a node is of one of those kinds. */
export const isAiNode = (node: FusionNode): node is AiFusionNode => (AI_KINDS as readonly string[]).includes(node.kind);

/** The share of the height of the picture between two clicks that a stroke of Fusion's Magic Mask is kept as (spec §14.5). */
export const CLICK_SPACING = 0.02;
/** The most clicks of an object of a Magic Mask (`MOST_CLICKS` of the engine's `grade/ai.rs`). */
export const MOST_CLICKS = 64;
/** The one object of a Magic Mask of Fusion, which its strokes pick (Object mode, p. 2459): its matte is the mask's. */
export const STROKE_OBJECT = 'o1';
/** How high the picture that strokes are drawn on is asked of the engine, in pixels (`media.thumbnail` takes 1 to 270). */
export const PAD_HEIGHT = 180;
/** How often the page looks whether a track of a Magic Mask that it asked still goes on, in milliseconds. */
export const JOB_POLL_MS = 1000;

/** A place in shares of the upright picture, x right and y down, 0 to 1 over its width and its height. */
export type SharePoint = readonly [x: number, y: number];

/** A number within 0 and 1, to the ten thousandth, as a click keeps it. */
const share = (value: number): number => Number(Math.min(1, Math.max(0, Number.isFinite(value) ? value : 0)).toFixed(4));

/**
 * The clicks that a stroke drawn over the picture is kept as (spec §14.5): one every `CLICK_SPACING` of the height of the picture along
 * it, the first at its start, each at the source frame `frame`, adding to the mask or taking from it. `points` are shares of the upright
 * picture, and `aspect` its width over its height, by which a share across is made one of the height. Where the stroke would give more
 * clicks than `room`, the clicks that the mask has room for, it gives that many, spread evenly from its start to its end; none where it
 * has no room, and one where it has no length.
 */
export function strokeClicks(points: readonly SharePoint[], aspect: number, add: boolean, frame: number, room = MOST_CLICKS): MaskClick[] {
  if (points.length === 0 || room <= 0) return [];
  const across = Number.isFinite(aspect) && aspect > 0 ? aspect : 1;
  // How far along the stroke each of its points lies, in heights of the picture.
  const along = [0];
  for (let at = 1; at < points.length; at++) {
    const [x0, y0] = points[at - 1];
    const [x1, y1] = points[at];
    along.push(along[at - 1] + Math.hypot((x1 - x0) * across, y1 - y0));
  }
  const total = along[along.length - 1];
  const count = Math.floor(total / CLICK_SPACING + 1e-9) + 1;
  const reaches = count <= room ? Array.from({ length: count }, (_, at) => at * CLICK_SPACING)
    : room === 1 ? [0] : Array.from({ length: room }, (_, at) => (total * at) / (room - 1));
  let segment = 1;
  return reaches.map((reach) => {
    while (segment < points.length - 1 && along[segment] < reach) segment += 1;
    const [x0, y0] = points[Math.max(0, segment - 1)];
    const [x1, y1] = points[Math.min(points.length - 1, segment)];
    const from = along[Math.max(0, segment - 1)];
    const span = along[Math.min(points.length - 1, segment)] - from;
    const t = span > 0 ? Math.min(1, Math.max(0, (reach - from) / span)) : 0;
    return { frame, x: share(x0 + (x1 - x0) * t), y: share(y0 + (y1 - y0) * t), add };
  });
}

/** The objects of a mask with `clicks` given to the one object that strokes pick, which is made where the mask has none yet. */
export function strokedObjects(objects: readonly MaskObject[], clicks: readonly MaskClick[]): MaskObject[] {
  if (!objects.some(each => each.id === STROKE_OBJECT)) return [...objects, { id: STROKE_OBJECT, clicks: [...clicks] }];
  return objects.map(each => (each.id === STROKE_OBJECT ? { ...each, clicks: [...each.clicks, ...clicks] } : each));
}

/** How many clicks the object that strokes pick has room for still. */
export function clickRoom(objects: readonly MaskObject[]): number {
  return Math.max(0, MOST_CLICKS - (objects.find(each => each.id === STROKE_OBJECT)?.clicks.length ?? 0));
}

/** The clicks of the objects of a mask at the source frame `frame`. */
export function clicksAt(objects: readonly MaskObject[], frame: number | null): MaskClick[] {
  return frame === null ? [] : objects.flatMap(each => each.clicks.filter(click => click.frame === frame));
}

/** The objects of a mask without their clicks at the source frame `frame`: an object left with none is taken away, as the engine keeps none. */
export function withoutClicksAt(objects: readonly MaskObject[], frame: number): MaskObject[] {
  return objects
    .map(each => ({ ...each, clicks: each.clicks.filter(click => click.frame !== frame) }))
    .filter(each => each.clicks.length > 0);
}

/** The source frame of the first click of a mask, which is its Reference Time where it has none of its own; null where it has none. */
export const firstClickFrame = (objects: readonly MaskObject[]): number | null => objects.find(each => each.clicks.length > 0)?.clicks[0]?.frame ?? null;

/** The media that a clip is cut from, where it is cut from media. */
export function mediaOf(clip: Clip, media: readonly Media[]): Media | undefined {
  const source = clip.source;
  return source.kind === 'media' ? media.find(each => each.id === source.media) : undefined;
}

/** The source frame that a clip shows at the frame `frame` of its timeline, within the clip; null of a clip that is cut from no media. */
export function sourceFrameOf(clip: Clip, timeline: Pick<Timeline, 'rate'>, media: Media | undefined, frame: number): number | null {
  return sourceFrameAt(clip, frame - clip.start, timeline.rate, media);
}

/** The first frame of the timeline at which a clip shows the source frame `source`, or the nearest to it that it shows; the clip's first of none. */
export function timelineFrameOf(clip: Clip, timeline: Pick<Timeline, 'rate'>, media: Media | undefined, source: number): number {
  let best = clip.start;
  let off = Infinity;
  for (let offset = 0; offset < Math.max(1, clip.length); offset++) {
    const shown = sourceFrameAt(clip, offset, timeline.rate, media);
    if (shown === null) return clip.start;
    if (Math.abs(shown - source) < off) {
      off = Math.abs(shown - source);
      best = clip.start + offset;
      if (off === 0) break;
    }
  }
  return best;
}

/** The width over the height of the upright picture of media: of 16 to 9 where it says none. */
export function uprightAspect(media: Media | undefined): number {
  const video = media?.facts.video;
  if (!video || video.width <= 0 || video.height <= 0) return 16 / 9;
  const turned = Math.abs(video.rotation ?? 0) % 180 === 90;
  return turned ? video.height / video.width : video.width / video.height;
}

/** A patch of the settings of a node of models, worked out from the node as the engine has it: null sends nothing. */
export type NodePatch = (found: AiFusionNode) => Record<string, unknown> | null;

/**
 * One transaction that patches the settings of the node `id` of the composition of the clip at `at` (`set_fusion_node`), worked out from
 * the clip and the node as they are when it is sent; nothing where the clip lies on a locked track, or the node is gone or of another
 * kind, and with the first composition before it where the clip has none yet (`withFirst`).
 */
export function nodePatch(at: FusionAt, id: string, made: NodePatch): Build {
  return (current) => {
    const located = clipLocations(current).get(at.clip);
    if (!located || located.track.locked) return [];
    const found = shownComposition(located.clip).nodes.find(each => each.id === id);
    if (!found || !isAiNode(found)) return [];
    const params = made(found);
    if (params === null) return [];
    const where = { timeline: current.id, clip: at.clip };
    return withFirst(where, located.clip.fusion !== undefined, [{ op: 'set_fusion_node', ...where, id, params }]);
  };
}

/** The words of the inspectors, labels and sentences. */
type Labels = Messages['label']['studio']['fusionAi'];
type Hints = Messages['hint']['studio']['fusionAi'];

/** What every inspector of the four kinds is given. */
interface Common {
  playing: boolean;
  gesture: ReturnType<typeof useAudioGesture>;
  start: () => boolean;
  preview: (write: () => void) => void;
  labels: Labels;
  said: Hints;
  /** Whether nothing of the node is changed. */
  locked: boolean;
  /** Send a patch of the node's settings: true once the engine took it. */
  send: (made: NodePatch) => Promise<boolean>;
}

/** How a number is written and dragged: its range, its decimals, how much a pixel of dragging changes it, and the range of its slider. */
interface Shape { min: number; max: number; digits: number; scrub: number; slider?: { min: number; max: number; step: number }; unit?: string }

/** A share from 0 to 1. */
const SHARE: Shape = { min: 0, max: 1, digits: 3, scrub: 0.005, slider: { min: 0, max: 1, step: 0.001 } };
/** A length of 0 to 100 pixels of a picture 1080 high. */
const LENGTH: Shape = { min: 0, max: 100, digits: 1, scrub: 0.1, slider: { min: 0, max: 100, step: 0.1 } };
/** A length either way, up to 100 pixels of a picture 1080 high. */
const EITHER: Shape = { min: -100, max: 100, digits: 1, scrub: 0.1, slider: { min: -100, max: 100, step: 0.1 } };
/** A Gamma, from a tenth to ten, its slider to 4. */
const GAMMA: Shape = { min: 0.1, max: 10, digits: 2, scrub: 0.01, slider: { min: 0.1, max: 4, step: 0.01 } };
/** An angle in degrees. */
const degrees = (min: number, max: number): Shape => ({ min, max, digits: 1, scrub: 0.5, unit: '°', slider: { min, max, step: 0.1 } });

/** A number of the node with its label, which commits `made` of the value typed or dragged. */
function numberField(common: Common, name: string, label: string, value: number, fallback: number, shape: Shape, onCommit: (value: number) => void): ReactNode {
  return <NumberField key={name} name={name} label={label} value={value} fallback={fallback} min={shape.min} max={shape.max} digits={shape.digits}
    gesture={{ start: common.start, preview: next => common.preview(() => onCommit(next)),
        end: common.gesture.end, cancel: common.gesture.cancel, active: common.gesture.active }}
      scrub={shape.scrub} slider={shape.slider} unit={shape.unit} onCommit={onCommit} />;
}

/** A switch of the node, which takes no keys. */
function Switch({ name, label, checked, locked, onChange }: { name: string; label: string; checked: boolean; locked: boolean; onChange: (on: boolean) => void }) {
  const id = useId();
  return <div className="inspector-row" data-field={name}>
    <label htmlFor={id} className="inspector-label fusion-flag-label">{label}</label>
    <span className="inspector-value">
      <input id={id} type="checkbox" checked={checked} disabled={locked} onChange={event => onChange(event.target.checked)} data-test={`ai-${name}`} />
    </span>
  </div>;
}

/** The choices of each setting that is one of a few, as the engine names them, in the order of Resolve's menus. */
const MASK_QUALITIES: readonly MaskQuality[] = ['faster', 'better'];
const QUALITIES: readonly Quality[] = ['faster', 'better'];
const FILTERS: readonly MatteFilter[] = ['box', 'linear', 'gaussian', 'mitchell', 'lanczos'];
const BLANKINGS: readonly Blanking[] = ['entire', 'automatic', 'automatic_crop', 'manual'];
const SURFACES: readonly SurfaceSource[] = ['internal', 'depth'];
const LIGHTS: readonly LightKind[] = ['directional', 'point', 'spot'];
const SCENES: readonly SceneMode[] = ['background', 'boundary', 'object'];

const PLATES: readonly CleanPlate[] = ['gray', 'internal', 'external'];
/** The buttons that track a Magic Mask, in the order of Fusion's (p. 2461): Track Reverse, one frame back, Stop, Forward Then Reverse, one forward, Forward. */
export const MAGIC_TRACK_BUTTONS: readonly TrackButton[] = ['reverse', 'one_reverse', 'stop', 'forward_and_back', 'one_forward', 'forward'];

/** The name of each choice, by the English of the words of the inspectors. */
const QUALITY_NAMES = { faster: 'Faster', better: 'Better' } as const;
const FILTER_NAMES = { box: 'Box', linear: 'Linear', gaussian: 'Gaussian', mitchell: 'Mitchell', lanczos: 'Lanczos' } as const;
const BLANKING_NAMES = { entire: 'Process Entire Frame', automatic: 'Handle Automatically', automatic_crop: 'Auto and Extra Crop', manual: 'Manual Cropping' } as const;
const SURFACE_NAMES = { internal: 'Use Internal', depth: 'From Depth' } as const;
const LIGHT_NAMES = { directional: 'Directional', point: 'Point Source', spot: 'Spotlight' } as const;
const SCENE_NAMES = { background: 'Background', boundary: 'Boundary', object: 'Object' } as const;

const PLATE_NAMES = { gray: 'Gray Image', internal: 'Internal', external: 'External' } as const;

/** The direction of a job of a Magic Mask that a button of a tracker asks: Track Forward Then Reverse is both ways. */
export const jobDirection = (direction: TrackDirection): JobDirection => (direction === 'forward_and_back' ? 'both' : direction);

/** The sentence of a refusal of a job, in the words of the video jobs. */
const jobRefusal = (words: Messages, failure: unknown): string => refusalSentence(failure, words.hint.studio.videoAi);

/**
 * The picture of the clip's source at the source frame `frame`, upright, as `media.thumbnail` gives it, with the clicks of the mask at
 * that frame over it (blue add, red take away), on which strokes are drawn: each, let go, is told to `onStroke` in shares of the picture,
 * adding where the Stroke Mode is Add and Alt is not held. While `locked`, nothing is drawn.
 */
function StrokePad({ bridge, media, frame, aspect, clicks, adds, locked, common, onStroke }: {
  bridge: Pick<EngineBridge, 'call'>;
  media: string | null;
  frame: number | null;
  aspect: number;
  clicks: readonly MaskClick[];
  adds: boolean;
  locked: boolean;
  common: Common;
  onStroke: (points: SharePoint[], add: boolean) => void;
}) {
  const [picture, setPicture] = useState<{ png: string; aspect: number; frame: number; media: string } | null>(null);
  const [failed, setFailed] = useState(false);
  const [stroke, setStroke] = useState<{ points: SharePoint[]; add: boolean } | null>(null);
  useEffect(() => {
    let live = true;
    setFailed(false);
    setStroke(null);
    if (common.playing || media === null || frame === null) {
      setPicture(null);
      return () => { live = false; };
    }
    callEngine(bridge, 'media.thumbnail', { media, frame, height: PAD_HEIGHT })
      .then((answer) => { if (live) setPicture({ media, frame, png: answer.png, aspect: answer.height > 0 ? answer.width / answer.height : aspect }); })
      .catch(() => { if (live) { setPicture(null); setFailed(true); } });
    return () => { live = false; };
  }, [bridge, media, frame, aspect, common.playing]);
  const stale = common.playing || !picture || picture.frame !== frame || picture.media !== media;
  const shown = picture?.aspect ?? aspect;
  const placeOf = (event: ReactPointerEvent<SVGSVGElement>): SharePoint => {
    const box = event.currentTarget.getBoundingClientRect();
    const x = box.width > 0 ? (event.clientX - box.left) / box.width : 0;
    const y = box.height > 0 ? (event.clientY - box.top) / box.height : 0;
    return [Math.min(1, Math.max(0, x)), Math.min(1, Math.max(0, y))];
  };
  const down = (event: ReactPointerEvent<SVGSVGElement>) => {
    if (stale || locked || frame === null || event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture?.(event.pointerId);
    setStroke({ points: [placeOf(event)], add: adds && !event.altKey });
  };
  const move = (event: ReactPointerEvent<SVGSVGElement>) => {
    if (stroke === null) return;
    const at = placeOf(event);
    setStroke(drawn => (drawn === null ? null : { ...drawn, points: [...drawn.points, at] }));
  };
  const up = (event: ReactPointerEvent<SVGSVGElement>) => {
    if (stroke === null) return;
    if (event.currentTarget.hasPointerCapture?.(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    const done = { ...stroke, points: [...stroke.points, placeOf(event)] };
    setStroke(null);
    if (!stale && !locked) onStroke(done.points, done.add);
  };
  const colourOf = (add: boolean) => (add ? 'var(--accent)' : 'var(--red)');
  return <div className="fusion-ai-pad" data-test="fusion-ai-pad"
    style={{ position: 'relative', width: '100%', aspectRatio: `${shown}`, background: 'var(--ink-0)', borderRadius: 'var(--r1)', overflow: 'hidden' }}>
    {!stale && picture && <img src={`data:image/png;base64,${picture.png}`} alt="" draggable={false}
      style={{ position: 'absolute', inset: 0, width: '100%', height: '100%', objectFit: 'fill' }} data-test="fusion-ai-picture" />}
    <svg viewBox="0 0 1 1" preserveAspectRatio="none" role="img" aria-label={common.labels['Strokes']}
      style={{ position: 'absolute', inset: 0, width: '100%', height: '100%', touchAction: 'none', opacity: stale ? 0 : 1, cursor: locked || stale ? 'default' : 'crosshair' }}
      onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={() => setStroke(null)} data-test="fusion-ai-strokes">
      {clicks.map((click, index) => <circle key={index} cx={click.x} cy={click.y} r={0.01} style={{ fill: colourOf(click.add) }} data-add={click.add || undefined} />)}
      {stroke && <polyline points={stroke.points.map(([x, y]) => `${x},${y}`).join(' ')}
        style={{ fill: 'none', stroke: colourOf(stroke.add), strokeWidth: 2, vectorEffect: 'non-scaling-stroke' }} />}
    </svg>
    {failed && <p className="caption" role="status" style={{ position: 'absolute', left: 'var(--s2)', bottom: 'var(--s1)', margin: 0 }}
      data-test="fusion-ai-no-picture">{common.said['The picture of this frame cannot be shown.']}</p>}
  </div>;
}

/**
 * The settings of Fusion's Magic Mask (pp. 2459–2463), in the sections of its tabs. Tracking: the picture of the frame at the playhead
 * to draw strokes on (each kept as the clicks of `strokeClicks`, and the matte of that frame asked of the engine at once, the job
 * `magic_mask` of the direction `frame`), the Stroke Mode, the buttons that track the mask from the playhead with Stop, Clear Strokes
 * of the frame or of all of them, Regenerate All, the Reference Time with Set to Playhead and Go to Reference Frame, the Mode and
 * Post-Multiply Image. Matte: the Filter and the Blur of the matte, Erode/Dilate, Gamma, the two thresholds, Restore Fringe and Invert
 * Matte.
 */
function MagicMaskSettings({ node, common, bridge, timeline, clip, source, frame, onSeek }: {
  node: NodeOf<'magic_mask'>;
  common: Common;
  bridge: Pick<EngineBridge, 'call'>;
  timeline: Timeline;
  clip: Clip;
  source: Media | undefined;
  frame: number;
  onSeek: (frame: number, scrubbing: boolean) => void;
}) {
  const words = useWords();
  const { labels, said, locked, send } = common;
  const params = node.params;
  const objects = params.mask.objects;
  const at = sourceFrameOf(clip, timeline, source, frame);
  const aspect = uprightAspect(source);
  const [mode, setMode] = useState<'add' | 'subtract'>('add');
  const [cancelling, setCancelling] = useState<string | null>(null);
  const [localJob, setRunning] = useState<string | null>(null);
  const ctx = useAiContext();
  const running = ctx?.jobs.of({ timeline: timeline.id, clip: clip.id, node: node.id })
    .find(job => job.kind === 'magic_mask' && job.outcome === null)?.job ?? localJob;
  const [problem, setProblem] = useState<string | null>(null);
  const target: VideoJobTarget = { fusion: { timeline: timeline.id, clip: clip.id, node: node.id } };
  /** The job of the mask in `direction` from the source frame `from`: its id. */
  const ask = async (direction: JobDirection, from: number): Promise<string> => {
    const job: VideoJobAsk = { kind: 'magic_mask', target, direction, frame: from };
    return (await callEngine(bridge, 'video.job', { job })).job;
  };
  // While a track that the inspector asked goes on, the engine is asked now and then whether it still does: once it ended, the buttons
  // are on again.
  useEffect(() => {
    if (localJob === null) return undefined;
    const timer = setInterval(() => {
      callEngine(bridge, 'video.jobs')
        .then((listed) => { if (!listed.jobs.some(each => each.job === localJob)) setRunning(old => old === localJob ? null : old); })
        .catch(error => setProblem(jobRefusal(words, error)));
    }, JOB_POLL_MS);
    return () => clearInterval(timer);
  }, [bridge, localJob]);

  const stroked = (points: SharePoint[], add: boolean) => {
    if (at === null) return;
    const clicks = strokeClicks(points, aspect, add, at, Math.min(12, clickRoom(objects)));
    if (clicks.length === 0) {
      setProblem(said['The mask holds as many clicks as it can. Clear some strokes first.']);
      return;
    }
    setProblem(null);
    void send(found => (found.kind === 'magic_mask' ? { mask: { objects: strokedObjects(found.params.mask.objects, clicks) } } : null))
      .then(async (sent) => { if (sent) await ask('frame', at); })
      .catch((failure: unknown) => setProblem(jobRefusal(words, failure)));
  };
  const start = (direction: TrackDirection) => {
    if (at === null) return;
    setProblem(null);
    void ask(sourceDirection(clip, frame, jobDirection(direction)), at).then(setRunning).catch((failure: unknown) => setProblem(jobRefusal(words, failure)));
  };
  const stop = () => {
    const job = running;
    if (job === null || job === cancelling) return;
    setCancelling(job);
    setProblem(null);
    void callEngine(bridge, 'video.job.cancel', { job }).catch(error => {
      setCancelling(null);
      setProblem(jobRefusal(words, error));
    });
  };
  const reference = params.reference ?? firstClickFrame(objects);
  /** The generation of the mask of the node as it is sent, raised by one. */
  const raised = (found: NodeOf<'magic_mask'>): number => (found.params.mask.generation ?? 0) + 1;
  const [low, high] = params.threshold;
  const set = (patch: Record<string, unknown>) => void send(found => (found.kind === 'magic_mask' ? patch : null));
  return <>
    <h3 className="inspector-section">{labels['Tracking']}</h3>
    <p className="caption" data-test="fusion-ai-strokes-hint">{said[onMac()
      ? 'Draw strokes over what to pick on the picture below. Blue strokes add to the mask and red ones take from it, as do strokes drawn with ⌥ held.'
      : 'Draw strokes over what to pick on the picture below. Blue strokes add to the mask and red ones take from it, as do strokes drawn with Alt held.']}</p>
    <output className="caption">{MOST_CLICKS - clickRoom(objects)} / {MOST_CLICKS}</output>
    <StrokePad bridge={bridge} media={source?.id ?? null} frame={at} aspect={aspect} clicks={clicksAt(objects, at)} adds={mode === 'add'} locked={locked}
      common={common} onStroke={stroked} />
    {problem !== null && <p className="caption" role="alert" data-test="fusion-ai-problem">{problem}</p>}
    <SegmentField<'add' | 'subtract'> name="stroke_mode" label={labels['Stroke Mode']} value={mode}
      options={[{ value: 'add', label: labels['Add'] }, { value: 'subtract', label: labels['Subtract'] }]} onCommit={setMode} />
    <div className="fusion-track" data-test="fusion-ai-track">
      {cancelling && cancelling === running && <span role="status">{words.label.studio.cancelWaiting}</span>}
    <TrackButtons running={running !== null} stopping={cancelling === running} buttons={MAGIC_TRACK_BUTTONS} disabled={locked || at === null || objects.length === 0}
        onStart={start} onStop={stop} />
    </div>
    <div className="fusion-points-tools" role="group" aria-label={labels['Clear Strokes']}>
      <button type="button" className="color-tool" disabled={locked || at === null || clicksAt(objects, at).length === 0} data-test="ai-clear-current"
        onClick={() => { if (at !== null) void send(found => (found.kind === 'magic_mask' ? { mask: { objects: withoutClicksAt(found.params.mask.objects, at) } } : null)); }}>
        <Eraser size={14} aria-hidden="true" />{labels['Current']}</button>
      {/* Clear All raises the generation of the mask as Regenerate does, so that nothing that the tracking made is taken again. */}
      <button type="button" className="color-tool" disabled={locked || objects.length === 0} data-test="ai-clear-all"
        onClick={() => void send(found => (found.kind === 'magic_mask' ? { mask: { objects: [], generation: raised(found) }, reference: null } : null))}>
        <Eraser size={14} aria-hidden="true" />{labels['All']}</button>
    </div>
    <div className="fusion-points-tools" role="group" aria-label={labels['Disk Cache']}>
      {/* What the tracking made is made again: the generation of the mask is in the key of its series. */}
      <button type="button" className="color-tool" disabled={locked || at === null || reference === null || running !== null} data-test="ai-regenerate"
        onClick={() => {
          if (at === null || reference === null || running !== null) return;
          setProblem(null);
          void send(found => (found.kind === 'magic_mask' ? { mask: { generation: raised(found) } } : null))
            .then(async sent => { if (sent) setRunning(await ask('both', at)); })
            .catch((error: unknown) => setProblem(jobRefusal(words, error)));
        }}>
        <RefreshCw size={14} aria-hidden="true" />{labels['Regenerate All']}</button>
    </div>
    <NumberField name="reference" label={labels['Reference Time'] + ' · ' + words.label.studio.fusionSourceFrame} value={reference ?? 0} fallback={0} min={0} max={Number.MAX_SAFE_INTEGER} digits={0}
      scrub={0} disabled onCommit={() => {}} />
    {(params.reference ?? null) === null
      && <p className="caption" data-test="fusion-ai-no-reference">{said['No Reference Time is set: it is the frame of the first stroke.']}</p>}
    <div className="fusion-points-tools">
      <button type="button" className="color-tool" disabled={locked || at === null} data-test="ai-set-reference"
        onClick={() => { if (at !== null) set({ reference: at }); }}><Crosshair size={14} aria-hidden="true" />{labels['Set to Playhead']}</button>
      <button type="button" className="color-tool" disabled={reference === null} data-test="ai-go-reference"
        onClick={() => { if (reference !== null) onSeek(timelineFrameOf(clip, timeline, source, reference), false); }}>
        <Scan size={14} aria-hidden="true" />{labels['Go to Reference Frame']}</button>
    </div>
    <ChoiceField<MaskQuality> name="quality" label={labels['Mode']} value={params.mask.quality}
      options={MASK_QUALITIES.map(each => ({ value: each, label: labels[QUALITY_NAMES[each]] }))}
      onCommit={quality => void send(found => (found.kind === 'magic_mask' && found.params.mask.quality !== quality
        // Smart Refine is of Better alone: with Faster it is taken away.
        ? { mask: quality === 'faster' && found.params.mask.refine ? { quality, refine: null } : { quality } } : null))} />
    <Switch name="post_multiply" label={labels['Post-Multiply Image']} checked={params.post_multiply} locked={locked} onChange={on => set({ post_multiply: on })} />
    <h3 className="inspector-section">{labels['Matte']}</h3>
    <ChoiceField<MatteFilter> name="filter" label={labels['Filter']} value={params.filter}
      options={FILTERS.map(each => ({ value: each, label: labels[FILTER_NAMES[each]] }))} onCommit={filter => set({ filter })} />
    {numberField(common, 'matte_blur', labels['Blur'], params.matte_blur, 0, LENGTH, value => set({ matte_blur: value }))}
    {numberField(common, 'erode', labels['Erode/Dilate'], params.erode, 0, EITHER, value => set({ erode: value }))}
    {numberField(common, 'gamma', labels['Gamma'], params.gamma, 1, GAMMA, value => set({ gamma: value }))}
    {numberField(common, 'threshold.low', labels['Threshold Low'], low, 0, { ...SHARE, max: high }, value => set({ threshold: [Math.min(value, high), high] }))}
    {numberField(common, 'threshold.high', labels['Threshold High'], high, 1, { ...SHARE, min: low }, value => set({ threshold: [low, Math.max(value, low)] }))}
    <Switch name="restore_fringe" label={labels['Restore Fringe']} checked={params.restore_fringe} locked={locked} onChange={on => set({ restore_fringe: on })} />
    <Switch name="invert_matte" label={labels['Invert Matte']} checked={params.invert_matte} locked={locked} onChange={on => set({ invert_matte: on })} />
  </>;
}

/**
 * The settings of a Depth Map (pp. 2449–2451): Mode, Depth Map Preview and Invert; Adjust Map Levels, the Far and Near Limits (the near
 * kept above the far, as the engine keeps them) and Gamma; Isolate Specific Depth, turned on as the engine makes a new one, and its Target
 * Depth, Tolerance and Softness; Map Finesse; and Blanking Regions, with the four sides of Manual Cropping.
 */
function DepthMapSettings({ node, common }: { node: NodeOf<'depth_map'>; common: Common }) {
  const { labels, locked, send } = common;
  const params = node.params;
  const set = (patch: Record<string, unknown>) => void send(found => (found.kind === 'depth_map' ? patch : null));
  const isolate = params.isolate ?? null;
  const crop = params.crop;
  const cropField = (side: 0 | 1 | 2 | 3, name: string, label: string) => numberField(common, name, label, crop[side], 0, { ...SHARE, max: 0.5, slider: { min: 0, max: 0.5, step: 0.001 } },
    value => void send(found => (found.kind === 'depth_map' ? { crop: found.params.crop.map((each, at) => (at === side ? value : each)) } : null)));
  return <>
    <ChoiceField<Quality> name="quality" label={labels['Mode']} value={params.quality}
      options={QUALITIES.map(each => ({ value: each, label: labels[QUALITY_NAMES[each]] }))} onCommit={quality => set({ quality })} />
    <Switch name="preview" label={labels['Depth Map Preview']} checked={params.preview} locked={locked} onChange={on => set({ preview: on })} />
    <Switch name="invert" label={labels['Invert']} checked={params.invert} locked={locked} onChange={on => set({ invert: on })} />
    <h3 className="inspector-section">{labels['Adjust Map Levels']}</h3>
    {numberField(common, 'far', labels['Far Limit'], params.far, 0, { ...SHARE, max: Math.max(0, params.near - 0.001) }, value => set({ far: value }))}
    {numberField(common, 'near', labels['Near Limit'], params.near, 1, { ...SHARE, min: Math.min(1, params.far + 0.001) }, value => set({ near: value }))}
    {numberField(common, 'gamma', labels['Gamma'], params.gamma, 1, GAMMA, value => set({ gamma: value }))}
    <h3 className="inspector-section">{labels['Isolate Specific Depth']}</h3>
    <Switch name="isolate" label={labels['Isolation']} checked={isolate !== null} locked={locked}
      onChange={on => set({ isolate: on ? { target: 0.5, tolerance: 0.2, softness: 0.1 } : null })} />
    {isolate !== null && <>
      {numberField(common, 'isolate.target', labels['Target Depth'], isolate.target, 0.5, SHARE, value => set({ isolate: { target: value } }))}
      {numberField(common, 'isolate.tolerance', labels['Tolerance'], isolate.tolerance, 0.2, SHARE, value => set({ isolate: { tolerance: value } }))}
      {numberField(common, 'isolate.softness', labels['Softness'], isolate.softness, 0.1, SHARE, value => set({ isolate: { softness: value } }))}
    </>}
    <h3 className="inspector-section">{labels['Map Finesse']}</h3>
    {numberField(common, 'post_filter', labels['Post Filter'], params.post_filter, 0, LENGTH, value => set({ post_filter: value }))}
    {numberField(common, 'contract', labels['Contract/Expand'], params.contract, 0, EITHER, value => set({ contract: value }))}
    {numberField(common, 'blur', labels['Blur'], params.blur, 0, LENGTH, value => set({ blur: value }))}
    <ChoiceField<Blanking> name="blanking" label={labels['Blanking Regions']} value={params.blanking}
      options={BLANKINGS.map(each => ({ value: each, label: labels[BLANKING_NAMES[each]] }))} onCommit={blanking => set({ blanking })} />
    {params.blanking === 'manual' && <>
      {cropField(0, 'crop.left', labels['Crop Left'])}
      {cropField(1, 'crop.right', labels['Crop Right'])}
      {cropField(2, 'crop.top', labels['Crop Top'])}
      {cropField(3, 'crop.bottom', labels['Crop Bottom'])}
    </>}
  </>;
}

/**
 * The settings of a Relight (pp. 2484–2488): Mode and Surface Map (and, with its Normals input linked, that the map that comes in is lit),
 * Output Surface Map, the light and Relighting Map Preview; the Diffuse Reflection, the Light and the Surface Properties; and, by the
 * light, its direction (Azimuth and Elevation), its place, and of a spotlight its beam and its target.
 */
function RelightSettings({ node, common, normalsLinked }: { node: NodeOf<'relight'>; common: Common; normalsLinked: boolean }) {
  const { labels, said, locked, send } = common;
  const params = node.params;
  const words = useWords();
  const set = (patch: Record<string, unknown>) => void send(found => (found.kind === 'relight' ? patch : null));
  const placeField = (axis: 0 | 1 | 2, name: string, label: string, shape: Shape) => numberField(common, name, label, params.position[axis], [0.5, 0.5, 0.5][axis], shape,
    value => void send(found => (found.kind === 'relight' ? { position: found.params.position.map((each, at) => (at === axis ? value : each)) } : null)));
  const targetField = (axis: 0 | 1, name: string, label: string) => numberField(common, name, label, params.target[axis], 0.5, { ...SHARE, min: -10, max: 10 },
    value => void send(found => (found.kind === 'relight' ? { target: found.params.target.map((each, at) => (at === axis ? value : each)) } : null)));
  const shares: Shape = { ...SHARE, min: -10, max: 10 };
  return <>
    <ChoiceField<Quality> name="quality" label={labels['Mode']} value={params.quality}
      options={QUALITIES.map(each => ({ value: each, label: labels[QUALITY_NAMES[each]] }))} onCommit={quality => set({ quality })} />
    <ChoiceField<SurfaceSource> name="surface" label={labels['Surface Map']} value={params.surface}
      options={SURFACES.map(each => ({ value: each, label: labels[SURFACE_NAMES[each]] }))} onCommit={surface => set({ surface })} />
    {normalsLinked && <p className="caption" data-test="fusion-ai-normals">{said['With its Normals input linked, the node lights the map of surfaces that comes into it.']}</p>}
    <Switch name="output_surface_map" label={labels['Output Surface Map']} checked={params.output_surface_map} locked={locked}
      onChange={on => set({ output_surface_map: on })} />
    <Switch name="color_lighting" label={words.hint.studio.edit.match_color_lighting}
      checked={!!params.color_lighting} locked={locked} onChange={value => set({ color_lighting: value })} />
    <ChoiceField<LightKind> name="light" label={labels['Light']} value={params.light}
      options={LIGHTS.map(each => ({ value: each, label: labels[LIGHT_NAMES[each]] }))} onCommit={light => set({ light })} />
    <Switch name="preview" label={labels['Relighting Map Preview']} checked={params.preview} locked={locked} onChange={on => set({ preview: on })} />
    <h3 className="inspector-section">{labels['Diffuse Reflection']}</h3>
    {numberField(common, 'diffuse_brightness', labels['Brightness'], params.diffuse_brightness, 1, { ...SHARE, max: 2, slider: { min: 0, max: 2, step: 0.001 } },
      value => set({ diffuse_brightness: value }))}
    {numberField(common, 'diffuse_softness', labels['Softness'], params.diffuse_softness, 0.5, SHARE, value => set({ diffuse_softness: value }))}
    {numberField(common, 'falloff', labels['Distance Falloff'], params.falloff, 0.5, SHARE, value => set({ falloff: value }))}
    <h3 className="inspector-section">{labels['Light Properties']}</h3>
    {numberField(common, 'brightness', labels['Brightness'], params.brightness, 1, { ...SHARE, max: 4, slider: { min: 0, max: 4, step: 0.001 } },
      value => set({ brightness: value }))}
    {numberField(common, 'reach', labels['Reach'], params.reach, 0.5, SHARE, value => set({ reach: value }))}
    {numberField(common, 'contrast', labels['Contrast'], params.contrast, 1, { ...SHARE, max: 2, slider: { min: 0, max: 2, step: 0.001 } }, value => set({ contrast: value }))}
    <h3 className="inspector-section">{labels['Surface Properties']}</h3>
    {numberField(common, 'glossiness', labels['Glossiness'], params.glossiness, 0, SHARE, value => set({ glossiness: value }))}
    {numberField(common, 'specularity', labels['Specularity'], params.specularity, 0.5, SHARE, value => set({ specularity: value }))}
    {numberField(common, 'shadow_softness', labels['Shadow Softness'], params.shadow_softness, 0, SHARE, value => set({ shadow_softness: value }))}
    {params.light === 'directional' && <>
      <h3 className="inspector-section">{labels['Light Direction']}</h3>
      {numberField(common, 'azimuth', labels['Azimuth'], params.azimuth, 0, degrees(-180, 180), value => set({ azimuth: value }))}
      {numberField(common, 'elevation', labels['Elevation'], params.elevation, 45, degrees(-90, 90), value => set({ elevation: value }))}
    </>}
    {params.light !== 'directional' && <>
      <h3 className="inspector-section">{labels['Light Position']}</h3>
      {placeField(0, 'position.x', labels['Light X'], shares)}
      {placeField(1, 'position.y', labels['Light Y'], shares)}
      {placeField(2, 'position.z', labels['Light Z'], { ...shares, slider: { min: 0, max: 2, step: 0.001 } })}
    </>}
    {params.light === 'spot' && <>
      <h3 className="inspector-section">{labels['Spot']}</h3>
      {numberField(common, 'beam_angle', labels['Beam Angle'], params.beam_angle, 45, degrees(1, 170), value => set({ beam_angle: value }))}
      {numberField(common, 'edge_softness', labels['Edge Softness'], params.edge_softness, 0.5, SHARE, value => set({ edge_softness: value }))}
      {targetField(0, 'target.x', labels['Spot Target X'])}
      {targetField(1, 'target.y', labels['Spot Target Y'])}
    </>}
  </>;
}

/**
 * The settings of an Object Removal (pp. 2229–2232): Show Mask Overlay; Analysis, the button Scene Analysis (the job `object_removal`,
 * after the generation of the node is raised so that what it made before is made again), Assume No Motion, Scene Mode and Analysis
 * Boundary; Render, Search Range and Blend Mode; and the Clean Plate Source, of which External is a frame of the clip (`plate_frame`,
 * the source frame at the playhead where none is chosen yet), with Use Current Frame and Go to Frame, as the Color page's palette has it.
 */
function ObjectRemovalSettings({ node, common, bridge, timeline, clip, source, frame, onSeek, session, revision }: {
  node: NodeOf<'object_removal'>;
  common: Common;
  bridge: Pick<EngineBridge, 'call'> & Partial<Pick<EngineBridge, 'onEvent'>>;
  session: number;
  revision: number;
  timeline: Timeline;
  clip: Clip;
  source: Media | undefined;
  frame: number;
  onSeek: (frame: number, scrubbing: boolean) => void;
}) {
  const words = useWords();
  const { labels, said, locked, send } = common;
  const params = node.params;
  const at = sourceFrameOf(clip, timeline, source, frame);
  const plate = params.plate_frame ?? null;
  const [filled, setFilled] = useState<number | null>(null);
  useEffect(() => {
    let request = 0;
    setFilled(null);
    const refresh = () => {
      const index = ++request;
      const target = { fusion: { timeline: timeline.id, clip: clip.id, node: node.id } };
      void callEngine(bridge, 'video.series', { job: { kind: 'object_removal', target } }, { expectedSession: session }).then(answer => {
        if (index !== request) return;
        const done = answer?.series?.[0]?.done ?? [];
        setFilled(done.reduce((count, [first, last]) => count + last - first + 1, 0));
      }, () => { if (index === request) setFilled(null); });
    };
    refresh();
    const off = bridge.onEvent?.(event => {
      if (event.kind === 'notification' && event.session === session && event.method === 'video.job.finished') refresh();
    });
    return () => { ++request; off?.(); };
  }, [bridge, session, revision, timeline.id, clip.id, node.id]);
  const [problem, setProblem] = useState<string | null>(null);
  const set = (patch: Record<string, unknown>) => void send(found => (found.kind === 'object_removal' ? patch : null));
  const choosePlate = (chosen: CleanPlate) => void send(found => (found.kind !== 'object_removal' ? null
    // An external clean plate is a frame of the clip: the one at the playhead where none is chosen yet.
    : chosen === 'external' && (found.params.plate_frame ?? null) === null && at !== null ? { clean_plate: chosen, plate_frame: at }
      : { clean_plate: chosen }));
  const context = useAiContext();
  const [starting, setStarting] = useState(false);
  const active = context?.jobs.of({ timeline: timeline.id, clip: clip.id, node: node.id })
    .find(item => item.kind === 'object_removal' && item.outcome === null);
  const analyse = () => {
    if (starting || active) return;
    setStarting(true);
    setProblem(null);
    const target: VideoJobTarget = { fusion: { timeline: timeline.id, clip: clip.id, node: node.id } };
    const job: VideoJobAsk = { kind: 'object_removal', target };
    void send(found => (found.kind === 'object_removal' ? { generation: found.params.generation + 1 } : null))
      .then(async (sent) => {
        if (!sent) return;
        if (context) await context.jobs.ask(job);
        else await callEngine(bridge, 'video.job', { job }, { expectedSession: session });
      })
      .catch((failure: unknown) => setProblem(jobRefusal(words, failure)))
      .finally(() => setStarting(false));
  };
  return <>
    <Switch name="show_mask" label={labels['Show Mask Overlay']} checked={params.show_mask} locked={locked} onChange={on => set({ show_mask: on })} />
    <h3 className="inspector-section">{labels['Analysis']}</h3>
    {filled !== null && <p className="caption" role="status" data-test="fusion-ai-removal-filled">
      {filled ? `${words.label.studio.colorAi['Frames filled']} · ${filled}` : words.hint.studio.colorAi['These settings have not been analyzed yet.']}
    </p>}
    <p className="caption" data-test="fusion-ai-removal-hint">{said['Link a mask of what to remove to the Matte input, then press Scene Analysis. Press it again after changing these settings.']}</p>
    <div className="fusion-points-tools">
      <button type="button" className="color-tool" disabled={locked || starting || !!active} onClick={analyse} data-test="ai-scene-analysis">
        <Scan size={14} aria-hidden="true" />{starting ? words.label.studio.jobStarting : labels['Scene Analysis']}</button>
      {active && <><progress max={1} value={active.share} aria-label={labels['Scene Analysis']} />
        <button type="button" className="btn" disabled={active.cancelling} onClick={() => context?.jobs.cancel(active.job)}>
          {active.cancelling ? words.label.studio.cancelWaiting : words.label.cancel}
        </button></>}
    </div>
    {problem !== null && <p className="caption" role="alert" data-test="fusion-ai-problem">{problem}</p>}
    <Switch name="assume_no_motion" label={labels['Assume No Motion']} checked={params.assume_no_motion} locked={locked}
      onChange={on => set({ assume_no_motion: on })} />
    <ChoiceField<SceneMode> name="scene" label={labels['Scene Mode']} value={params.scene}
      options={SCENES.map(each => ({ value: each, label: labels[SCENE_NAMES[each]] }))} onCommit={scene => set({ scene })} />
    {numberField(common, 'grow', labels['Analysis Boundary'], params.grow, 4, { min: 0, max: 64, digits: 1, scrub: 0.1, slider: { min: 0, max: 64, step: 0.1 }, unit: 'px' },
      value => set({ grow: value }))}
    <h3 className="inspector-section">{labels['Render']}</h3>
    {numberField(common, 'search', labels['Search Range'], params.search, 10, { min: 1, max: 120, digits: 0, scrub: 0.25, slider: { min: 1, max: 120, step: 1 } },
      value => set({ search: Math.round(value) }))}
    <p className="caption">{words.hint.studio.edit.removal_linear}</p>
    <h3 className="inspector-section">{labels['Clean Plate']}</h3>
    <ChoiceField<CleanPlate> name="clean_plate" label={labels['Clean Plate Source']} value={params.clean_plate}
      options={PLATES.map(each => ({ value: each, label: labels[PLATE_NAMES[each]] }))} onCommit={choosePlate} />
    {params.clean_plate === 'external' && <>
      {plate === null
        ? <p className="caption" data-test="fusion-ai-no-plate">{said['An external clean plate is a frame of the clip: choose one.']}</p>
        : numberField(common, 'plate_frame', labels['Plate Frame'] + ' · ' + words.label.studio.fusionSourceFrame, plate, 0, { min: 0, max: Number.MAX_SAFE_INTEGER, digits: 0, scrub: 0.2 },
          value => set({ plate_frame: Math.max(0, Math.round(value)) }))}
      <div className="fusion-points-tools">
        <button type="button" className="color-tool" disabled={locked || at === null || at === plate} data-test="ai-plate-current"
          onClick={() => { if (at !== null) set({ plate_frame: at }); }}><Crosshair size={14} aria-hidden="true" />{labels['Use Current Frame']}</button>
        <button type="button" className="color-tool" disabled={plate === null || at === plate} data-test="ai-plate-go"
          onClick={() => { if (plate !== null) onSeek(timelineFrameOf(clip, timeline, source, plate), false); }}>
          <Scan size={14} aria-hidden="true" />{labels['Go to Frame']}</button>
      </div>
    </>}
  </>;
}

/**
 * The settings of a node of a composition whose planes models make: Magic Mask, Depth Map, Relight and Object Removal (spec of the video
 * AI round, §17.6 and §14.5), in the Inspector of the Fusion page (`FusionInspector.tsx`) and in the Effects tab of the Edit page's,
 * which give it these props. Above them, what the node works on: the picture of the clip's source at the frame that the clip shows, its
 * plane laid over its input as it comes (matched where it is fed by the MediaIn or by nodes that do not move the picture, and where the
 * source's picture was after a Transform or a Merge that moves it), its input handed on until its plane is made; or that the clip is
 * cut from no media, and the node has no plane. Each change is one transaction of the Inspector (`nodePatch`), a patch of the node's
 * settings; none takes keys.
 */
export function AiNodeInspector({ bridge, session, revision, timeline, clip, media, node, frame, onSeek, playing = false, locked, commit }: AiNodeInspectorProps) {
  const words = useWords();
  const labels = words.label.studio.fusionAi;
  const said = words.hint.studio.fusionAi;
  const at: FusionAt = { timeline: timeline.id, clip: clip.id };
  const ctx = useAiContext();
  const [problem, setProblem] = useState<string | null>(null);
  const gesture = useAudioGesture({ bridge, session, revision, identity: JSON.stringify([timeline.id, clip.id, node.id]),
    locked, onFailure: error => setProblem(jobRefusal(words, error)) });
  let previewing = false;
  const common: Common = {
    labels, said, locked, playing, gesture,
    start: () => {
      setProblem(null);
      return gesture.start([{ op: 'set_fusion_node', ...at, id: node.id, params: { ...node.params } }]);
    },
    preview: write => { previewing = true; try { write(); } finally { previewing = false; } },
    send: made => {
      if (!previewing) return commit(nodePatch(at, node.id, made));
      const params = made(node);
      if (params) gesture.preview([{ op: 'set_fusion_node', ...at, id: node.id, params }]);
      return Promise.resolve(false);
    },
  };
  const job = ctx?.jobs.of({ ...at, node: node.id }).at(-1);
  const wanted = node.kind === 'magic_mask' ? [QUALITY_MODELS[node.params.mask.quality]]
    : node.kind === 'depth_map' ? [DEPTH_MODELS[node.params.quality]]
    : node.kind === 'object_removal' ? ['migan']
    : node.params.surface !== 'internal' ? [] : [node.params.quality === 'better' ? SURFACE_MODEL : DEPTH_MODELS.faster];
  const source = mediaOf(clip, media);
  let body: ReactNode = null;
  if (node.kind === 'magic_mask') {
    body = <MagicMaskSettings node={node} common={common} bridge={bridge} timeline={timeline} clip={clip} source={source} frame={frame} onSeek={onSeek} />;
  } else if (node.kind === 'depth_map') {
    body = <DepthMapSettings node={node} common={common} />;
  } else if (node.kind === 'relight') {
    const linked = (clip.fusion?.links ?? []).some(link => link.to === node.id && link.input === 'normals');
    body = <RelightSettings node={node} common={common} normalsLinked={linked} />;
  } else if (node.kind === 'object_removal') {
    body = <ObjectRemovalSettings session={session} revision={revision} node={node} common={common} bridge={bridge} timeline={timeline} clip={clip} source={source} frame={frame}
      onSeek={onSeek} />;
  }
  return <div className="fusion-ai-node" data-node={node.id} data-kind={node.kind} data-test="ai-node-inspector">
     {ctx && wanted.length > 0 && <ModelsLine wanted={wanted} bridge={ctx.bridge} session={session} ctx={ctx} />}
    {problem && <p role="alert">{problem}</p>}
    {job?.outcome === 'failed' && <p role="alert">{words.hint.studio.videoAi[reasonHint(job.reason)]}</p>}
    {source === undefined
      ? <p className="caption" data-test="fusion-ai-no-media">{said['This clip has no source media. The node passes its input through unchanged.']}</p>
      : <>
        <p className="caption" data-test="fusion-ai-source">{said["The node works on the picture of the clip's source at the frame that the clip shows. Fed by the MediaIn, or by nodes that do not move the picture, its plane lies over its input; after a Transform or a Merge that moves the picture, it lies where the source's picture was."]}</p>
        <p className="caption" data-test="fusion-ai-pending">{said['The node passes its input through until processing finishes.']}</p>
      </>}
    {body}
  </div>;
}
