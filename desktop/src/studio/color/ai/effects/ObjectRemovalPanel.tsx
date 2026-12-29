import { useEffect, useState } from 'react';
import { useWords } from '../../../../app/locale';
import type { ColorAiLabel } from '../../../../messages/colorAi';
import { problemOf } from '../../../ai/context';
import { reasonOf, refusalSentence } from '../../../ai/reasons';
import { subjectMatches } from '../../../ai/useVideoJobs';
import { callEngine } from '../../../engine';
import type { VideoJobAsk } from '../../../videoAiEngine';
import type { CleanPlate, ObjectRemoval, RemovalBlend, SceneMode } from '../../../videoAiModel';
import type { Edits } from '../../useNodeEdit';
import {
  JobRow, ModelsLine, WholeNumberRow, framesIn, placeOfPage, timelineFrameOf, useEffectPage, useLatest, whereOf,
} from './effectPage';
import { ChoiceRow, Group, NumberRow, SwitchRow, type EffectPanelProps } from './parts';
import { effectEdit, fullObjectRemoval, type EffectPlace, type NumberSpec } from './settings';

/**
 * The props of the panel of Object Removal, as the Effects palette gives them (`EffectPanelProps<'object_removal'>` of `./parts`,
 * fixed by V3-10):
 *
 * - `edit: NodeEdit`: the current node's editing; a control sends its change as `edit.commit(effectEdit(path, value))` (one step),
 *   or a number dragged as `edit.preview(…)` and then `edit.commit(…)` (one gesture), `effectEdit` of `./settings`;
 * - `effect: EffectOf<'object_removal'>`: the node's Object Removal as it holds it, read whole by `fullObjectRemoval`;
 * - `place: EffectPlace | null`: where the node is (`place.target`, which `object_removal {target}` takes; the timeline, the clip,
 *   its media, the source frames that the clip shows and the one at the playhead, which an External clean plate takes); null where
 *   the palette was not told, and then the Color page's (`EffectPageContext`) is taken, or nothing is asked of the engine of it;
 * - `bridge: AiBridge` and `session: number`: the engine of the session (`video.series {job}` of the `fill` series);
 * - `ctx: AiContext | null`: the AI context of the studio, whose `jobs` ask Scene Analysis; null outside the studio;
 * - `disabled: boolean`: the controls take no change (the node's grade is not of a clip).
 */
export type ObjectRemovalPanelProps = EffectPanelProps<'object_removal'>;

/** The model that Object Removal needs where no frame shows what lies behind the object: MI-GAN (video spec §16.1). */
export const REMOVAL_MODELS: readonly string[] = ['migan'];

/** The numbers of Object Removal, as the engine bounds them (`ObjectRemoval::check`), with their values at first. */
export const REMOVAL_NUMBERS = {
  grow: { neutral: 4, low: 0, high: 64, digits: 1, perPx: 0.1 },
  search: { neutral: 10, low: 1, high: 120, digits: 0, perPx: 0.2 },
  plate_frame: { neutral: 0, low: 0, high: 0, digits: 0, perPx: 0.2 },
} as const satisfies Record<string, NumberSpec>;

/** The Scene Modes, the Blend Modes and the sources of a Clean Plate, by their names (pp. 3567–3568). */
export const SCENE_MODES: readonly (readonly [SceneMode, ColorAiLabel])[] = [['background', 'Background'], ['boundary', 'Boundary'], ['object', 'Object']];
export const BLEND_MODES: readonly (readonly [RemovalBlend, ColorAiLabel])[] = [['linear', 'Linear'], ['adaptive', 'Adaptive']];
export const CLEAN_PLATES: readonly (readonly [CleanPlate, ColorAiLabel])[] = [['gray', 'Gray Image'], ['internal', 'Internal'], ['external', 'External']];

/** The edits that choose a clean plate: an external one is a frame of the clip, the one shown where none is chosen yet. */
export function plateEdits(removal: ObjectRemoval, plate: CleanPlate, shown: number | null): Edits {
  if (plate === 'external' && (removal.plate_frame === null || removal.plate_frame === undefined) && shown !== null) {
    return [...effectEdit('clean_plate', plate), ...effectEdit('plate_frame', shown)];
  }
  return effectEdit('clean_plate', plate);
}

/** How many frames the last analysis could not fill, as its result says them: a count, or runs of source frames; none where it does not. */
export function unfilledOf(said: unknown): number | null {
  if (typeof said === 'number' && Number.isFinite(said)) return Math.max(0, Math.round(said));
  if (!Array.isArray(said)) return null;
  const runs = said.filter((run): run is [number, number] => Array.isArray(run) && run.length === 2 && run.every(each => typeof each === 'number'));
  return runs.length === said.length ? framesIn(runs) : null;
}

