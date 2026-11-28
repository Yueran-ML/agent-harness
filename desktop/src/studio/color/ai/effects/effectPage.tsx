/**
 * The Color page as the panels of Object Removal and Face Refinement see it beside what the Effects palette gives them
 * (`EffectPanelProps` of `./parts`; video spec §2, §16, §17.6): the clip, its timeline and its media as models, the playhead as a frame
 * of the timeline and a way to move it, and the viewer's pointer, which a tool of a panel takes while it works on the picture (Face
 * Refinement's pick of a face, and the points of a face moved by hand). The page makes it with `useEffectPageOf` and gives it through
 * `EffectPageContext`; the viewer's input (`useViewerInput`) is handed the tool that has taken the pointer as its picker, after the
 * picker of colour in force (`viewerTaker`), as the Magic Mask palette's tool is. Where the palette was not told where the node is
 * (its `place`), the page's is taken (`placeOfPage`).
 *
 * Beside it, what the two panels share: where a point of the timeline monitor lies on the upright picture of the clip's source, in
 * shares (x right, y down, 0 to 1 over its width and height), and the other way; which source frame the clip shows at a frame of the
 * timeline, and the other way; the jobs of a kind of the node; the line of the models that are missing; a number that the engine keeps
 * whole; and the row of what a job of the node has made of the clip's frames, with the job as it goes.
 *
 * The engine lays a clip's picture as `compose/src/geometry.rs` says: the upright picture (its media's mirror and rotation done)
 * fitted to the canvas, its shape kept, in the middle; then moved by the clip's transform (shares of the canvas), made larger about
 * its middle and turned clockwise about it; a crop cuts the picture and does not move it. What these sums do not undo: the motion of
 * an analysed stabilizer, and a composition that moves the picture (the AI nodes of the Color page do nothing on a clip with a
 * composition of its own, §11.4).
 */
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { Download } from 'lucide-react';
import { useWords } from '../../../../app/locale';
import type { ColorAiLabel, ColorAiSentence } from '../../../../messages/colorAi';
import type { AiBridge, AiContext } from '../../../ai/context';
import { jobStageLabel, reasonHint } from '../../../ai/reasons';
import type { VideoJob, VideoJobsHandle } from '../../../ai/useVideoJobs';
import type { Clip, Media, Rate, Timeline, Transform, VideoFacts } from '../../../engine';
import { valueAt } from '../../../keyframes/value';
import type { AiModels } from '../../../photoEngine';
import type { ItemRuns, VideoJobAsk } from '../../../videoAiEngine';
import { NumberControl } from '../../controls';
import { firstShowing, keyClockOf, keyRunsOf, shownKeyRange } from '../../keyFrames';
import type { ViewerPicker } from '../../pickers';
import type { EditedNode, Edits, NodeEdit } from '../../useNodeEdit';
import { percent, useModels, useSeriesRuns } from './parts';
import { effectEdit, heldIn, isHeld, mergedRuns, runParts, type EffectPlace, type NumberSpec } from './settings';
import './removalFace.css';

// --- Where a point of the viewer lies on the picture of the clip.

/** An affine map of the plane: (x, y) goes to (a x + b y + tx, c x + d y + ty). */
export interface Affine { a: number; b: number; c: number; d: number; tx: number; ty: number }
/** A point of a plane: pixels of the canvas, or shares of the upright picture. */
export type Point = readonly [x: number, y: number];

/** Where an affine map puts a point. */
export function applied(map: Affine, [x, y]: Point): [number, number] {
  return [map.a * x + map.b * y + map.tx, map.c * x + map.d * y + map.ty];
}

/** The map that takes the points back where they were; none where the map flattens the plane (a clip made 0 times larger). */
export function inverted(map: Affine): Affine | null {
  const det = map.a * map.d - map.b * map.c;
  if (!Number.isFinite(det) || Math.abs(det) < 1e-12) return null;
  const [a, b, c, d] = [map.d / det, -map.b / det, -map.c / det, map.a / det];
  return { a, b, c, d, tx: -(a * map.tx + b * map.ty), ty: -(c * map.tx + d * map.ty) };
}

/** The size of a picture shown upright: its sides swapped by a quarter turn; a rotation that is no multiple of 90 is none. */
export function uprightSize(video: Pick<VideoFacts, 'width' | 'height' | 'rotation'>): [number, number] {
  const turned = ((Math.round(video.rotation) % 360) + 360) % 360;
  return turned === 90 || turned === 270 ? [video.height, video.width] : [video.width, video.height];
}

