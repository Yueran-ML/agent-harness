/**
 * The Color page as the panels of the effects of a node see it (video spec §2, §16, §17.6): Object Removal and Face Refinement work
 * on the picture of the current clip's source, so they are given the node that the palettes edit and where its grade is, the
 * timeline, the current clip and its media, the playhead and a way to move it, and the viewer's pointer, which a tool of a panel
 * takes while it works on the picture (Face Refinement's pick of a face, and the points of a face moved by hand). The page makes it
 * with `useEffectPageOf` and gives it through `EffectPageContext`; the viewer's input (`useViewerInput`) is handed the tool that has
 * taken the pointer as its picker, after a picker of colour that is armed and before a palette's own (`viewerTaker`).
 *
 * Beside it, what both panels share: where a point of the timeline monitor lies on the upright picture of the clip's source, in
 * shares (x right, y down, 0 to 1 over its width and height), and the other way; which source frame the clip shows at a frame of the
 * timeline, and the other way; the node that a job works on (`targetOf`) and its jobs; the runs of frames that a job's series holds
 * (`video.series`, which runs nothing); the models that a panel needs and that are not installed (`ai.models`, §17.2); and the
 * controls of the settings of an effect, each at a path under `effect`.
 *
 * The engine lays a clip's picture as `compose/src/geometry.rs` says: the upright picture (its media's mirror and rotation done)
 * fitted to the canvas, its shape kept, in the middle; then moved by the clip's transform (shares of the canvas), made larger about
 * its middle and turned clockwise about it; a crop cuts the picture and does not move it. What these sums do not undo: the motion of
 * an analysed stabilizer, and a composition that moves the picture (the AI nodes of the Color page do nothing on a clip with a
 * composition of its own, §11.4).
 */
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { useWords } from '../../../../app/locale';
import type { ColorAiLabel } from '../../../../messages/colorAi';
import type { AiBridge } from '../../../ai/context';
import type { VideoJob, VideoJobsHandle } from '../../../ai/useVideoJobs';
import { callEngine, type Clip, type Media, type Rate, type Timeline, type Transform, type VideoFacts } from '../../../engine';
import { valueAt } from '../../../keyframes/value';
import type { AiModels } from '../../../photoEngine';
import type { ItemRuns, VideoJobAsk, VideoJobTarget } from '../../../videoAiEngine';
import { NumberControl } from '../../controls';
import { getAt } from '../../corrector';
import { firstShowing, keyClockOf, keyRunsOf, shownKeyRange } from '../../keyFrames';
import type { ViewerPicker } from '../../pickers';
import type { EditedNode, Edits, NodeEdit } from '../../useNodeEdit';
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

/** The Color page as the panels of the effects of a node see it. */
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
}

/** The Color page of the panels of the effects; none outside the page (a test that mounts a panel alone), where they say so. */
export const EffectPageContext = createContext<EffectPage | null>(null);

/** The Color page of the panels of the effects, or none. */
export function useEffectPage(): EffectPage | null {
  return useContext(EffectPageContext);
}

/** What the page knows of what the panels work on. */
export type EffectPageGiven = Omit<EffectPage, 'take' | 'leave'>;

/**
 * The panels' view of the page, made once a render from what the page knows, and the tool of a panel that has taken the viewer's
 * pointer (none while no tool has it).
 */
export function useEffectPageOf(given: EffectPageGiven): { page: EffectPage; tool: ViewerPicker | null } {
  const [tool, setTool] = useState<ViewerPicker | null>(null);
  const take = useCallback((taker: ViewerPicker) => setTool(old => (old === taker ? old : taker)), []);
  const leave = useCallback((taker: ViewerPicker) => setTool(old => (old === taker ? null : old)), []);
  const { edited, timeline, clip, media, frame, onSeek } = given;
  const page = useMemo<EffectPage>(() => ({ edited, timeline, clip, media, frame, onSeek, take, leave }),
    [edited, timeline, clip, media, frame, onSeek, take, leave]);
  return { page, tool };
}

/**
 * What takes the viewer's pointer: a picker of colour that is armed for one click, else the tool of a panel of an effect that has
 * taken it, else the picker of the palette in force (`pickerInForce`).
 */
export function viewerTaker(armed: ViewerPicker | null, tool: ViewerPicker | null, active: ViewerPicker | null): ViewerPicker | null {
  return armed ?? tool ?? active;
}

/** What a panel works on: the node of a clip's own grade, the clip, its timeline and its media, which has a picture. */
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

