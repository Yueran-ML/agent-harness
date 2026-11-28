import { useEffect, useState } from 'react';
import { useWords } from '../../../../app/locale';
import type { ColorAiLabel, ColorAiSentence } from '../../../../messages/colorAi';
import { problemOf, useAiContext, type AiPaletteProps } from '../../../ai/context';
import { jobStageLabel, reasonHint, reasonOf, refusalSentence } from '../../../ai/reasons';
import { callEngine, type Corrector } from '../../../engine';
import type { TrackDirection as FaceDirection, VideoJobAsk } from '../../../videoAiEngine';
import type { FaceKey, FaceRefinement, SkinIsolation, SkinSource } from '../../../videoAiModel';
import type { EditValue, Edits, NodeEdit } from '../../useNodeEdit';
import {
  EffectChoice, EffectGroup, EffectNumber, EffectSwitch, ModelsWanted, RunsBar, jobsOfNode, placedAt, sourceFrameOf, sourceRangeOf, targetOf,
  timelineFrameOf, useEffectPage, useMissingModels, useSeriesRuns, whereOf, type EffectWhere,
} from './effectPage';
import {
  FACE_POINTS, FIRST_POINT, boxesOverlay, chosenAmong, isDetectedFace, keysAt, keysOverlay, nextKeyFrame, pickOf, useFaceTool, useViewOverlay,
  withKey, withoutKeysAt, type Detected, type FaceToolMode,
} from './faceTools';

/**
 * The panel of the Face Refinement of a node, in the Effects palette of the Color page (Reference Manual 20, pp. 3535–3542; video
 * spec §3.9, §16.2, §17.6). Its props are those that the palettes give the Effects palette (`AiPaletteProps`): the current node's
 * editing, and the engine of the session; what it works on of the page (the clip, its media, the playhead, the viewer's pointer) it
 * reads from `EffectPageContext`, and the video jobs from the AI context of the studio.
 *
 * - **Finding the face.** Detect Faces in Frame asks `face.detect` at the playhead; the boxes found are drawn over the viewer
 *   (`view.overlay`), and a click in one, or the face's button here, chooses it: `face` is its middle at the source frame shown, and
 *   `generation` is raised, as the face is tracked anew (the points moved by hand of another face are taken away with it).
 * - **Tracking.** Track Reverse, Track Reverse 1 Frame, Find in Frame, Track Forward then Reverse, Track Forward 1 Frame and Track
 *   Forward ask the job `face_track` from the source frame shown; Stop cancels it. The bar shows the source frames that the clip
 *   shows, those tracked (`video.series`, and the runs of the job as it goes) and the frame shown.
 * - **Interpolate (Keyframed).** With it on, a press on the viewer moves a point of the face at the source frame shown (`faceTools`):
 *   each move is a key of `corrections`, one step to undo; the keys of the frame are drawn over the viewer.
 * - **The groups** of §3.9, each a setting or a list of them at a path under `effect`: dragged as one gesture, typed, or reset by a
 *   double click on the name.
 */
export type FaceRefinementPanelProps = AiPaletteProps;

/** The models that Face Refinement needs: BlazeFace finds the face, Face Mesh follows its points (video spec §16.2). */
export const FACE_MODELS = ['blazeface_full', 'face_mesh'] as const;

/** Skin Isolation as at first, as the engine makes it (`SkinIsolation::default`). */
export const DEFAULT_SKIN: SkinIsolation = {
  source: 'internal', shadow: [0, 1], tint: [0, 1], temperature: [0, 1], limit_to_face: true, region_size: 0.5, region_softness: 0.5,
  flat_only: false, exclude_mouth: false, denoise: 0, refine: 0, show_mask: false,
};

/** Face Refinement as at first, as the engine makes it (`FaceRefinement::default`): no face, full strength, every group at 0. */
export const DEFAULT_FACE_REFINEMENT: FaceRefinement = {
  face: null, interpolate: false, corrections: [], strength: 1, skin: DEFAULT_SKIN, texture: [0, 0, 0, 0, 0], color: [0, 0, 0, 0],
  side_lighting: [0, 0, 0], eye_shadow: [0, 0], eyes: [0, 0, 0, 0], lips: [0, 0, 0], teeth: [0, 0], blush: [0, 0], forehead: [0, 0],
  cheeks: [0, 0], chin: [0, 0], show_overlay: false, generation: 0,
};

