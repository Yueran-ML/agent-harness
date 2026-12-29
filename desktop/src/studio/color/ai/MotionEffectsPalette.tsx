import { Eye, EyeOff, Link2, Scan } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useWords } from '../../../app/locale';
import { useAiContext, type AiPaletteProps } from '../../ai/context';
import { callEngine, type Clip, type Media, type Project, type Timeline, type ViewOverlay } from '../../engine';
import {
  NEW_SPATIAL, ULTRA_NR_MODEL, clipOf, mediaOfClip, motionPlace, patchOf, patchOutline, patchOverlay, percentKept, placingAt, sourceNodeId,
  standingOf, uprightSize,
} from '../../inspector/ai/picture';
import { JobLines, ModelNotice, ProcessorWarning, jobsOf, useAiModels } from '../../inspector/ai/PictureParts';
import type { NrRadius, SpatialNr } from '../../videoAiModel';
import { NumberControl } from '../controls';
import { withDefaultNode } from '../nodeEdits';
import type { EditedNode, Edits } from '../useNodeEdit';

/**
 * What the palettes give the Motion Effects palette: the current node's editing and the engine of the studio (`AiPaletteProps`), and
 * the node edited with where it is (its grade, its clip, the playhead), without which the palette cannot tell the node that the
 * source goes into first, nor analyse the clip.
 */
export interface MotionEffectsProps extends AiPaletteProps {
  edited?: EditedNode | null;
}

/** How the node edited stands for UltraNR: the source node of a clip's grade, another node of it, a grade that holds none, or not known. */
export type NodeStanding = 'source' | 'not_source' | 'clip_only' | 'photo' | 'unknown';

/** Where the node edited is: the timeline and the clip of its grade, and the clip's media. */
export interface NodeWhere { timeline: Timeline; clip: Clip; media: Media | null }

/** The timeline, the clip and the media of the grade of a node of a clip, where the project holds them. */
export function whereOf(project: Project | null, edited: EditedNode | null): NodeWhere | null {
  if (project === null || edited === null || edited.target.level !== 'clip') return null;
  const target = edited.target;
  const timeline = project.timelines.find(each => each.id === target.timeline) ?? null;
  const clip = timeline === null ? null : clipOf(timeline, target.clip);
  return timeline === null || clip === null ? null : { timeline, clip, media: mediaOfClip(project, clip) };
}

/**
 * How the node edited stands for UltraNR (spec §3.9, §10.5): the node that the grade's source goes into first, its default node 01
 * among them, which the first change makes after the source; another node of the clip's grade; a grade of a timeline, a group, a
 * photo or an adjustment layer, which holds no Motion Effects; or not known, where the palette is not told where the node is.
 */
export function standingOfNode(edited: EditedNode | null, where: NodeWhere | null): NodeStanding {
  if (edited === null) return 'unknown';
  const place = motionPlace(edited.target);
  if (place !== 'clip') return place;
  if (where === null) return 'unknown';
  const grade = (edited.before?.length ?? 0) > 0 ? withDefaultNode(where.clip.grade, edited.node.id) : where.clip.grade;
  return sourceNodeId(grade) === edited.node.id ? 'source' : 'not_source';
}

/** The radii of Spatial NR, as its menu lists them. */
const RADII: readonly NrRadius[] = ['small', 'medium', 'large'];
/** A path of the node's Spatial NR, as `set_node` patches it. */
const at = (name: keyof SpatialNr) => `motion.spatial.${name}`;
/** What a pixel of dragging a threshold or the blend adds: a tenth. */
const PER_PX = 0.1;

/**
 * The Motion Effects palette of the Color page (spec of the video AI round, §3.9, §10.5, §17.6; Reference Manual 20, pp. 3446–3451):
 * Spatial NR, whose Mode is None or UltraNR (the classic modes are not made), Radius (kept, and changing nothing of UltraNR, D21),
 * Luma and Chroma Threshold with their link, NR Blend, Analyze and Show Patch. Each change is a `set_node` of the node's `motion`
 * through the palettes' editing, the thresholds and the blend dragged in a wire gesture. Linked, the two thresholds move together and
 * Chroma Threshold shows Luma Threshold's, as the engine then reads Luma's for both; linking them again gives Chroma Luma's.
 *
 * Analyze asks the engine for the noise of the clip's original at the playhead (`video.nr_analyze`), in the flattest block of the
 * picture, and writes the thresholds and the patch it measured as one step; Show Patch has the view of the timeline monitor draw the
 * patch's outline over the picture (`view.overlay`), where the clip's transform places it, until it is hidden or the palette is put
 * away. UltraNR is honoured on the node that the grade's source goes into first: on any other, and on the grade of a timeline, a group
 * or a photo, the controls are disabled and a sentence says why. While UltraNR is set it says that its model is missing where it is,
 * that it runs on the processor where it does, and how far a job of UltraNR of the clip has come.
 */