/** The operation that raises the generation of the node's Object Removal (Scene Analysis), so that its fill is made again. */
export function regenerated(place: EffectPlace, removal: ObjectRemoval): Record<string, unknown> {
  if ('fusion' in place.target) {
    const { timeline, clip, node } = place.target.fusion;
    return { op: 'set_fusion_node', timeline, clip, id: node, params: { generation: removal.generation + 1 } };
  }
  return { op: 'set_node', grade: place.target.grade, id: place.node, params: { effect: { generation: removal.generation + 1 } } };
}

/**
 * What the last analysis of each node could not fill, by its node and generation, for the engine of a bridge: kept beside the panel,
 * as the palettes are drawn anew whenever the playhead moves.
 */
const unfilledHeld = new WeakMap<object, Map<string, number | null>>();

/** What the analyses of the nodes of a bridge's engine could not fill. */
function unfilledFor(bridge: object): Map<string, number | null> {
  const made = unfilledHeld.get(bridge) ?? new Map<string, number | null>();
  unfilledHeld.set(bridge, made);
  return made;
}

/** What decides the series `fill` besides the node and its key: the settings of the analysis and its generation (video spec §6.3). */
export function fillSettings(removal: ObjectRemoval): string {
  const { show_mask: _shown, ...settings } = removal;
  return JSON.stringify(settings);
}

/**
 * The panel of Object Removal in the Effects palette (Reference Manual 20, pp. 3567–3569; video spec §3.9, §16.1, §17.6). The hole is
 * the node's key (its windows, its qualifier and its Magic Mask), which the other palettes draw and track. Its groups are the
 * manual's, each setting put by `set_node` at its path under `effect`:
 *
 * - General: Show Mask Overlay (`show_mask`), the node showing the hole, drawn by the engine;
 * - Analysis: Scene Analysis, which raises `generation` (one step, so that the fill is made again) and then asks the job
 *   `object_removal` of the node; Assume No Motion; Scene Mode; Analysis Boundary (`grow`, the pixels at 1080 lines that the hole
 *   is grown by);
 * - Render: Search Range (`search`, the frames each way, whole), Blend Mode;
 * - Clean Plate: Clean Plate Source (Gray Image, Internal, External: a frame of the clip, `plate_frame`, the frame shown where none
 *   is chosen), the plate's frame, Use Current Frame, and Build Clean Plate, which analyses again as Scene Analysis does: the plate
 *   is made in the analysis.
 *
 * Beneath, the frames filled of the series `fill` with the job as it goes, and what the last analysis could not fill: those frames
 * are shown grey, as Resolve shows them.
 */
