import { useEffect, useState } from 'react';
import { useWords } from '../../../../app/locale';
import { problemOf, useAiContext, type AiPaletteProps } from '../../../ai/context';
import { jobStageLabel, reasonHint, reasonOf, refusalSentence } from '../../../ai/reasons';
import { subjectMatches } from '../../../ai/useVideoJobs';
import { callEngine, type Corrector } from '../../../engine';
import type { VideoJobAsk } from '../../../videoAiEngine';
import type { CleanPlate, ObjectRemoval, RemovalBlend, SceneMode } from '../../../videoAiModel';
import type { Edits, NodeEdit } from '../../useNodeEdit';
import {
  EffectChoice, EffectGroup, EffectNumber, EffectSwitch, ModelsWanted, RunsBar, framesIn, jobsOfNode, sourceFrameOf, sourceRangeOf, targetOf,
  timelineFrameOf, useEffectPage, useLatest, useMissingModels, useSeriesRuns, whereOf, type EffectWhere,
} from './effectPage';

/**
 * The panel of the Object Removal of a node, in the Effects palette of the Color page (Reference Manual 20, pp. 3567–3569; video spec
 * §3.9, §16.1, §17.6). Its props are those that the palettes give the Effects palette (`AiPaletteProps`): the current node's editing,
 * and the engine of the session; what it works on of the page (the clip, its media, the playhead) it reads from `EffectPageContext`,
 * and the video jobs from the AI context of the studio.
 *
 * The hole is the node's key (its windows, its qualifier and its Magic Mask), which the user draws and tracks with the other
 * palettes. The panel holds the manual's groups, each setting set by `set_node` at its path under `effect`:
 *
 * - **General**: Show Mask Overlay (`show_mask`), the node showing the hole, drawn by the engine.
 * - **Analysis**: Scene Analysis, which raises `generation` (one step, so that the fill is made again) and asks the job
 *   `object_removal` of the node; Assume No Motion; Scene Mode; Analysis Boundary (`grow`, the pixels at 1080 lines that the hole is
 *   grown by).
 * - **Render**: Search Range (`search`, the frames each way), Blend Mode.
 * - **Clean Plate**: Clean Plate Source (Gray Image, Internal, External: a frame of the clip, `plate_frame`, taken from the frame
 *   shown), and Build Clean Plate, which analyses again as Scene Analysis does: the plate is made in the analysis.
 *
 * Beneath, the job as it goes, the source frames filled (`video.series`, and the runs of the job as it goes), and what the last
 * analysis could not fill: those frames are shown grey, as Resolve shows them.
 */
export type ObjectRemovalPanelProps = AiPaletteProps;

/** The model that Object Removal needs where no frame shows what lies behind the object: MI-GAN (video spec §16.1). */
export const REMOVAL_MODELS = ['migan'] as const;

/** Object Removal as at first, as the engine makes it (`ObjectRemoval::default`). */
export const DEFAULT_OBJECT_REMOVAL: ObjectRemoval = {
  assume_no_motion: false, scene: 'background', grow: 4, search: 10, blend: 'linear', clean_plate: 'internal', plate_frame: null,
  show_mask: false, generation: 0,
};

/** The bounds of the numbers of Object Removal, as the engine checks them, and their values at first. */
export const REMOVAL_BOUNDS = {
  grow: { low: 0, high: 64, neutral: 4 },
  search: { low: 1, high: 120, neutral: 10 },
} as const;

/** The Object Removal of a corrector as the panel shows it, what it leaves out as at first; none where its effect is of another kind. */
export function removalOf(corrector: Corrector): ObjectRemoval | null {
  const effect = corrector.effect;
  if (!effect || effect.kind !== 'object_removal') return null;
  const { kind: _kind, ...settings } = effect;
  return { ...DEFAULT_OBJECT_REMOVAL, ...settings };
}

/** The edits that put a number that the engine keeps whole (a count of frames, a source frame): rounded. */
export const wholeEdits = (path: string) => (value: number): Edits => [[path, Math.round(value)]];

