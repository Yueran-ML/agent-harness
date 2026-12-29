import { useEffect, useState } from 'react';
import { useWords } from '../../../../app/locale';
import type { ColorAiLabel, ColorAiSentence } from '../../../../messages/colorAi';
import { problemOf } from '../../../ai/context';
import { reasonOf, refusalSentence } from '../../../ai/reasons';
import { callEngine } from '../../../engine';
import { sourceDirection } from '../sourceDirection';
import type { TrackDirection as FaceDirection, VideoJobAsk } from '../../../videoAiEngine';
import type { FaceKey, FaceRefinement, SkinIsolation, SkinSource } from '../../../videoAiModel';
import { NumberControl } from '../../controls';
import type { EditValue, Edits, NodeEdit } from '../../useNodeEdit';
import {
  JobRow, ModelsLine, placeOfPage, placedAt, sourceFrameOf, timelineFrameOf, useEffectPage, whereOf, type EffectWhere,
} from './effectPage';
import {
  FACE_POINTS, FIRST_POINT, boxesOverlay, chosenAmong, isDetectedFace, keysAt, keysOverlay, nextKeyFrame, pickOf, useFaceTool, useViewOverlay,
  withKey, withoutKeysAt, type Detected, type FaceToolMode,
} from './faceTools';
import { ChoiceRow, Group, ListNumberRow, NumberRow, SwitchRow, type EffectPanelProps } from './parts';
import { effectEdit, fullFaceRefinement, type NumberSpec } from './settings';

/**
 * The props of the panel of Face Refinement, as the Effects palette gives them (`EffectPanelProps<'face_refinement'>` of `./parts`,
 * fixed by V3-10):
 *
 * - `edit: NodeEdit`: the current node's editing; a control sends its change as `edit.commit(effectEdit(path, value))` (one step),
 *   or a number dragged as `edit.preview(…)` and then `edit.commit(…)` (one gesture), `effectEdit` of `./settings` (a group of
 *   numbers, `texture` or `eyes`, is sent whole with one of them changed: `ListNumberRow`);
 * - `effect: EffectOf<'face_refinement'>`: the node's Face Refinement as it holds it, read whole by `fullFaceRefinement`;
 * - `place: EffectPlace | null`: where the node is (`place.target`, which `face_track {target, direction, frame}` takes; the
 *   timeline and the clip, which `face.detect {timeline, clip, frame}` takes; the source frame at the playhead, `place.frame`);
 *   null where the palette was not told, and then the Color page's (`EffectPageContext`) is taken, or nothing is asked of the engine;
 * - `bridge: AiBridge` and `session: number`: the engine of the session (`face.detect`, `video.series {job}` of the `face` series);
 * - `ctx: AiContext | null`: the AI context of the studio, whose `jobs` ask the tracking; null outside the studio;
 * - `disabled: boolean`: the controls take no change (the node's grade is not of a clip).
 */
export type FaceRefinementPanelProps = EffectPanelProps<'face_refinement'>;

/** The models that Face Refinement needs: BlazeFace finds the face, Face Mesh follows its points (video spec §16.2). */
export const FACE_MODELS: readonly string[] = ['blazeface_full', 'face_mesh'];

/** A share of a face's settings, 0 to 1, as the engine bounds it, and one from -1 to 1 (Color Grading, the angle of Side Lighting). */
const share = (neutral: number): NumberSpec => ({ neutral, low: 0, high: 1, digits: 3, perPx: 0.002 });
const SHARE = share(0);
const SIGNED: NumberSpec = { neutral: 0, low: -1, high: 1, digits: 3, perPx: 0.004 };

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
/** A group of numbers of a face: its field, its name, and the name and bounds of each of its numbers in the order of the field. */
export interface FaceGroup { field: FaceGroupField; name: ColorAiLabel; items: readonly { label: ColorAiLabel; spec: NumberSpec }[] }