/** The node that a job of a panel works on: the corrector of the clip's grade. */
export function targetOf(where: EffectWhere): VideoJobTarget {
  return { grade: where.edited.target, node: where.edited.node.id };
}

/** The jobs of a kind of the node that a panel works on, as the studio follows them; the one that waits or runs first. */
export function jobsOfNode(jobs: VideoJobsHandle | null, where: EffectWhere | null, kind: string): readonly VideoJob[] {
  if (jobs === null || where === null) return [];
  const of = jobs.of({ timeline: where.timeline.id, clip: where.clip.id, node: where.edited.node.id }).filter(each => each.kind === kind);
  return [...of.filter(each => each.outcome === null), ...of.filter(each => each.outcome !== null)];
}

// --- What the series of a job holds.

/** How many frames runs hold, each `[first, last]` inclusive. */
export function framesIn(runs: ItemRuns): number {
  return runs.reduce((count, [first, last]) => count + Math.max(0, last - first + 1), 0);
}

/** Whether runs hold a frame. */
export function holds(runs: ItemRuns | null | undefined, frame: number): boolean {
  return runs?.some(([first, last]) => first <= frame && frame <= last) === true;
}

/**
 * The runs of frames that the series of a job holds (`video.series`, which runs nothing), asked again whenever `again` changes; null
 * while none is known (no job to ask, or the engine did not answer). A job of a node makes the series of the clip's one media.
 */