/** The edits that choose a clean plate: an external one is a frame of the clip, the one shown where none is chosen yet. */
export function plateEdits(removal: ObjectRemoval, plate: CleanPlate, shown: number | null): Edits {
  if (plate === 'external' && (removal.plate_frame === null || removal.plate_frame === undefined) && shown !== null) {
    return [['effect.clean_plate', { whole: plate }], ['effect.plate_frame', shown]];
  }
  return [['effect.clean_plate', { whole: plate }]];
}

/** How many frames the last analysis could not fill, as its result says them: a count, or runs of source frames; none where it does not. */
export function unfilledOf(said: unknown): number | null {
  if (typeof said === 'number' && Number.isFinite(said)) return Math.max(0, Math.round(said));
  if (!Array.isArray(said)) return null;
  const runs = said.filter((run): run is [number, number] => Array.isArray(run) && run.length === 2 && run.every(each => typeof each === 'number'));
  return runs.length === said.length ? framesIn(runs) : null;
}

/** The operation that raises the generation of the node's Object Removal, so that its fill is made again. */
export function regenerated(where: EffectWhere, removal: ObjectRemoval): Record<string, unknown> {
  return { op: 'set_node', grade: where.edited.target, id: where.edited.node.id, params: { effect: { generation: removal.generation + 1 } } };
}

function CleanPlateControls({ edit, removal, source, range, onGo, onBuild, building }: {
  edit: NodeEdit;
  removal: ObjectRemoval;
  source: number | null;
  /** The least and the greatest source frame that the clip shows, which a plate is one of. */
  range: [number, number];
  onGo: (sourceFrame: number) => void;
  onBuild: (() => void) | null;
  building: boolean;
}) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const plates: readonly { value: CleanPlate; label: string }[] = [
    { value: 'gray', label: labels['Gray Image'] }, { value: 'internal', label: labels.Internal }, { value: 'external', label: labels.External },
  ];
  const plate = removal.plate_frame ?? null;
  return <EffectGroup name={labels['Clean Plate']} test="removal-clean-plate" open>
    <span className="effect-choice" data-field="effect.clean_plate">
      <span className="effect-choice-name">{labels['Clean Plate Source']}</span>
      <span className="color-modes" role="radiogroup" aria-label={labels['Clean Plate Source']}>
        {plates.map(each => <button key={each.value} type="button" role="radio" aria-checked={removal.clean_plate === each.value} className="color-mode"
          disabled={!edit.enabled} onClick={() => { if (removal.clean_plate !== each.value) edit.commit(plateEdits(removal, each.value, source)); }}
          data-value={each.value}>{each.label}</button>)}
      </span>
    </span>
    {removal.clean_plate === 'external' && <>
      {plate === null ? <span className="caption effect-note" data-test="removal-plate-none">{hints['An external clean plate is a frame of the clip: choose one.']}</span>
        : <EffectNumber edit={edit} path="effect.plate_frame" name={labels['Plate Frame']} low={Math.max(0, range[0])} high={Math.max(0, range[0], range[1])}
          neutral={plate} digits={0} perPx={0.2} edits={wholeEdits('effect.plate_frame')} />}
      <button type="button" className="btn btn-quiet" disabled={!edit.enabled || source === null || source === plate}
        onClick={() => { if (source !== null) edit.commit([['effect.plate_frame', source]]); }} data-test="removal-plate-current">{labels['Use Current Frame']}</button>
      {plate !== null && <button type="button" className="btn btn-quiet" disabled={source === null || source === plate} onClick={() => onGo(plate)}
        data-test="removal-plate-go">{labels['Go to Frame']}</button>}
    </>}
    <button type="button" className="btn" disabled={onBuild === null || building || removal.clean_plate === 'gray'} onClick={() => onBuild?.()}
      data-test="removal-build-plate">{labels['Build Clean Plate']}</button>
  </EffectGroup>;
}