/** The groups of numbers of a face (§3.9), in the order of the manual; each 0 to 1 but Color Grading and the angle of Side Lighting. */
export const FACE_GROUPS: readonly FaceGroup[] = [
  { field: 'texture', name: 'Skin Texture', items: [
    { label: 'Amount', spec: SHARE }, { label: 'Scale', spec: SHARE }, { label: 'Smoothing', spec: SHARE }, { label: 'Detail Size', spec: SHARE },
    { label: 'Detail', spec: SHARE },
  ] },
  { field: 'color', name: 'Color Grading', items: [
    { label: 'Lift', spec: SIGNED }, { label: 'Gamma', spec: SIGNED }, { label: 'Gain', spec: SIGNED }, { label: 'Saturation', spec: SIGNED },
  ] },
  { field: 'side_lighting', name: 'Side Lighting', items: [{ label: 'Amount', spec: SHARE }, { label: 'Angle', spec: SIGNED }, { label: 'Softness', spec: SHARE }] },
  { field: 'eye_shadow', name: 'Eye Shadow', items: [{ label: 'Upper Lid', spec: SHARE }, { label: 'Lower Lid', spec: SHARE }] },
  { field: 'eyes', name: 'Eye', items: [
    { label: 'Sharpening', spec: SHARE }, { label: 'Brightening', spec: SHARE }, { label: 'Eye Light', spec: SHARE }, { label: 'Eyebag Removal', spec: SHARE },
  ] },
  { field: 'lips', name: 'Lips', items: [{ label: 'Hue Shift', spec: SHARE }, { label: 'Saturation', spec: SHARE }, { label: 'Gamma', spec: SHARE }] },
  { field: 'teeth', name: 'Teeth', items: [{ label: 'Blue Gain', spec: SHARE }, { label: 'Gamma', spec: SHARE }] },
  { field: 'blush', name: 'Blush', items: [{ label: 'Hue', spec: SHARE }, { label: 'Saturation', spec: SHARE }] },
  { field: 'forehead', name: 'Forehead', items: [{ label: 'Hue', spec: SHARE }, { label: 'Saturation', spec: SHARE }] },
  { field: 'cheeks', name: 'Cheeks', items: [{ label: 'Hue', spec: SHARE }, { label: 'Saturation', spec: SHARE }] },
  { field: 'chin', name: 'Chin', items: [{ label: 'Hue', spec: SHARE }, { label: 'Saturation', spec: SHARE }] },
];

/** The numbers of Face Location and Skin Isolation that are no list, by their paths under `effect`, with their names and values at first. */
const SKIN_NUMBERS: readonly { path: 'region_size' | 'region_softness' | 'denoise' | 'refine'; label: ColorAiLabel; spec: NumberSpec }[] = [
  { path: 'region_size', label: 'Region Size', spec: share(0.5) }, { path: 'region_softness', label: 'Region Softness', spec: share(0.5) },
  { path: 'denoise', label: 'Denoise Mask', spec: SHARE }, { path: 'refine', label: 'Refine Mask', spec: SHARE },
];
/** The switches of Skin Isolation, by their paths under `effect.skin`. */
const SKIN_SWITCHES: readonly { path: 'limit_to_face' | 'flat_only' | 'exclude_mouth'; label: ColorAiLabel; test: string }[] = [
  { path: 'limit_to_face', label: 'Limit to Face Region', test: 'face-limit' }, { path: 'flat_only', label: 'Flat Skin Areas Only', test: 'face-flat' },
  { path: 'exclude_mouth', label: 'Exclude Mouth', test: 'face-exclude-mouth' },
];
/** The sources of the skin mask, by their names (p. 3537). */
export const SKIN_SOURCES: readonly (readonly [SkinSource, ColorAiLabel])[] = [['internal', 'Internal Skin Model'], ['input_alpha', 'Input Alpha'], ['none', 'None']];

/** The ranges of Skin Isolation, each a low and a high end. */
export type SkinRange = 'shadow' | 'tint' | 'temperature';
const RANGES: readonly { field: SkinRange; name: ColorAiLabel }[] = [
  { field: 'shadow', name: 'Shadow Range' }, { field: 'tint', name: 'Tint Range' }, { field: 'temperature', name: 'Temp Range' },
];

/** The edits that put an end of a range of Skin Isolation: the range whole, its low end never above its high end. */
export function rangeEdits(skin: SkinIsolation, field: SkinRange, end: 0 | 1, value: number): Edits {
  const [low, high] = skin[field];
  const next: [number, number] = end === 0 ? [Math.min(value, high), high] : [low, Math.max(value, low)];
  return effectEdit(`skin.${field}`, next);
}