/** The Face Refinement of a corrector as the panel shows it, what it leaves out as at first; none where its effect is of another kind. */
export function faceOf(corrector: Corrector): FaceRefinement | null {
  const effect = corrector.effect;
  if (!effect || effect.kind !== 'face_refinement') return null;
  const { kind: _kind, ...settings } = effect;
  return { ...DEFAULT_FACE_REFINEMENT, ...settings, skin: { ...DEFAULT_SKIN, ...settings.skin } };
}

/** The tracking buttons in the manual's order (p. 3536), each with its glyph, as the Tracker palette draws its own. */
export const FACE_TRACK_BUTTONS: readonly { direction: FaceDirection; glyph: string; label: ColorAiLabel }[] = [
  { direction: 'reverse', glyph: '◀', label: 'Track Reverse' },
  { direction: 'one_reverse', glyph: '◀|', label: 'Track Reverse 1 Frame' },
  { direction: 'frame', glyph: '◉', label: 'Find in Frame' },
  { direction: 'both', glyph: '▶◀', label: 'Track Forward then Reverse' },
  { direction: 'one_forward', glyph: '|▶', label: 'Track Forward 1 Frame' },
  { direction: 'forward', glyph: '▶', label: 'Track Forward' },
];

/** The fields of the groups of numbers of a face. */
export type FaceGroupField = 'texture' | 'color' | 'side_lighting' | 'eye_shadow' | 'eyes' | 'lips' | 'teeth' | 'blush' | 'forehead' | 'cheeks' | 'chin';
/** A group of numbers of a face: its field, its name, and the name and range of each of its numbers in the order of the field. */
export interface FaceGroup { field: FaceGroupField; name: ColorAiLabel; items: readonly { label: ColorAiLabel; low: number; high: number }[] }

const SHARE = { low: 0, high: 1 } as const;
const SIGNED = { low: -1, high: 1 } as const;

/** The groups of numbers of a face (§3.9), in the order of the manual; each 0 to 1 but Color Grading and the angle of Side Lighting. */
export const FACE_GROUPS: readonly FaceGroup[] = [
  { field: 'texture', name: 'Skin Texture', items: [
    { label: 'Amount', ...SHARE }, { label: 'Scale', ...SHARE }, { label: 'Smoothing', ...SHARE }, { label: 'Detail Size', ...SHARE },
    { label: 'Detail', ...SHARE },
  ] },
  { field: 'color', name: 'Color Grading', items: [
    { label: 'Lift', ...SIGNED }, { label: 'Gamma', ...SIGNED }, { label: 'Gain', ...SIGNED }, { label: 'Saturation', ...SIGNED },
  ] },
  { field: 'side_lighting', name: 'Side Lighting', items: [{ label: 'Amount', ...SHARE }, { label: 'Angle', ...SIGNED }, { label: 'Softness', ...SHARE }] },
  { field: 'eye_shadow', name: 'Eye Shadow', items: [{ label: 'Upper Lid', ...SHARE }, { label: 'Lower Lid', ...SHARE }] },
  { field: 'eyes', name: 'Eye', items: [
    { label: 'Sharpening', ...SHARE }, { label: 'Brightening', ...SHARE }, { label: 'Eye Light', ...SHARE }, { label: 'Eyebag Removal', ...SHARE },
  ] },
  { field: 'lips', name: 'Lips', items: [{ label: 'Hue Shift', ...SHARE }, { label: 'Saturation', ...SHARE }, { label: 'Gamma', ...SHARE }] },
  { field: 'teeth', name: 'Teeth', items: [{ label: 'Blue Gain', ...SHARE }, { label: 'Gamma', ...SHARE }] },
  { field: 'blush', name: 'Blush', items: [{ label: 'Hue', ...SHARE }, { label: 'Saturation', ...SHARE }] },
  { field: 'forehead', name: 'Forehead', items: [{ label: 'Hue', ...SHARE }, { label: 'Saturation', ...SHARE }] },
  { field: 'cheeks', name: 'Cheeks', items: [{ label: 'Hue', ...SHARE }, { label: 'Saturation', ...SHARE }] },
  { field: 'chin', name: 'Chin', items: [{ label: 'Hue', ...SHARE }, { label: 'Saturation', ...SHARE }] },
];