/** The size of the frame that a picture of `shown` pixels is fitted into on a canvas: as large as it fits, its shape kept. */
export function fittedSize(canvas: Point, shown: Point): [number, number] {
  if (canvas[0] <= 0 || canvas[1] <= 0 || shown[0] <= 0 || shown[1] <= 0) return [0, 0];
  return canvas[0] * shown[1] <= canvas[1] * shown[0] ? [canvas[0], (shown[1] * canvas[0]) / shown[0]] : [(shown[0] * canvas[1]) / shown[1], canvas[1]];
}

/** How a clip's transform is at a frame: moved by shares of the canvas, made larger, turned clockwise in degrees. */
export interface Moved { x: number; y: number; scale: number; rotation: number }

/** The transform of a clip at a frame of its keys (`keyClockOf`): each of its settings there. */
export function movedAt(transform: Transform, keyFrame: number): Moved {
  return {
    x: valueAt(transform.x, keyFrame), y: valueAt(transform.y, keyFrame),
    scale: valueAt(transform.scale, keyFrame), rotation: valueAt(transform.rotation, keyFrame),
  };
}

/**
 * How the points of a frame of `frame` pixels, fitted into a canvas, are put on it: its middle to the middle of the canvas moved by
 * `x` and `y` shares of it, then made `scale` times larger and turned `rotation` degrees clockwise about its middle (as the
 * compositor's `placement`).
 */
export function placementOf(canvas: Point, frame: Point, moved: Moved): Affine {
  const radians = (moved.rotation * Math.PI) / 180;
  const sin = Math.sin(radians);
  const cos = Math.cos(radians);
  // With y down, a clockwise turn takes x towards y.
  const [a, b, c, d] = [moved.scale * cos, -moved.scale * sin, moved.scale * sin, moved.scale * cos];
  const middle = [canvas[0] / 2 + moved.x * canvas[0], canvas[1] / 2 + moved.y * canvas[1]];
  const [halfWidth, halfHeight] = [frame[0] / 2, frame[1] / 2];
  return { a, b, c, d, tx: middle[0] - (a * halfWidth + b * halfHeight), ty: middle[1] - (c * halfWidth + d * halfHeight) };
}

/** A clip's picture laid on a canvas at a frame: the canvas, the frame that its picture is fitted into, and the maps between them. */
export interface Placed { canvas: [number, number]; frame: [number, number]; toCanvas: Affine; toFrame: Affine }

/** Where the picture of a clip of media lies on a canvas at a frame of a timeline of `rate`; none where it lies nowhere there. */
export function placedAt(clip: Clip, media: Media, rate: Rate, canvas: Point, timelineFrame: number): Placed | null {
  const video = media.facts.video;
  if (!video) return null;
  const frame = fittedSize(canvas, uprightSize(video));
  if (frame[0] <= 0 || frame[1] <= 0) return null;
  const toCanvas = placementOf(canvas, frame, movedAt(clip.transform, keyClockOf(clip, rate, media)(timelineFrame)));
  const toFrame = inverted(toCanvas);
  return toFrame === null ? null : { canvas: [canvas[0], canvas[1]], frame, toCanvas, toFrame };
}

/** A point of the canvas (pixels, a pixel's centre at .5, as `view.pointer` tells it) in shares of the upright picture. */
export function sharesOf(placed: Placed, point: Point): [number, number] {
  const [x, y] = applied(placed.toFrame, point);
  return [x / placed.frame[0], y / placed.frame[1]];
}

/** A place in shares of the upright picture as a point of the canvas, where `view.overlay` draws it. */
export function canvasOf(placed: Placed, shares: Point): [number, number] {
  return applied(placed.toCanvas, [shares[0] * placed.frame[0], shares[1] * placed.frame[1]]);
}

// --- Source frames.

/** The source frame of its media that a clip shows at a frame of the timeline: the picture's number at the media's rate; 0 of a still. */
export function sourceFrameOf(clip: Clip, media: Media, rate: Rate, timelineFrame: number): number {
  if (media.facts.video?.still) return 0;
  return keyClockOf(clip, rate, media)(timelineFrame);
}

/** The first frame of the timeline at which a clip shows a source frame of its media; none where it shows it nowhere, or of a still. */
export function timelineFrameOf(clip: Clip, media: Media, rate: Rate, sourceFrame: number): number | null {
  if (media.facts.video?.still) return null;
  const runs = keyRunsOf(clip) ?? [{ first: clip.start, last: clip.start + Math.max(clip.length, 1) - 1 }];
  return firstShowing(keyClockOf(clip, rate, media), runs, sourceFrame);
}