/** The edits that choose a face found: its pick, the generation raised, and the points moved by hand of another face taken away. */
export function pickEdits(face: FaceRefinement, detected: Detected, index: number): Edits | null {
  const chosen = detected.faces[index];
  if (chosen === undefined || chosenAmong(detected, face.face) === index) return null;
  const edits: [string, EditValue][] = [['effect.face', { whole: pickOf(chosen, detected.source) }], ['effect.generation', { whole: face.generation + 1 }]];
  if (face.corrections.length > 0) edits.push(['effect.corrections', { whole: [] }]);
  return edits;
}

/** A range of Skin Isolation: its low end and its high end, each a number that drags, the one never past the other. */
function RangeRow({ edit, skin, field, name, disabled }: { edit: NodeEdit; skin: SkinIsolation; field: SkinRange; name: string; disabled: boolean }) {
  const labels = useWords().label.studio.colorAi;
  const [low, high] = skin[field];
  const end = (at: 0 | 1, value: number, bounds: [number, number], said: string) => <NumberControl key={`${edit.controlKey([`effect.skin.${field}`])}:${at}`}
    name={`${name} ${said}`} field={`effect.skin.${field}.${at}`} value={value} neutral={at} low={bounds[0]} high={bounds[1]} digits={3} perPx={0.002}
    disabled={disabled} onPreview={next => edit.preview(rangeEdits(skin, field, at, next))} onCommit={next => edit.commit(rangeEdits(skin, field, at, next))}
    onCancel={edit.cancel} />;
  return <span className="effect-pair" data-test={`face-skin-${field}`}>
    <span className="effect-pair-name">{name}</span>
    {end(0, low, [0, high], labels.Low)}
    {end(1, high, [low, 1], labels.High)}
  </span>;
}

function SkinControls({ edit, skin, disabled }: { edit: NodeEdit; skin: SkinIsolation; disabled: boolean }) {
  const labels = useWords().label.studio.colorAi;
  const put = (path: string, value: unknown) => edit.commit(effectEdit(`skin.${path}`, value));
  return <Group title={labels['Skin Isolation']} test="face-skin">
    <SwitchRow name={labels['Show Mask']} checked={skin.show_mask} disabled={disabled} onChange={on => put('show_mask', on)} test="face-skin-mask" />
    <ChoiceRow name={labels['Skin Mask Source']} value={skin.source} choices={SKIN_SOURCES.map(([each, name]) => [each, labels[name]] as const)}
      disabled={disabled} onChange={source => put('source', source)} test="face-skin-source" />
    {RANGES.map(range => <RangeRow key={range.field} edit={edit} skin={skin} field={range.field} name={labels[range.name]} disabled={disabled} />)}
    {SKIN_SWITCHES.map(each => <SwitchRow key={each.path} name={labels[each.label]} checked={skin[each.path]} disabled={disabled}
      onChange={on => put(each.path, on)} test={each.test} />)}
    {SKIN_NUMBERS.map(each => <NumberRow key={each.path} edit={edit} path={`skin.${each.path}`} name={labels[each.label]} spec={each.spec}
      value={skin[each.path]} disabled={disabled} />)}
  </Group>;
}

function GroupControls({ edit, face, group, disabled }: { edit: NodeEdit; face: FaceRefinement; group: FaceGroup; disabled: boolean }) {
  const labels = useWords().label.studio.colorAi;
  return <Group title={labels[group.name]} test={`face-${group.field}`}>
    {group.items.map((item, index) => <ListNumberRow key={item.label} edit={edit} path={group.field} index={index} values={face[group.field]}
      name={labels[item.label]} spec={item.spec} disabled={disabled} />)}
  </Group>;
}