export function ObjectRemovalPanel({ edit, effect, place, bridge, session, ctx, disabled }: ObjectRemovalPanelProps) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const removal = fullObjectRemoval(effect);
  const page = useEffectPage();
  const where = whereOf(page);
  const at = place ?? (where === null ? null : placeOfPage(where));
  const [asking, setAsking] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  // What the last analysis of this node, at its generation, could not fill: drawn again once it is told.
  const [, setTold] = useState(0);
  const keyOf = (generation: number) => (at === null ? '' : `${at.timeline}/${at.clip}/${at.node}/${generation}`);
  const latest = useLatest(keyOf(removal.generation));
  const handle = ctx?.jobs ?? null;
  const node = at === null ? null : { timeline: at.timeline, clip: at.clip, node: at.node };
  const nodeKey = node === null ? '' : JSON.stringify(node);
  useEffect(() => {
    if (handle === null || nodeKey === '') return undefined;
    const subject = JSON.parse(nodeKey) as { timeline: string; clip: string; node: string };
    return handle.onFinished((finished) => {
      if (finished.kind !== 'object_removal' || finished.outcome !== 'done' || !subjectMatches(finished.subject, subject)) return;
      unfilledFor(bridge).set(latest.current, unfilledOf(finished.result?.unfilled));
      setTold(count => count + 1);
    });
  }, [handle, nodeKey, latest, bridge]);

  const put = (path: string, value: unknown) => edit.commit(effectEdit(path, value));
  const running = ctx !== null && at !== null && ctx.jobs.of({ timeline: at.timeline, clip: at.clip, node: at.node })
    .some(each => each.kind === 'object_removal' && each.outcome === null);
  const canAnalyse = at !== null && ctx !== null && !disabled && !running && !asking && !edit.pending();
  const analyse = () => {
    if (at === null || ctx === null) return;
    const asked: VideoJobAsk = { kind: 'object_removal', target: at.target };
    setAsking(true);
    setFailed(null);
    callEngine(bridge, 'transaction.apply', { revision: ctx.revision, ops: [regenerated(at, removal)] }, { expectedSession: session })
      .then(() => ctx.jobs.ask(asked))
      .catch((failure: unknown) => setFailed(reasonOf(failure) === null ? problemOf(failure) : refusalSentence(failure, words.hint.studio.videoAi)))
      .finally(() => setAsking(false));
  };
  const goTo = (sourceFrame: number) => {
    if (where === null || page === null) return;
    const to = timelineFrameOf(where.clip, where.media, where.timeline.rate, sourceFrame);
    if (to !== null) page.onSeek(to);
  };
  const shown = at === null ? null : at.frame;
  const plate = removal.plate_frame ?? null;
  const span = at?.span ?? null;
  const unfilled = at === null ? null : unfilledFor(bridge).get(keyOf(removal.generation)) ?? null;
  const choices = <T extends string>(of: readonly (readonly [T, ColorAiLabel])[]) => of.map(([each, name]) => [each, labels[name]] as const);
  return <div className="effects-panel" data-kind="object_removal" data-test="object-removal-panel">
    <ModelsLine wanted={REMOVAL_MODELS} bridge={bridge} session={session} ctx={ctx} />
    <p className="caption effect-hint" data-test="removal-hint">
      {hints['The hole is the key of this node: isolate the object with a window, the qualifier or Magic Mask, then press Scene Analysis.']}</p>
    <Group title={labels.General} test="removal-general">
      <SwitchRow name={labels['Show Mask Overlay']} checked={removal.show_mask} disabled={disabled} onChange={on => put('show_mask', on)} test="removal-show-mask" />
    </Group>
    <Group title={labels.Analysis} test="removal-analysis">
      <button type="button" className="btn" disabled={!canAnalyse} onClick={analyse} data-test="removal-analyse">{labels['Scene Analysis']}</button>
      <SwitchRow name={labels['Assume No Motion']} checked={removal.assume_no_motion} disabled={disabled} onChange={on => put('assume_no_motion', on)}
        test="removal-no-motion" />
      <ChoiceRow name={labels['Scene Mode']} value={removal.scene} choices={choices(SCENE_MODES)} disabled={disabled} onChange={scene => put('scene', scene)}
        test="removal-scene" />
      <NumberRow edit={edit} path="grow" name={labels['Analysis Boundary']} spec={REMOVAL_NUMBERS.grow} value={removal.grow} disabled={disabled} />
      <p className="caption effect-hint">{hints['Press Scene Analysis again after changing a setting of the analysis.']}</p>
    </Group>
    <Group title={labels.Render} test="removal-render">
      <WholeNumberRow edit={edit} path="search" name={labels['Search Range']} spec={REMOVAL_NUMBERS.search} value={removal.search} disabled={disabled} />
      <ChoiceRow name={labels['Blend Mode']} value={removal.blend} choices={choices(BLEND_MODES)} disabled={disabled} onChange={blend => put('blend', blend)}
        test="removal-blend" />
    </Group>
    <Group title={labels['Clean Plate']} test="removal-clean-plate">
      <ChoiceRow name={labels['Clean Plate Source']} value={removal.clean_plate} choices={choices(CLEAN_PLATES)} disabled={disabled}
        onChange={source => edit.commit(plateEdits(removal, source, shown))} test="removal-plate" />
      {removal.clean_plate === 'external' && <>
        {plate === null ? <span className="caption effect-hint" data-test="removal-plate-none">{hints['An external clean plate is a frame of the clip: choose one.']}</span>
          : <WholeNumberRow edit={edit} path="plate_frame" name={labels['Plate Frame']} spec={{ ...REMOVAL_NUMBERS.plate_frame, neutral: shown ?? plate }} value={plate} disabled={disabled}
            low={Math.max(0, span?.[0] ?? 0)} high={Math.max(0, span?.[0] ?? 0, span?.[1] ?? plate)} />}
        <button type="button" className="btn btn-quiet" disabled={disabled || shown === null || shown === plate}
          onClick={() => { if (shown !== null) put('plate_frame', shown); }} data-test="removal-plate-current">{labels['Use Current Frame']}</button>
        {plate !== null && <button type="button" className="btn btn-quiet" disabled={where === null || shown === plate} onClick={() => goTo(plate)}
          data-test="removal-plate-go">{labels['Go to Frame']}</button>}
      </>}
      <button type="button" className="btn" disabled={!canAnalyse || removal.clean_plate === 'gray'} onClick={analyse}
        data-test="removal-build-plate">{labels['Build Clean Plate']}</button>
    </Group>
    {at === null ? <p className="caption effect-hint" data-test="removal-no-clip">{hints['Choose a clip of the timeline to work on its picture.']}</p>
      : <JobRow kind="object_removal" job={{ kind: 'object_removal', target: at.target }} place={at} bridge={bridge} session={session} ctx={ctx}
        again={fillSettings(removal)} settled={!edit.pending()} label="Frames filled" empty="These settings have not been analyzed yet." test="removal-filled" />}
    {failed !== null && <p className="caption effects-why" role="status" data-test="removal-failed">{failed}</p>}
    {unfilled !== null && <p className="caption effect-hint" role="status" data-test="removal-unfilled">
      {unfilled > 0 ? hints['{n} frames could not be filled: they are shown gray.'].replace('{n}', String(unfilled)).replace(/^1 frames could not be filled: they are shown gray\.$/, '1 frame could not be filled. It is shown in gray.') : hints['Every frame that was analyzed is filled.']}
    </p>}
  </div>;
}