export function MotionEffectsPalette({ edit, bridge, session, edited = null }: MotionEffectsProps) {
  const words = useWords();
  const labels = words.label.studio.pictureAi;
  const said = words.hint.studio.pictureAi;
  const ctx = useAiContext();
  const where = whereOf(ctx?.project ?? null, edited);
  const standing = standingOfNode(edited, where);
  const spatial: SpatialNr | null = edit.enabled ? edit.corrector.motion?.spatial ?? null : null;
  const models = useAiModels(bridge, session, spatial !== null);
  const [showing, setShowing] = useState(false);
  const [analyzing, setAnalyzing] = useState(false);
  // The editing of the moment, which an answer of the engine that comes later writes through.
  const now = useRef({ edit, edited });
  now.current = { edit, edited };
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);

  const patch = spatial === null ? null : patchOf(spatial.patch);
  const frame = edited?.timelineFrame ?? null;
  const drawn = ((): ViewOverlay | null => {
    if (!showing || patch === null || where === null || where.media === null || frame === null) return null;
    const upright = uprightSize(where.media);
    if (upright === null) return null;
    const canvas: [number, number] = [where.timeline.width, where.timeline.height];
    return patchOverlay(patchOutline(patch, canvas, upright, placingAt(where.clip, where.timeline.rate, where.media, frame)), canvas);
  })();
  const drawnKey = drawn === null ? '' : JSON.stringify(drawn);
  // What the view draws of the patch, told whenever it changes; and nothing, once it is not shown.
  useEffect(() => {
    if (drawnKey === '') return;
    void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: JSON.parse(drawnKey) as ViewOverlay }, { expectedSession: session })
      .catch(() => {});
  }, [bridge, session, drawnKey]);
  const drawing = drawnKey !== '';
  useEffect(() => {
    if (!drawing) return undefined;
    return () => { void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: null }, { expectedSession: session }).catch(() => {}); };
  }, [bridge, session, drawing]);

  if (!edit.enabled) return <p className="caption color-empty" data-test="no-corrector">{words.hint.studio.colorPage.noCorrector}</p>;

  const off = standing !== 'source' && standing !== 'unknown';
  const why = standing === 'not_source' ? said['UltraNR works on the first node that the source goes into. Choose that node to set it.']
    : standing === 'clip_only' ? said['Motion Effects are of the picture of a clip: the grade of a timeline and those of a group hold none.']
      : standing === 'photo' ? said['Motion Effects are of the picture of a clip: the grade of a photo holds none.'] : null;
  const linked = spatial?.linked !== false;
  const luma = spatial === null ? 0 : edit.value(at('luma'));
  const chroma = spatial === null ? 0 : linked ? luma : edit.value(at('chroma'));
  /** A threshold set: both where they are linked. */
  const thresholds = (value: number, which: 'luma' | 'chroma'): Edits => {
    const kept = percentKept(value);
    return linked ? [[at('luma'), kept], [at('chroma'), kept]] : [[at(which), kept]];
  };
  const number = (path: string, name: string, value: number, edits: (value: number) => Edits) => <NumberControl key={edit.controlKey([path])}
    name={name} field={path} value={value} neutral={0} low={0} high={100} digits={1} perPx={PER_PX} disabled={off || spatial === null}
    onPreview={each => edit.preview(edits(each))} onCommit={each => edit.commit(edits(each))} onCancel={edit.cancel} />;
  const setMode = (mode: string) => {
    if (mode === 'ultra' && spatial === null) edit.commit([['motion', { whole: { spatial: { ...NEW_SPATIAL } } }]]);
    else if (mode === 'none' && spatial !== null) edit.commit([['motion', { whole: null }]]);
  };
  const link = () => edit.commit(linked ? [[at('linked'), { whole: false }]] : [[at('linked'), { whole: true }], [at('chroma'), luma]]);
  const analyzable = !off && spatial !== null && where !== null && where.media !== null && frame !== null && !analyzing;
  const analyze = () => {
    if (!analyzable || where === null || frame === null) return;
    setAnalyzing(true);
    callEngine(bridge, 'video.nr_analyze', { timeline: where.timeline.id, clip: where.clip.id, frame }, { expectedSession: session }).then((found) => {
      if (!live.current || !now.current.edit.enabled || !now.current.edit.corrector.motion?.spatial) {
        edited?.onFailure(new Error(words.label.studio.nodeMoved));
        return;
      }
      const measured = patchOf(found.patch);
      const edits: Edits = [[at('luma'), percentKept(found.luma)], [at('chroma'), percentKept(found.chroma)],
        ...(measured === null ? [] : [[at('patch'), { whole: measured }] as const])];
      now.current.edit.commit(edits);
    }, (failure: unknown) => now.current.edited?.onFailure(failure)).finally(() => {
      if (live.current) setAnalyzing(false);
    });
  };
  const hasPatch = patch !== null && where !== null && where.media !== null;
  return <div className="color-ai-palette picture-ai-palette" data-enabled={edit.enabled || undefined} data-standing={standing}
    data-test="motion-effects-palette">
    <div className="color-palette-head">
      <span className="overline">{labels['Spatial NR']}</span>
      <span className="color-gap" />
      <button type="button" className="btn btn-quiet color-reset" disabled={!analyzable} onClick={analyze}
        title={where === null || frame === null ? said['Analyze needs the clip at the playhead.'] : said['Analyze finds a flat part of the picture and sets both thresholds by its noise.']}
        data-test="ultra-nr-analyze"><Scan size={12} aria-hidden="true" />{analyzing ? labels.Analyzing : labels.Analyze}</button>
      <button type="button" className="icon-btn" aria-pressed={showing && hasPatch} disabled={off || !hasPatch}
        aria-label={showing ? labels['Hide Patch'] : labels['Show Patch']} title={showing ? labels['Hide Patch'] : labels['Show Patch']}
        onClick={() => setShowing(old => !old)} data-test="ultra-nr-patch">{showing ? <EyeOff size={12} /> : <Eye size={12} />}</button>
    </div>
    {why !== null && <p className="caption picture-ai-palette-says" role="note" data-test="motion-effects-why">{why}</p>}
    <div className="color-settings" data-disabled={off || undefined}>
      <span className="color-number">
        <span className="color-number-name">{labels.Mode}</span>
        <select className="field" aria-label={labels.Mode} value={spatial === null ? 'none' : 'ultra'} disabled={off}
          onChange={event => setMode(event.target.value)} data-test="ultra-nr-mode">
          <option value="none">{labels.None}</option>
          <option value="ultra">{labels.UltraNR}</option>
        </select>
      </span>
      {spatial !== null && <>
        <span className="color-number" title={said['Radius is kept and does not change UltraNR.']}>
          <span className="color-number-name">{labels.Radius}</span>
          <select className="field" aria-label={labels.Radius} value={spatial.radius} disabled={off}
            onChange={event => edit.commit([[at('radius'), { whole: event.target.value as NrRadius }]])} data-test="ultra-nr-radius">
            {RADII.map(radius => <option key={radius} value={radius}>{labels[radius === 'small' ? 'Small' : radius === 'medium' ? 'Medium' : 'Large']}</option>)}
          </select>
        </span>
        {number(at('luma'), labels['Luma Threshold'], luma, value => thresholds(value, 'luma'))}
        <button type="button" className="icon-btn picture-ai-gang" aria-pressed={linked} disabled={off} aria-label={labels['Link Luma and Chroma']}
          title={linked ? said['Linked, Chroma Threshold follows Luma Threshold.'] : labels['Link Luma and Chroma']} onClick={link}
          data-test="ultra-nr-link"><Link2 size={12} /></button>
        {number(at('chroma'), labels['Chroma Threshold'], chroma, value => thresholds(value, 'chroma'))}
        {number(at('blend'), labels['NR Blend'], edit.value(at('blend')), value => [[at('blend'), percentKept(value)]])}
      </>}
    </div>
    {spatial !== null && !off && <>
      <ModelNotice standing={standingOf(models, ULTRA_NR_MODEL)} ctx={ctx} />
      <ProcessorWarning standing={standingOf(models, ULTRA_NR_MODEL)} />
      {where !== null && <JobLines jobs={jobsOf(ctx, { timeline: where.timeline.id, clip: where.clip.id }, 'ultra_nr')} ctx={ctx} />}
    </>}
  </div>;
}