export function ObjectRemovalPanel({ edit, bridge, session }: ObjectRemovalPanelProps) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const ctx = useAiContext();
  const page = useEffectPage();
  const where = whereOf(page);
  const removal = removalOf(edit.corrector);
  const base = removalOf(edit.base);
  const missing = useMissingModels(bridge, session, REMOVAL_MODELS);
  const [asking, setAsking] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  // What the last analysis of this node, at its generation, could not fill.
  const [result, setResult] = useState<{ key: string; unfilled: number | null } | null>(null);
  const playhead = page?.frame ?? 0;
  const source = where === null ? null : sourceFrameOf(where.clip, where.media, where.timeline.rate, playhead);
  const range: [number, number] = where === null ? [0, 0] : sourceRangeOf(where.clip, where.media, where.timeline.rate);
  const target = where === null ? null : targetOf(where);
  const jobs = jobsOfNode(ctx?.jobs ?? null, where, 'object_removal');
  const running = jobs.find(each => each.outcome === null) ?? null;
  const ended = running === null ? jobs.find(each => each.outcome !== null) ?? null : null;
  const seriesJob: VideoJobAsk | null = target === null || base === null ? null : { kind: 'object_removal', target };
  // The settings decide the series that holds the fill: it is asked again as they change, and as a job of the node ends.
  const series = useSeriesRuns(bridge, session, seriesJob, JSON.stringify([base, jobs.map(each => `${each.job}:${each.outcome ?? ''}`)]));
  const runs = running?.done ?? series;
  const keyOf = (generation: number) => (where === null ? '' : `${where.timeline.id}/${where.clip.id}/${where.edited.node.id}/${generation}`);
  const latest = useLatest({ key: base === null ? '' : keyOf(base.generation) });
  const jobsHandle = ctx?.jobs ?? null;
  const timelineId = where?.timeline.id ?? null;
  const clipId = where?.clip.id ?? null;
  const nodeId = where?.edited.node.id ?? null;
  useEffect(() => {
    if (jobsHandle === null || timelineId === null || clipId === null || nodeId === null) return undefined;
    return jobsHandle.onFinished((finished) => {
      if (finished.kind !== 'object_removal' || finished.outcome !== 'done'
        || !subjectMatches(finished.subject, { timeline: timelineId, clip: clipId, node: nodeId })) return;
      setResult({ key: latest.current.key, unfilled: unfilledOf(finished.result?.unfilled) });
    });
  }, [jobsHandle, timelineId, clipId, nodeId, latest]);

  if (removal === null || base === null) {
    return <p className="caption color-empty" data-test="object-removal-other">{hints['The effect of this node is of another kind.']}</p>;
  }
  const analyse = () => {
    if (where === null || ctx === null || target === null) return;
    const at = where;
    const asked: VideoJobAsk = { kind: 'object_removal', target };
    setAsking(true);
    setFailed(null);
    callEngine(bridge, 'transaction.apply', { revision: at.edited.revision, ops: [regenerated(at, base)] }, { expectedSession: session })
      .then(() => ctx.jobs.ask(asked))
      .catch((failure: unknown) => setFailed(reasonOf(failure) === null ? problemOf(failure) : refusalSentence(failure, words.hint.studio.videoAi)))
      .finally(() => setAsking(false));
  };
  const goTo = (sourceFrame: number) => {
    if (where === null || page === null) return;
    const to = timelineFrameOf(where.clip, where.media, where.timeline.rate, sourceFrame);
    if (to !== null) page.onSeek(to);
  };
  const canAnalyse = where !== null && ctx !== null && edit.enabled && running === null && !asking && !edit.pending();
  const scenes: readonly { value: SceneMode; label: string }[] = [
    { value: 'background', label: labels.Background }, { value: 'boundary', label: labels.Boundary }, { value: 'object', label: labels.Object },
  ];
  const blends: readonly { value: RemovalBlend; label: string }[] = [{ value: 'linear', label: labels.Linear }, { value: 'adaptive', label: labels.Adaptive }];
  const unfilled = result !== null && result.key === keyOf(base.generation) ? result.unfilled : null;
  const videoLabels = words.label.studio.videoAi;
  const videoHints = words.hint.studio.videoAi;
  return <div className="effect-panel" data-test="object-removal-panel">
    <ModelsWanted missing={missing} onOpen={ctx === null ? null : () => ctx.openSettings('ai')} />
    {where === null && <p className="caption effect-note" data-test="removal-no-clip">{hints['Choose a clip of the timeline to work on its picture.']}</p>}
    <p className="caption effect-note" data-test="removal-hint">
      {hints['The hole is the key of this node: isolate the object with a window, the qualifier or Magic Mask, then press Scene Analysis.']}</p>
    <EffectGroup name={labels.General} test="removal-general" open>
      <EffectSwitch edit={edit} path="effect.show_mask" name={labels['Show Mask Overlay']} />
    </EffectGroup>
    <EffectGroup name={labels.Analysis} test="removal-analysis" open>
      <button type="button" className="btn" disabled={!canAnalyse} onClick={analyse} data-test="removal-analyse">{labels['Scene Analysis']}</button>
      <EffectSwitch edit={edit} path="effect.assume_no_motion" name={labels['Assume No Motion']} />
      <EffectChoice edit={edit} path="effect.scene" name={labels['Scene Mode']} choices={scenes} />
      <EffectNumber edit={edit} path="effect.grow" name={labels['Analysis Boundary']} low={REMOVAL_BOUNDS.grow.low} high={REMOVAL_BOUNDS.grow.high}
        neutral={REMOVAL_BOUNDS.grow.neutral} digits={1} perPx={0.1} />
      <p className="caption effect-note">{hints['Press Scene Analysis again after changing a setting of the analysis.']}</p>
    </EffectGroup>
    <EffectGroup name={labels.Render} test="removal-render" open>
      <EffectNumber edit={edit} path="effect.search" name={labels['Search Range']} low={REMOVAL_BOUNDS.search.low} high={REMOVAL_BOUNDS.search.high}
        neutral={REMOVAL_BOUNDS.search.neutral} digits={0} perPx={0.2} edits={wholeEdits('effect.search')} />
      <EffectChoice edit={edit} path="effect.blend" name={labels['Blend Mode']} choices={blends} />
    </EffectGroup>
    <CleanPlateControls edit={edit} removal={base} source={source} range={range} onGo={goTo} onBuild={canAnalyse ? analyse : null} building={asking} />
    <div className="effect-status" data-test="removal-status">
      {running !== null && <>
        <span data-test="removal-job-stage">{videoLabels[jobStageLabel(running.stage)]}</span>
        <progress max={1} value={running.share} aria-label={videoLabels['Object Removal']} />
        <span data-test="removal-job-share">{`${Math.round(running.share * 100)}%`}</span>
        <button type="button" className="btn btn-quiet" disabled={running.cancelling} onClick={() => ctx?.jobs.cancel(running.job)}
          data-test="removal-job-cancel">{labels.Stop}</button>
      </>}
      {ended !== null && ended.outcome === 'failed' && <span className="effect-problem" title={ended.message} data-test="removal-job-why">
        {videoHints[reasonHint(ended.reason)]}</span>}
      {failed !== null && <span className="effect-problem" role="status" data-test="removal-failed">{failed}</span>}
    </div>
    <RunsBar label="Frames filled" runs={runs} range={range} at={source} test="removal-filled" />
    {running === null && series !== null && series.length === 0 && <p className="caption effect-note" data-test="removal-not-analysed">
      {hints['These settings have not been analysed yet.']}</p>}
    {unfilled !== null && <p className="caption effect-note" role="status" data-test="removal-unfilled">
      {unfilled > 0 ? hints['{n} frames could not be filled: they are shown gray.'].replace('{n}', String(unfilled)) : hints['Every frame that was analysed is filled.']}
    </p>}
  </div>;
}