/** The least and the greatest source frame that a clip shows; 0 and 0 of a still. */
export function sourceRangeOf(clip: Clip, media: Media, rate: Rate): [number, number] {
  if (media.facts.video?.still) return [0, 0];
  return shownKeyRange(clip, keyClockOf(clip, rate, media));
}

// --- The page.

/** The Color page as the panels of Object Removal and Face Refinement see it. */
export interface EffectPage {
  /** The node that the palettes edit, where its grade is, and the playhead as its keys count it; none where there is no node. */
  edited: EditedNode | null;
  /** The timeline shown, its current clip and the clip's media where it is cut from media; none where the page grades photos. */
  timeline: Timeline | null;
  clip: Clip | null;
  media: Media | null;
  /** The playhead, a frame of the timeline. */
  frame: number;
  /** Move the playhead to a frame of the timeline. */
  onSeek(frame: number): void;
  /** Give the viewer's pointer to a tool of a panel, or take it back from the tool where it still has it. */
  take(tool: ViewerPicker): void;
  leave(tool: ViewerPicker): void;
  /**
   * The point of a face that Face Refinement moves by hand, chosen last, and what chooses another: kept by the page, as the palettes
   * are drawn anew whenever the playhead moves (`useNodeEdit` begins again) and a point chosen stays chosen.
   */
  landmark: number;
  onLandmark(landmark: number): void;
}

/** The Color page of the panels; none outside the page (a test that mounts a panel alone), where they work without the viewer. */
export const EffectPageContext = createContext<EffectPage | null>(null);

/** The Color page of the panels, or none. */
export function useEffectPage(): EffectPage | null {
  return useContext(EffectPageContext);
}

/** What the page knows of what the panels work on. */
export type EffectPageGiven = Omit<EffectPage, 'take' | 'leave' | 'landmark' | 'onLandmark'>;

/** The point of a face chosen at first: the tip of the nose (`FIRST_POINT` of `./faceTools`). */
const FIRST_LANDMARK = 1;

/**
 * The panels' view of the page, made once a render from what the page knows, and the tool of a panel that has taken the viewer's
 * pointer (none while no tool has it).
 */
export function useEffectPageOf(given: EffectPageGiven): { page: EffectPage; tool: ViewerPicker | null } {
  const [tool, setTool] = useState<ViewerPicker | null>(null);
  const [landmark, onLandmark] = useState(FIRST_LANDMARK);
  const take = useCallback((taker: ViewerPicker) => setTool(old => (old === taker ? old : taker)), []);
  const leave = useCallback((taker: ViewerPicker) => setTool(old => (old === taker ? null : old)), []);
  const { edited, timeline, clip, media, frame, onSeek } = given;
  const page = useMemo<EffectPage>(() => ({ edited, timeline, clip, media, frame, onSeek, take, leave, landmark, onLandmark }),
    [edited, timeline, clip, media, frame, onSeek, take, leave, landmark]);
  return { page, tool };
}

/**
 * What takes the viewer's pointer, the first that is there: the picker of colour in force (`pickers.active`: one armed for one click,
 * else the palette's while the on-screen control is Qualifier), then the tools of the palettes that have taken it, in the order given
 * (the Magic Mask palette's, then a panel's of the Effects palette).
 */
export function viewerTaker(...takers: readonly (ViewerPicker | null)[]): ViewerPicker | null {
  return takers.find((each): each is ViewerPicker => each !== null) ?? null;
}

/** What a panel works on, of the page: the node of a clip's own grade, the clip, its timeline and its media, which has a picture. */
export interface EffectWhere { edited: EditedNode; timeline: Timeline; clip: Clip; media: Media }

/** What a panel works on, where the page shows a clip of media with a picture whose own grade's node the palettes edit. */
export function whereOf(page: EffectPage | null): EffectWhere | null {
  if (page === null) return null;
  const { edited, timeline, clip, media } = page;
  if (edited === null || timeline === null || clip === null || media === null || edited.node.kind !== 'corrector') return null;
  const target = edited.target;
  if (target.level !== 'clip' || target.clip !== clip.id || target.timeline !== timeline.id) return null;
  if (clip.source.kind !== 'media' || clip.source.media !== media.id || !media.facts.video) return null;
  return { edited, timeline, clip, media };
}