/** The edits that put a number of a group: the group's list whole, with that number in its place and the others as they are. */
export function itemEdits(face: FaceRefinement, field: FaceGroupField, index: number, value: number): Edits {
  const values: number[] = [...face[field]];
  values[index] = value;
  return [[`effect.${field}`, { whole: values }]];
}

/** The ranges of Skin Isolation, each a low and a high end. */
export type SkinRange = 'shadow' | 'tint' | 'temperature';
const RANGES: readonly { field: SkinRange; name: ColorAiLabel }[] = [
  { field: 'shadow', name: 'Shadow Range' }, { field: 'tint', name: 'Tint Range' }, { field: 'temperature', name: 'Temp Range' },
];

/** The edits that put an end of a range of Skin Isolation: the range whole, its low end never above its high end. */
export function rangeEdits(skin: SkinIsolation, field: SkinRange, end: 0 | 1, value: number): Edits {
  const [low, high] = skin[field];
  const next: [number, number] = end === 0 ? [Math.min(value, high), high] : [low, Math.max(value, low)];
  return [[`effect.skin.${field}`, { whole: next }]];
}

/** The edits that choose a face found: its pick, the generation raised, and the points moved by hand of another face taken away. */
export function pickEdits(face: FaceRefinement, detected: Detected, index: number): Edits | null {
  const chosen = detected.faces[index];
  if (chosen === undefined || chosenAmong(detected, face.face) === index) return null;
  const edits: [string, EditValue][] = [['effect.face', { whole: pickOf(chosen, detected.source) }], ['effect.generation', face.generation + 1]];
  if (face.corrections.length > 0) edits.push(['effect.corrections', { whole: [] }]);
  return edits;
}

function SkinControls({ edit, skin }: { edit: NodeEdit; skin: SkinIsolation }) {
  const labels = useWords().label.studio.colorAi;
  const sources: readonly { value: SkinSource; label: string }[] = [
    { value: 'internal', label: labels['Internal Skin Model'] }, { value: 'input_alpha', label: labels['Input Alpha'] }, { value: 'none', label: labels.None },
  ];
  return <EffectGroup name={labels['Skin Isolation']} test="face-skin">
    <EffectSwitch edit={edit} path="effect.skin.show_mask" name={labels['Show Mask']} />
    <EffectChoice edit={edit} path="effect.skin.source" name={labels['Skin Mask Source']} choices={sources} />
    {RANGES.map(range => <span key={range.field} className="effect-pair" data-test={`face-skin-${range.field}`}>
      <span className="effect-pair-name">{labels[range.name]}</span>
      <EffectNumber edit={edit} path={`effect.skin.${range.field}.0`} name={`${labels[range.name]} ${labels.Low}`} low={0} high={1}
        edits={value => rangeEdits(skin, range.field, 0, value)} />
      <EffectNumber edit={edit} path={`effect.skin.${range.field}.1`} name={`${labels[range.name]} ${labels.High}`} low={0} high={1} neutral={1}
        edits={value => rangeEdits(skin, range.field, 1, value)} />
    </span>)}
    <EffectSwitch edit={edit} path="effect.skin.limit_to_face" name={labels['Limit to Face Region']} fallback={DEFAULT_SKIN.limit_to_face} />
    <EffectNumber edit={edit} path="effect.skin.region_size" name={labels['Region Size']} low={0} high={1} neutral={0.5} />
    <EffectNumber edit={edit} path="effect.skin.region_softness" name={labels['Region Softness']} low={0} high={1} neutral={0.5} />
    <EffectSwitch edit={edit} path="effect.skin.flat_only" name={labels['Flat Skin Areas Only']} />
    <EffectSwitch edit={edit} path="effect.skin.exclude_mouth" name={labels['Exclude Mouth']} />
    <EffectNumber edit={edit} path="effect.skin.denoise" name={labels['Denoise Mask']} low={0} high={1} />
    <EffectNumber edit={edit} path="effect.skin.refine" name={labels['Refine Mask']} low={0} high={1} />
  </EffectGroup>;
}