/** Face Location: Effect Strength, Interpolate (Keyframed), and the points of the face moved by hand at the source frame shown. */
function LocationControls({ edit, face, source, landmark, disabled, onLandmark, onGo }: {
  edit: NodeEdit;
  face: FaceRefinement;
  /** The source frame shown, where the page says it. */
  source: number | null;
  landmark: number;
  disabled: boolean;
  onLandmark: (landmark: number) => void;
  /** Move the playhead to a source frame of the clip; none where the page cannot. */
  onGo: ((sourceFrame: number) => void) | null;
}) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const here = source === null ? [] : keysAt(face.corrections, source);
  const before = source === null ? null : nextKeyFrame(face.corrections, source, -1);
  const after = source === null ? null : nextKeyFrame(face.corrections, source, 1);
  const go = (to: number | null) => { if (to !== null) onGo?.(to); };
  return <Group title={labels['Face Location']} test="face-location">
    <NumberRow edit={edit} path="strength" name={labels['Effect Strength']} spec={share(1)} value={face.strength} disabled={disabled} />
    <SwitchRow name={labels['Interpolate (Keyframed)']} checked={face.interpolate} disabled={disabled}
      onChange={on => edit.commit(effectEdit('interpolate', on))} test="face-interpolate" />
    {face.interpolate ? <>
      <label className="effect-pair">
        <span className="effect-pair-name">{labels.Point}</span>
        <select className="field" value={landmark} onChange={event => onLandmark(Number(event.target.value))} data-test="face-point">
          {FACE_POINTS.map(each => <option key={each.landmark} value={each.landmark}>{labels[each.label]}</option>)}
        </select>
      </label>
      <span className="caption" data-test="face-keys-here">{labels['Keys at this frame: {n}'].replace('{n}', String(here.length))}</span>
      <button type="button" className="btn btn-quiet" disabled={onGo === null || before === null} onClick={() => go(before)}
        data-test="face-key-previous">{labels['Previous Key']}</button>
      <button type="button" className="btn btn-quiet" disabled={onGo === null || after === null} onClick={() => go(after)}
        data-test="face-key-next">{labels['Next Key']}</button>
      <button type="button" className="btn btn-quiet" disabled={disabled || here.length === 0}
        onClick={() => { if (source !== null) edit.commit(effectEdit('corrections', withoutKeysAt(face.corrections, source))); }}
        data-test="face-keys-delete-here">{labels['Delete Keys at This Frame']}</button>
      <button type="button" className="btn btn-quiet" disabled={disabled || face.corrections.length === 0}
        onClick={() => edit.commit(effectEdit('corrections', []))} data-test="face-keys-delete-all">{labels['Delete All Keys']}</button>
      <p className="caption effect-hint" data-test="face-keys-hint">
        {hints['Drag on the viewer to put the point chosen where it is at this frame; a point moved at this frame already is dragged from where it is.']}</p>
    </> : <p className="caption effect-hint" data-test="face-keys-hint">{hints['Turn on Interpolate (Keyframed) to move the points of the face by hand.']}</p>}
  </Group>;
}

/**
 * The panel of Face Refinement in the Effects palette (Reference Manual 20, pp. 3535–3542; video spec §3.9, §16.2, §17.6):
 *
 * - **Finding the face.** Detect Faces in Frame asks `face.detect` of the clip at the playhead (a frame of the timeline); the boxes
 *   found are drawn over the viewer (`view.overlay`), and a click in one, or the face's button here, chooses it: `face` is its middle
 *   at the source frame shown, and `generation` is raised, as the face is tracked anew (the points moved by hand of another face are
 *   taken away with it).
 * - **Tracking.** Track Reverse, Track Reverse 1 Frame, Find in Frame, Track Forward then Reverse, Track Forward 1 Frame and Track
 *   Forward ask the job `face_track` from the source frame shown; Stop cancels it. The row beneath shows the source frames that the
 *   clip shows, those tracked (the series `face`, and the runs of the job as it goes) and the playhead's.
 * - **Interpolate (Keyframed).** With it on, a press on the viewer moves a point of the face at the source frame shown (`faceTools`):
 *   each move is a key of `corrections`, one step to undo; the keys of the frame are drawn over the viewer.
 * - **The groups** of §3.9: Face Location, Skin Isolation, and the eleven groups of numbers, each number dragged as one gesture,
 *   typed, or put back by a double click on its name; a group is sent whole with one of its numbers changed.
 *
 * What it does on the viewer needs the Color page (`EffectPageContext`): outside it, the settings work and nothing is asked of the
 * picture.
 */