/** Where the node is for its jobs, as the Effects palette says it (`EffectPlace`), worked out from what the page shows. */
export function placeOfPage(where: EffectWhere): EffectPlace {
  const { edited, timeline, clip, media } = where;
  return {
    target: { grade: edited.target, node: edited.node.id }, timeline: timeline.id, clip: clip.id, node: edited.node.id, found: true,
    media: media.id, span: sourceRangeOf(clip, media, timeline.rate), frame: sourceFrameOf(clip, media, timeline.rate, timelineFrameOfEdited(edited)),
    composed: clip.fusion != null,
  };
}

/** The frame of the timeline of the playhead that the node edited is told of; its frame of keys where it is told none. */
function timelineFrameOfEdited(edited: EditedNode): number {
  return edited.timelineFrame ?? edited.frame;
}

/** The jobs of a kind of the node, as the studio follows them: those that wait or run first, then those that ended, the latest first. */
export function jobsOfNode(jobs: VideoJobsHandle | null, place: EffectPlace | null, kind: string): readonly VideoJob[] {
  if (jobs === null || place === null) return [];
  const of = jobs.of({ timeline: place.timeline, clip: place.clip, node: place.node }).filter(each => each.kind === kind);
  return [...of.filter(each => each.outcome === null), ...of.filter(each => each.outcome !== null).reverse()];
}

/** How many frames runs hold, each `[first, last]` inclusive. */
export function framesIn(runs: ItemRuns): number {
  return runs.reduce((count, [first, last]) => count + Math.max(0, last - first + 1), 0);
}

// --- The models that a panel needs (spec §17.2).

/** The states of a model whose files are in place and checked. */
const PRESENT: ReadonlySet<string> = new Set(['installed', 'imported']);

/** The models among `wanted` that the list says are not installed, by their ids and titles; one that it does not name is not said. */
export function missingOf(listed: Pick<AiModels, 'models'> | null | undefined, wanted: readonly string[]): { id: string; title: string }[] {
  const given = listed?.models;
  const models = Array.isArray(given) ? given : [];
  return wanted.flatMap((id) => {
    const entry = models.find(each => each.id === id);
    return entry === undefined || PRESENT.has(entry.state) ? [] : [{ id, title: typeof entry.title === 'string' && entry.title !== '' ? entry.title : id }];
  });
}

/**
 * Above a panel's controls, where a model that its effect needs is not installed: that it is not, the models by their titles, and
 * Download, which opens the AI models panel of the Project Settings (as the Effects palette's own `ModelsWanted` says those of the
 * Depth Map and Relight). Nothing where all are there, or until `ai.models` has answered.
 */
export function ModelsLine({ wanted, bridge, session, ctx }: { wanted: readonly string[]; bridge: AiBridge; session: number; ctx: AiContext | null }) {
  const words = useWords();
  const listed = useModels(bridge, session);
  const missing = listed === null ? [] : missingOf(listed, wanted);
  if (missing.length === 0) return null;
  return <div className="effects-models" role="note" data-test="effects-models">
    <span className="caption">{words.hint.studio.colorAi['A model that this effect needs is not installed.']}</span>
    <span className="caption effects-models-names" data-test="effects-models-names">{missing.map(each => each.title).join(', ')}</span>
    {ctx !== null && <button type="button" className="btn btn-quiet" onClick={() => ctx.openSettings('ai')} data-test="effects-models-download">
      <Download size={13} aria-hidden="true" />{words.label.studio.photoAi.Download}
    </button>}
  </div>;
}

// --- A number that the engine keeps whole (a count of frames, a source frame).

/** A number of the effect that the engine keeps whole: dragged as one gesture and typed as the others are, and sent rounded. */
export function WholeNumberRow({ edit, path, name, spec, value, disabled, low = spec.low, high = spec.high }: {
  edit: NodeEdit; path: string; name: string; spec: NumberSpec; value: number; disabled: boolean; low?: number; high?: number;
}) {
  const edits = (next: number): Edits => effectEdit(path, Math.round(next));
  return <NumberControl key={edit.controlKey([`effect.${path}`])} name={name} field={`effect.${path}`} value={value} neutral={spec.neutral}
    low={low} high={high} digits={0} perPx={spec.perPx} disabled={disabled}
    onPreview={next => edit.preview(edits(next))} onCommit={next => edit.commit(edits(next))} onCancel={edit.cancel} />;
}