function GroupControls({ edit, face, group }: { edit: NodeEdit; face: FaceRefinement; group: FaceGroup }) {
  const labels = useWords().label.studio.colorAi;
  return <EffectGroup name={labels[group.name]} test={`face-${group.field}`}>
    {group.items.map((item, index) => <EffectNumber key={item.label} edit={edit} path={`effect.${group.field}.${index}`}
      name={labels[item.label]} low={item.low} high={item.high} edits={value => itemEdits(face, group.field, index, value)} />)}
  </EffectGroup>;
}

/** Face Location: Effect Strength, Interpolate (Keyframed), and the points of the face moved by hand at the source frame shown. */
function LocationControls({ edit, face, where, source, landmark, onLandmark, onGo }: {
  edit: NodeEdit;
  face: FaceRefinement;
  where: EffectWhere | null;
  source: number | null;
  landmark: number;
  onLandmark: (landmark: number) => void;
  onGo: (sourceFrame: number) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const here = source === null ? [] : keysAt(face.corrections, source);
  const before = source === null ? null : nextKeyFrame(face.corrections, source, -1);
  const after = source === null ? null : nextKeyFrame(face.corrections, source, 1);
  const off = !edit.enabled || where === null || source === null;
  return <EffectGroup name={labels['Face Location']} test="face-location" open>
    <EffectNumber edit={edit} path="effect.strength" name={labels['Effect Strength']} low={0} high={1} neutral={1} />
    <EffectSwitch edit={edit} path="effect.interpolate" name={labels['Interpolate (Keyframed)']} />
    {face.interpolate ? <>
      <label className="effect-pair">
        <span className="effect-pair-name">{labels.Point}</span>
        <select className="field" value={landmark} onChange={event => onLandmark(Number(event.target.value))} data-test="face-point">
          {FACE_POINTS.map(each => <option key={each.landmark} value={each.landmark}>{labels[each.label]}</option>)}
        </select>
      </label>
      <span className="caption" data-test="face-keys-here">{labels['Keys at this frame: {n}'].replace('{n}', String(here.length))}</span>
      <button type="button" className="btn btn-quiet" disabled={off || before === null} onClick={() => { if (before !== null) onGo(before); }}
        data-test="face-key-previous">{labels['Previous Key']}</button>
      <button type="button" className="btn btn-quiet" disabled={off || after === null} onClick={() => { if (after !== null) onGo(after); }}
        data-test="face-key-next">{labels['Next Key']}</button>
      <button type="button" className="btn btn-quiet" disabled={off || here.length === 0}
        onClick={() => { if (source !== null) edit.commit([['effect.corrections', { whole: withoutKeysAt(face.corrections, source) }]]); }}
        data-test="face-keys-delete-here">{labels['Delete Keys at This Frame']}</button>
      <button type="button" className="btn btn-quiet" disabled={!edit.enabled || face.corrections.length === 0}
        onClick={() => edit.commit([['effect.corrections', { whole: [] }]])} data-test="face-keys-delete-all">{labels['Delete All Keys']}</button>
      <p className="caption effect-note" data-test="face-keys-hint">{hints['Drag on the viewer to put the point chosen where it is at this frame; a point moved at this frame already is dragged from where it is.']}</p>
    </> : <p className="caption effect-note" data-test="face-keys-hint">{hints['Turn on Interpolate (Keyframed) to move the points of the face by hand.']}</p>}
  </EffectGroup>;
}

export function FaceRefinementPanel({ edit, bridge, session }: FaceRefinementPanelProps) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const ctx = useAiContext();
  const page = useEffectPage();
  const where = whereOf(page);
  const face = faceOf(edit.corrector);
  const base = faceOf(edit.base);
  const missing = useMissingModels(bridge, session, FACE_MODELS);
  const [detected, setDetected] = useState<Detected | null>(null);
  const [detecting, setDetecting] = useState(false);
  const [said, setSaid] = useState<ColorAiSentence | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [landmark, setLandmark] = useState<number>(FIRST_POINT);
  const playhead = page?.frame ?? 0;
  const source = where === null ? null : sourceFrameOf(where.clip, where.media, where.timeline.rate, playhead);
  const range: [number, number] = where === null ? [0, 0] : sourceRangeOf(where.clip, where.media, where.timeline.rate);
  const target = where === null ? null : targetOf(where);
  const jobs = jobsOfNode(ctx?.jobs ?? null, where, 'face_track');
  const running = jobs.find(each => each.outcome === null) ?? null;
  const ended = running === null ? jobs.find(each => each.outcome !== null) ?? null : null;
  const chosen = face?.face ?? null;
  // The series of the track does not hang on where a job begins or goes: it is asked of a job from the frame the face was chosen at.
  const seriesJob: VideoJobAsk | null = target === null || chosen === null ? null : { kind: 'face_track', target, direction: 'forward', frame: chosen.frame };
  const series = useSeriesRuns(bridge, session, seriesJob,
    JSON.stringify([base?.generation ?? 0, base?.face ?? null, jobs.map(each => `${each.job}:${each.outcome ?? ''}`)]));
  const runs = running?.done ?? series;
  // The faces found are shown at the frame that they were found at, and nowhere else; once the points of the face are moved by hand,
  // a press on the viewer is theirs, and the boxes go.
  const interpolating = face?.interpolate === true;
  useEffect(() => { if (interpolating) setDetected(null); }, [interpolating]);
  const shown = detected !== null && where !== null && detected.frame === playhead ? detected : null;
  const mode: FaceToolMode | null = where === null || face === null || !edit.enabled ? null
    : shown !== null ? 'pick' : face.interpolate && chosen !== null ? 'keys' : null;

  const pick = (index: number) => {
    if (shown === null || base === null) return;
    setSaid(null);
    const edits = pickEdits(base, shown, index);
    if (edits !== null) edit.commit(edits);
  };
  const putKey = (key: FaceKey) => {
    if (base === null) return;
    const next = withKey(base.corrections, key);
    if (next === null) {
      setSaid('No more points can be moved by hand: at most 4096 are kept.');
      return;
    }
    edit.commit([['effect.corrections', { whole: next }]]);
  };
  const live = useFaceTool({
    page, where, mode, detected: shown, corrections: base?.corrections ?? [], landmark, onPick: pick, onKey: putKey,
    onMissed: () => setSaid('Click inside a box on the viewer, or choose a face here, to refine it.'),
  });
  const placed = where === null ? null : placedAt(where.clip, where.media, where.timeline.rate, [where.timeline.width, where.timeline.height], playhead);
  const overlay = placed === null || face === null ? null
    : mode === 'pick' && shown !== null ? boxesOverlay(placed, shown.faces, chosenAmong(shown, chosen))
      : mode === 'keys' && source !== null ? keysOverlay(placed, keysAt(face.corrections, source), live) : null;
  useViewOverlay(bridge, session, overlay);

  if (face === null || base === null) {
    return <p className="caption color-empty" data-test="face-refinement-other">{hints['The effect of this node is of another kind.']}</p>;
  }
  const detect = () => {
    if (where === null) return;
    const at = where;
    const frame = playhead;
    setDetecting(true);
    setSaid(null);
    setFailed(null);
    callEngine(bridge, 'face.detect', { timeline: at.timeline.id, clip: at.clip.id, frame }, { expectedSession: session }).then((answer) => {
      const faces = Array.isArray(answer?.faces) ? answer.faces.filter(each => isDetectedFace(each)) : [];
      setDetected({ frame, source: sourceFrameOf(at.clip, at.media, at.timeline.rate, frame), faces });
      if (faces.length === 0) setSaid('No face was found in this frame.');
    }, (failure: unknown) => {
      setDetected(null);
      setFailed(reasonOf(failure) === null ? problemOf(failure) : refusalSentence(failure, words.hint.studio.videoAi));
    }).finally(() => setDetecting(false));
  };
  const track = (direction: FaceDirection) => {
    if (ctx === null || target === null || source === null || chosen === null) return;
    setSaid(null);
    // The face chosen is tracked: the boxes of the faces found go.
    setDetected(null);
    void ctx.jobs.ask({ kind: 'face_track', target, direction, frame: source });
  };
  const goTo = (sourceFrame: number) => {
    if (where === null || page === null) return;
    const to = timelineFrameOf(where.clip, where.media, where.timeline.rate, sourceFrame);
    if (to !== null) page.onSeek(to);
  };
  const chosenHere = shown === null ? null : chosenAmong(shown, chosen);
  const cannotTrack = ctx === null || where === null || chosen === null || !edit.enabled;
  const hint: ColorAiSentence | null = shown !== null ? 'Click inside a box on the viewer, or choose a face here, to refine it.'
    : detected !== null && where !== null ? 'The faces were found at another frame: detect them again here.'
      : chosen === null ? 'Detect the faces in the frame, then click the box of the face to refine.' : null;
  const videoLabels = words.label.studio.videoAi;
  const videoHints = words.hint.studio.videoAi;
  return <div className="effect-panel" data-test="face-refinement-panel">
    <ModelsWanted missing={missing} onOpen={ctx === null ? null : () => ctx.openSettings('ai')} />
    {where === null && <p className="caption effect-note" data-test="face-no-clip">{hints['Choose a clip of the timeline to work on its picture.']}</p>}
    <div className="effect-actions">
      <button type="button" className="btn" disabled={where === null || detecting || !edit.enabled} onClick={detect} data-test="face-detect">
        {labels['Detect Faces in Frame']}</button>
      <div className="effect-tracking" role="group" aria-label={videoLabels['Face Refinement']}
        title={chosen === null ? hints['Choose a face before tracking it.'] : undefined} data-test="face-tracking">
        {FACE_TRACK_BUTTONS.map(each => <button key={each.direction} type="button" className="icon-btn" aria-label={labels[each.label]}
          title={labels[each.label]} disabled={cannotTrack || running !== null} onClick={() => track(each.direction)}
          data-test={`face-track-${each.direction}`}>{each.glyph}</button>)}
        <button type="button" className="icon-btn" aria-label={labels.Stop} title={labels.Stop} disabled={running === null || running.cancelling}
          onClick={() => { if (running !== null && ctx !== null) ctx.jobs.cancel(running.job); }} data-test="face-track-stop">■</button>
      </div>
      <EffectSwitch edit={edit} path="effect.show_overlay" name={labels['Show Overlay']} />
    </div>
    {shown !== null && shown.faces.length > 0 && <div className="effect-faces" role="group" data-test="face-found">
      {shown.faces.map((each, index) => <button key={index} type="button" className="btn btn-quiet effect-face" aria-pressed={chosenHere === index}
        title={`${Math.round(each.score * 100)}%`} disabled={!edit.enabled} onClick={() => pick(index)} data-test={`face-found-${index}`}>
        {labels['Face {n}'].replace('{n}', String(index + 1))}</button>)}
    </div>}
    {hint !== null && <p className="caption effect-note" data-test="face-hint">{hints[hint]}</p>}
    {said !== null && <p className="caption effect-note" role="status" data-test="face-said">{hints[said]}</p>}
    {failed !== null && <p className="caption effect-problem" role="status" data-test="face-failed">{failed}</p>}
    <div className="effect-status" data-test="face-chosen">
      {chosen === null ? <span>{labels['No face chosen']}</span> : <>
        <span>{labels['Face chosen at frame {n}'].replace('{n}', String(chosen.frame))}</span>
        <button type="button" className="btn btn-quiet" disabled={where === null || chosen.frame === source} onClick={() => goTo(chosen.frame)}
          data-test="face-chosen-go">{labels['Go to Frame']}</button>
      </>}
      {running !== null && <>
        <span data-test="face-job-stage">{videoLabels[jobStageLabel(running.stage)]}</span>
        <progress max={1} value={running.share} aria-label={videoLabels['Face Refinement']} />
        <span data-test="face-job-share">{`${Math.round(running.share * 100)}%`}</span>
      </>}
      {ended !== null && ended.outcome === 'failed' && <span className="effect-problem" title={ended.message} data-test="face-job-why">
        {videoHints[reasonHint(ended.reason)]}</span>}
    </div>
    {chosen !== null && <RunsBar label="Tracked" runs={runs} range={range} at={source} test="face-tracked" />}
    <LocationControls edit={edit} face={base} where={where} source={source} landmark={landmark} onLandmark={setLandmark} onGo={goTo} />
    <SkinControls edit={edit} skin={base.skin} />
    {FACE_GROUPS.map(group => <GroupControls key={group.field} edit={edit} face={base} group={group} />)}
  </div>;
}