export function FaceRefinementPanel({ edit, effect, place, bridge, session, ctx, disabled }: FaceRefinementPanelProps) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const face = fullFaceRefinement(effect);
  const page = useEffectPage();
  const where: EffectWhere | null = whereOf(page);
  const at = place ?? (where === null ? null : placeOfPage(where));
  const [detected, setDetected] = useState<Detected | null>(null);
  const [detecting, setDetecting] = useState(false);
  const [said, setSaid] = useState<ColorAiSentence | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  // The point that a press moves: the page keeps it as the palettes are drawn anew; without the page, the panel does.
  const [ownLandmark, setOwnLandmark] = useState<number>(FIRST_POINT);
  const landmark = page?.landmark ?? ownLandmark;
  const setLandmark = page?.onLandmark ?? setOwnLandmark;
  const playhead = page?.frame ?? null;
  const source = where === null || playhead === null ? null : sourceFrameOf(where.clip, where.media, where.timeline.rate, playhead);
  const chosen = face.face ?? null;
  // Once the points of the face are moved by hand, a press on the viewer is theirs, and the boxes of the faces found go.
  useEffect(() => { if (face.interpolate) setDetected(null); }, [face.interpolate]);
  // The faces found are shown at the frame that they were found at, and nowhere else.
  const shown = detected !== null && where !== null && detected.frame === playhead ? detected : null;
  const mode: FaceToolMode | null = where === null || disabled ? null : shown !== null ? 'pick' : face.interpolate && chosen !== null ? 'keys' : null;
  const pick = (index: number) => {
    if (shown === null) return;
    setSaid(null);
    const edits = pickEdits(face, shown, index);
    if (edits !== null && (face.corrections.length > 0 || chosen !== null) &&
        !window.confirm(words.label.studio.faceChooseConfirm)) return;
    if (edits !== null) edit.commit(edits);
    if (face.interpolate) setDetected(null);
  };
  const putKey = (key: FaceKey) => {
    const next = withKey(face.corrections, key);
    if (next === null) {
      setSaid('No more points can be moved by hand: at most 4096 are kept.');
      return;
    }
    edit.commit(effectEdit('corrections', next));
  };
  const live = useFaceTool({
    page, where, mode, detected: shown, corrections: face.corrections, landmark, onPick: pick, onKey: putKey,
    onMissed: () => setSaid('Click inside a box on the viewer, or choose a face here, to refine it.'),
  });
  const placed = where === null || playhead === null ? null
    : placedAt(where.clip, where.media, where.timeline.rate, [where.timeline.width, where.timeline.height], playhead);
  const overlay = placed === null ? null
    : mode === 'pick' && shown !== null ? boxesOverlay(placed, shown.faces, chosenAmong(shown, chosen))
      : mode === 'keys' && source !== null ? keysOverlay(placed, keysAt(face.corrections, source), live) : null;
  useViewOverlay(bridge, session, overlay);

  const detect = () => {
    if (where === null || playhead === null) return;
    const on = where;
    const frame = playhead;
    setDetecting(true);
    setSaid(null);
    setFailed(null);
    callEngine(bridge, 'face.detect', { timeline: on.timeline.id, clip: on.clip.id, frame }, { expectedSession: session }).then((answer) => {
      const faces = Array.isArray(answer?.faces) ? answer.faces.filter(each => isDetectedFace(each)) : [];
      setDetected({ frame, source: sourceFrameOf(on.clip, on.media, on.timeline.rate, frame), faces });
      if (faces.length === 0) setSaid('No face was found in this frame.');
    }, (failure: unknown) => {
      setDetected(null);
      setFailed(reasonOf(failure) === null ? problemOf(failure) : refusalSentence(failure, words.hint.studio.videoAi));
    }).finally(() => setDetecting(false));
  };
  const jobs = ctx === null || at === null ? [] : ctx.jobs.of({ timeline: at.timeline, clip: at.clip, node: at.node }).filter(each => each.kind === 'face_track');
  const running = jobs.find(each => each.outcome === null) ?? null;
  const from = source ?? at?.frame ?? null;
  const track = (direction: FaceDirection) => {
    if (ctx === null || at === null || from === null || chosen === null) return;
    setSaid(null);
    // The face chosen is tracked: the boxes of the faces found go.
    setDetected(null);
    const sourceStep = where && playhead !== null ? sourceDirection(where.clip, playhead, direction) : direction;
    void ctx.jobs.ask({ kind: 'face_track', target: at.target, direction: sourceStep, frame: from });
    if (page && where && playhead !== null && (direction === 'one_forward' || direction === 'one_reverse')) {
      const next = playhead + (direction === 'one_forward' ? 1 : -1);
      if (next >= where.clip.start && next < where.clip.start + where.clip.length) page.onSeek(next);
    }
  };
  const goTo = where === null || page === null ? null : (sourceFrame: number) => {
    const to = timelineFrameOf(where.clip, where.media, where.timeline.rate, sourceFrame);
    if (to !== null) page.onSeek(to);
  };
  const chosenHere = shown === null ? null : chosenAmong(shown, chosen);
  const cannotTrack = ctx === null || at === null || chosen === null || disabled;
  const hint: ColorAiSentence | null = shown !== null ? 'Click inside a box on the viewer, or choose a face here, to refine it.'
    : detected !== null && where !== null ? 'The faces were found at another frame: detect them again here.'
      : chosen === null ? 'Detect the faces in the frame, then click the box of the face to refine.' : null;
  // The series of the track does not hang on where a job begins or goes: it is asked of a job from the frame the face was chosen at.
  const seriesJob: VideoJobAsk | null = at === null || chosen === null ? null : { kind: 'face_track', target: at.target, direction: 'forward', frame: chosen.frame };
  return <div className="effects-panel" data-kind="face_refinement" data-test="face-refinement-panel">
    <ModelsLine wanted={FACE_MODELS} bridge={bridge} session={session} ctx={ctx} />
    {where === null && <p className="caption effect-hint" data-test="face-no-clip">{hints['Choose a clip of the timeline to work on its picture.']}</p>}
    <Group title={labels['Face Refinement']} test="face-main">
      <button type="button" className="btn" disabled={where === null || detecting || disabled} onClick={detect} data-test="face-detect">
        {labels['Detect Faces in Frame']}</button>
      <div className="effect-tracking" role="group" aria-label={labels['Face Refinement']}
        title={chosen === null ? hints['Choose a face before tracking it.'] : undefined} data-test="face-tracking">
        {FACE_TRACK_BUTTONS.map(each => <button key={each.direction} type="button" className="icon-btn" aria-label={labels[each.label]}
          title={labels[each.label]} disabled={cannotTrack || running !== null} onClick={() => track(each.direction)}
          data-test={`face-track-${each.direction}`}>{each.glyph}</button>)}
        <button type="button" className="icon-btn" aria-label={labels.Stop} title={labels.Stop} disabled={running === null || running.cancelling}
          onClick={() => { if (running !== null) ctx?.jobs.cancel(running.job); }} data-test="face-track-stop">■</button>
      </div>
      <SwitchRow name={labels['Show Overlay']} checked={face.show_overlay} disabled={disabled} onChange={on => edit.commit(effectEdit('show_overlay', on))}
        test="face-show-overlay" />
    </Group>
    {shown !== null && shown.faces.length > 0 && <div className="effect-faces" role="group" data-test="face-found">
      <button type="button" className="btn" onClick={() => setDetected(null)}>{words.label.close}</button>
      {shown.faces.map((each, index) => <button key={index} type="button" className="btn btn-quiet effect-face" aria-pressed={chosenHere === index}
        title={`${Math.round(each.score * 100)}%`} disabled={disabled} onClick={() => pick(index)} data-test={`face-found-${index}`}>
        {labels['Face {n}'].replace('{n}', String(index + 1))}</button>)}
    </div>}
    {hint !== null && <p className="caption effect-hint" data-test="face-hint">{hints[hint]}</p>}
    {said !== null && <p className="caption effect-hint" role="status" data-test="face-said">{hints[said]}</p>}
    {failed !== null && <p className="caption effects-why" role="status" data-test="face-failed">{failed}</p>}
    <div className="effect-status" data-test="face-chosen">
      {chosen === null ? <span>{labels['No face chosen']}</span> : <>
        <span>{labels['Face chosen at frame {n}'].replace('{n}', String(chosen.frame))}</span>
        <button type="button" className="btn btn-quiet" disabled={goTo === null || chosen.frame === source} onClick={() => goTo?.(chosen.frame)}
          data-test="face-chosen-go">{labels['Go to Frame']}</button>
      </>}
    </div>
    {at !== null && seriesJob !== null && <JobRow kind="face_track" job={seriesJob} place={at} bridge={bridge} session={session} ctx={ctx}
      again={`${face.generation}/${chosen?.frame ?? ''}/${chosen?.point.join(',') ?? ''}`} settled={!edit.pending()} label="Tracked" test="face-tracked" />}
    <LocationControls edit={edit} face={face} source={source} landmark={landmark} disabled={disabled} onLandmark={setLandmark} onGo={goTo} />
    <SkinControls edit={edit} skin={face.skin} disabled={disabled} />
    {FACE_GROUPS.map(group => <GroupControls key={group.field} edit={edit} face={face} group={group} disabled={disabled} />)}
  </div>;
}