// --- What a job of the node has made of the clip's frames.

/**
 * A job of the node and its series, as the Effects palette shows the analysis of an effect: a bar of the source frames that the clip
 * shows with those that the series holds (`video.series {job}`, and the runs of the job as it goes) and the playhead's, how much of
 * them is made, and the job of the node that waits or runs, with its stage, how far it has come and Cancel; where one just failed, its
 * sentence; and, where the series is known to hold nothing and no job runs, `empty`. The series are asked again as a job of this kind
 * of the node ends, and as `again` changes.
 */
export function JobRow({ kind, job, place, bridge, session, ctx, again, settled, label, empty, test }: {
  kind: string;
  job: VideoJobAsk;
  place: EffectPlace;
  bridge: AiBridge;
  session: number;
  ctx: AiContext | null;
  /** What decides the series besides the node: another series is held once it changes. */
  again: string;
  /** Whether no change of the node is on its way, so that the engine holds the effect as the panel shows it. */
  settled: boolean;
  label: ColorAiLabel;
  empty?: ColorAiSentence;
  test: string;
}) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const jobLabels = words.label.studio.videoAi;
  const jobHints = words.hint.studio.videoAi;
  const [series, refresh] = useSeriesRuns(bridge, session, job, place.media, again, settled);
  const handle = ctx === null ? null : ctx.jobs;
  const node = `${place.timeline}/${place.clip}/${place.node}`;
  useEffect(() => {
    if (handle === null) return undefined;
    return handle.onFinished((finished) => {
      const of = finished.subject;
      if (finished.kind === kind && 'node' in of && `${of.timeline}/${of.clip}/${of.node}` === node) refresh();
    });
  }, [handle, kind, node, refresh]);
  const jobs = jobsOfNode(handle, place, kind);
  const running = jobs.find(each => each.outcome === null) ?? null;
  const ended = running === null ? jobs.find(each => each.outcome !== null) ?? null : null;
  const runs = mergedRuns(series, running?.done);
  const known = series !== null || running?.done !== undefined;
  const span = place.span;
  const frames = span === null ? 0 : span[1] - span[0] + 1;
  const share = span === null || frames <= 0 ? null : heldIn(runs, span) / frames;
  const atPlayhead = span !== null && place.frame >= span[0] && place.frame <= span[1];
  const name = labels[label];
  return <div className="effects-analysis-row" data-kind={kind} data-test={test} data-frames={known ? framesIn(runs) : undefined}
    data-held={(atPlayhead && isHeld(runs, place.frame)) || undefined}>
    <div className="effects-analysis-line">
      <span className="effects-analysis-name">{name}</span>
      {span !== null && <div className="effects-runs" role="img" aria-label={share === null ? name : `${name}: ${percent(share)}`}>
        {runParts(runs, span).map((part, at) => <span key={at} className="effects-run" data-test="effects-run"
          style={{ left: `${part.left * 100}%`, width: `${part.width * 100}%` }} />)}
        {atPlayhead && <span className="effects-playhead" style={{ left: `${((place.frame - span[0] + 0.5) / frames) * 100}%` }} />}
      </div>}
      {known && share !== null && <span className="caption effects-analysed" data-test={`${test}-share`}>{`${labels.Analysed} ${percent(share)}`}</span>}
    </div>
    {running !== null && <div className="effects-analysis-line" data-test={`${test}-job`}>
      <span className="caption" data-test={`${test}-stage`}>{jobLabels[jobStageLabel(running.stage)]}</span>
      <progress className="effects-progress" max={1} value={running.share} aria-label={name} />
      <span className="caption" data-test={`${test}-job-share`}>{percent(running.share)}</span>
      <button type="button" className="btn btn-quiet" disabled={running.cancelling} onClick={() => handle?.cancel(running.job)}
        data-test={`${test}-cancel`}>{jobLabels.Cancel}</button>
    </div>}
    {ended !== null && ended.outcome === 'failed' && <p className="caption effects-why" title={ended.message} data-test={`${test}-why`}>
      {jobHints[reasonHint(ended.reason)]}</p>}
    {empty !== undefined && running === null && series !== null && series.length === 0 && <p className="caption effects-note"
      data-test={`${test}-empty`}>{hints[empty]}</p>}
  </div>;
}

/** The latest of a value, read when it is used: what a handler that stays one object reads. */
export function useLatest<T>(value: T): { readonly current: T } {
  const held = useRef(value);
  held.current = value;
  return held;
}