export function useSeriesRuns(bridge: AiBridge, session: number, job: VideoJobAsk | null, again: string): ItemRuns | null {
  const [runs, setRuns] = useState<ItemRuns | null>(null);
  const asked = job === null ? '' : JSON.stringify(job);
  useEffect(() => {
    if (asked === '' || session <= 0) {
      setRuns(null);
      return undefined;
    }
    let gone = false;
    callEngine(bridge, 'video.series', { job: JSON.parse(asked) as VideoJobAsk }, { expectedSession: session }).then((answer) => {
      if (gone) return;
      const series = Array.isArray(answer?.series) ? answer.series : [];
      setRuns(series.flatMap(each => (Array.isArray(each.done) ? each.done : [])));
    }, () => { if (!gone) setRuns(null); });
    return () => { gone = true; };
  }, [bridge, session, asked, again]);
  return runs;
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

/** The models among `wanted` that are not installed: `ai.models` asked once, and again as the engine tells that they changed. */
export function useMissingModels(bridge: AiBridge, session: number, wanted: readonly string[]): { id: string; title: string }[] {
  const [missing, setMissing] = useState<{ id: string; title: string }[]>([]);
  const [changed, setChanged] = useState(0);
  const names = wanted.join(' ');
  useEffect(() => bridge.onEvent((event) => {
    if (event.kind === 'notification' && event.method === 'ai.changed' && event.session === session) setChanged(count => count + 1);
  }), [bridge, session]);
  useEffect(() => {
    if (session <= 0 || names === '') return undefined;
    let gone = false;
    callEngine(bridge, 'ai.models', {}, { expectedSession: session }).then((listed) => {
      if (!gone) setMissing(missingOf(listed, names.split(' ')));
    }, () => { /* Without the list nothing is said: a job that needs a missing model says so itself. */ });
    return () => { gone = true; };
  }, [bridge, session, names, changed]);
  return missing;
}

// --- The controls of the settings of an effect, each at a path under `effect`.

/**
 * A number of an effect at `path`: dragged as a gesture and sent once at its end, or typed (`NumberControl`); where the node leaves it
 * out (an older one), it is shown as at first, `neutral`.
 */
export function EffectNumber({ edit, path, name, low, high, neutral = 0, digits = 3, perPx, edits, disabled = false }: {
  edit: NodeEdit;
  path: string;
  name: string;
  low: number;
  high: number;
  neutral?: number;
  digits?: number;
  /** What a pixel of dragging adds: a two-hundred-and-fiftieth of the range where none is given. */
  perPx?: number;
  /** The edits that put a value there, where it is not the number at `path` alone (an item of a list is sent with the list). */
  edits?: (value: number) => Edits;
  disabled?: boolean;
}) {
  const made = edits ?? ((value: number): Edits => [[path, value]]);
  const value = typeof getAt(edit.corrector, path) === 'number' ? edit.value(path) : neutral;
  return <NumberControl key={edit.controlKey([path])} name={name} field={path} value={value} neutral={neutral} low={low} high={high}
    digits={digits} perPx={perPx ?? (high - low) / 250} disabled={disabled || !edit.enabled}
    onPreview={value => edit.preview(made(value))} onCommit={value => edit.commit(made(value))} onCancel={edit.cancel} />;
}

/** A switch of an effect at `path`, put whole as one step; where the node leaves it out, as at first, `fallback`. */
export function EffectSwitch({ edit, path, name, fallback = false, disabled = false }: {
  edit: NodeEdit; path: string; name: string; fallback?: boolean; disabled?: boolean;
}) {
  const at = getAt(edit.corrector, path);
  const on = typeof at === 'boolean' ? at : fallback;
  return <label className="effect-switch" data-field={path}>
    <input type="checkbox" checked={on} disabled={disabled || !edit.enabled} onChange={() => edit.commit([[path, { whole: !on }]])} />
    <span>{name}</span>
  </label>;
}

/**
 * A choice of an effect at `path` among a few, each a button of the palette's modes; the one chosen again sends nothing. Where the node
 * leaves it out, the first is chosen, as at first.
 */
export function EffectChoice<T extends string>({ edit, path, name, choices, disabled = false }: {
  edit: NodeEdit;
  path: string;
  name: string;
  choices: readonly { value: T; label: string }[];
  disabled?: boolean;
}) {
  const at = getAt(edit.corrector, path);
  const chosen = choices.some(each => each.value === at) ? at : choices[0]?.value;
  return <span className="effect-choice" data-field={path}>
    <span className="effect-choice-name">{name}</span>
    <span className="color-modes" role="radiogroup" aria-label={name}>
      {choices.map(each => <button key={each.value} type="button" role="radio" aria-checked={chosen === each.value} className="color-mode"
        disabled={disabled || !edit.enabled} onClick={() => { if (chosen !== each.value) edit.commit([[path, { whole: each.value }]]); }}
        data-value={each.value}>{each.label}</button>)}
    </span>
  </span>;
}

/** A group of the settings of an effect, under its name; open at first where `open`. */
export function EffectGroup({ name, test, open = false, children }: { name: string; test: string; open?: boolean; children: ReactNode }) {
  return <details className="effect-group" open={open} data-test={test}>
    <summary className="overline">{name}</summary>
    <div className="color-settings effect-group-body">{children}</div>
  </details>;
}

/**
 * The frames that a clip shows of its source, as a bar, with the runs that a series holds over them and the source frame shown;
 * nothing where the clip shows one frame alone (a still).
 */
export function RunsBar({ label, runs, range, at, test }: {
  label: ColorAiLabel;
  runs: ItemRuns | null;
  range: [number, number];
  at: number | null;
  test: string;
}) {
  const labels = useWords().label.studio.colorAi;
  const [first, last] = range;
  if (last <= first) return null;
  const span = last - first + 1;
  const share = (frame: number) => `${((Math.min(last + 1, Math.max(first, frame)) - first) / span) * 100}%`;
  const held = (runs ?? []).filter(([from, to]) => to >= first && from <= last);
  return <div className="effect-runs" role="img" aria-label={labels[label]} title={labels[label]} data-test={test}
    data-frames={runs === null ? undefined : framesIn(held)} data-held={(at !== null && holds(runs, at)) || undefined}>
    {held.map(([from, to]) => <span key={`${from}-${to}`} className="effect-run"
      style={{ left: share(from), width: `calc(${share(to + 1)} - ${share(from)})` }} data-run={`${from}-${to}`} />)}
    {at !== null && at >= first && at <= last && <span className="effect-runs-at" style={{ left: share(at) }} />}
  </div>;
}

/** The sentence and the button of a panel whose models are not installed: Download opens the AI models panel (spec §17.2). */
export function ModelsWanted({ missing, onOpen }: { missing: readonly { id: string; title: string }[]; onOpen: (() => void) | null }) {
  const words = useWords();
  if (missing.length === 0) return null;
  return <p className="caption effect-models" role="status" data-test="effect-models">
    <span>{words.hint.studio.videoAi['A model that this needs is not installed.']}</span>
    <span className="effect-models-names" data-test="effect-models-names">{missing.map(each => each.title).join(', ')}</span>
    {onOpen !== null && <button type="button" className="btn btn-quiet" onClick={onOpen} data-test="effect-models-download">
      {words.label.studio.photoAi.Download}</button>}
  </p>;
}

/** The latest of a value, read when it is used: what a handler that stays one object reads. */
export function useLatest<T>(value: T): { readonly current: T } {
  const held = useRef(value);
  held.current = value;
  return held;
}
